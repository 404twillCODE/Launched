//! The run: for each game, local sources first (so tiles fill in offline and at once),
//! then public catalogues in an order that suits the game's platform, then SteamGridDB.
//!
//! Games are handled one at a time, so memory stays flat however large the library.
//! Each game's record is saved after every file, so a cancelled or crashed run resumes
//! where it stopped.

use crate::cache::{self, ArtEntry, Record};
use crate::catalogs::{self, SgdbGame};
use crate::found::Found;
use crate::http::{Cancel, Net, NetError, Transport, MAX_IMAGE};
use crate::image_check::{inspect, judge, Fit};
use crate::launchers::{EpicCatalog, XboxCache};
use crate::model::{
    ArtFile, Config, Details, Event, Game, Location, Outcome, Platform, Slot, Source, Summary,
};
use crate::steam_store;
use crate::text::{fnv64, normalize_title, without_demo_suffix};
use std::path::PathBuf;

/// One game being worked on.
struct Work<'g> {
    game: &'g Game,
    dir: PathBuf,
    rec: Record,
    /// With `force`: slots whose current file may be replaced by any good new one.
    stale: [bool; 4],
    details: Details,
    details_changed: bool,
    /// Something could not be asked this run.
    retry: bool,
}

impl Work<'_> {
    fn wants(&self, slot: Slot) -> bool {
        self.stale[slot.index()] || self.rec.entry(slot).is_none_or(|e| e.low_res)
    }

    fn wants_art(&self) -> bool {
        Slot::ART.iter().any(|s| self.wants(*s))
    }

    fn wants_details(&self, force: bool) -> bool {
        force || !self.details.complete()
    }

    fn steam_appid(&self) -> Option<u32> {
        self.game.steam_appid.or(self.rec.resolved_appid)
    }

    fn take_details(&mut self, d: Option<&Details>, source: Source) {
        if let Some(d) = d {
            if self.details.merge(d, source) {
                self.details_changed = true;
            }
        }
    }
}

struct Run<'a> {
    cfg: &'a Config,
    net: Net<'a>,
    emit: &'a mut dyn FnMut(Event),
    steam_cache: Option<PathBuf>,
    epic: Option<Option<EpicCatalog>>,
    xbox: Option<Option<XboxCache>>,
    sgdb_ok: bool,
    offline_told: bool,
    summary: Summary,
    now: u64,
}

/// Runs to completion on the calling thread, sending events as they happen. Use
/// [`crate::Job`] to run on a background thread.
pub fn run(
    cfg: &Config,
    games: &[Game],
    transport: &dyn Transport,
    cancel: &Cancel,
    emit: &mut dyn FnMut(Event),
) -> Summary {
    let steam_cache = match &cfg.steam {
        Location::Auto => crate::steam_local::steam_root(),
        Location::Path(p) => Some(p.clone()),
        Location::Off => None,
    }
    .map(|root| crate::steam_local::library_cache(&root))
    .filter(|p| p.is_dir());
    let mut r = Run {
        cfg,
        net: Net::new(transport, cancel.clone(), cfg.pace, cfg.online),
        emit,
        steam_cache,
        epic: None,
        xbox: None,
        sgdb_ok: cfg.sgdb_key().is_some(),
        offline_told: false,
        summary: Summary::default(),
        now: cache::now(),
    };
    let mut pending: Vec<Work> = Vec::new();
    for game in games {
        if r.net.cancelled() {
            break;
        }
        r.summary.games += 1;
        let mut w = r.open(game);
        r.local(&mut w);
        if r.needs_online(&w) {
            r.flush(&mut w);
            pending.push(w);
        } else {
            r.finish(w, false);
        }
    }
    for mut w in pending {
        if r.net.cancelled() {
            break;
        }
        r.online(&mut w);
        r.finish(w, true);
    }
    r.summary.cancelled = r.net.cancelled();
    r.summary.requests = std::mem::take(&mut r.net.requests);
    r.summary.offline = r.net.offline.clone();
    let summary = r.summary.clone();
    (r.emit)(Event::Finished(summary.clone()));
    summary
}

impl<'a> Run<'a> {
    fn open<'g>(&self, game: &'g Game) -> Work<'g> {
        let dir = cache::game_dir(&self.cfg.cache_dir, &game.key);
        let mut rec = cache::read_record(&dir).unwrap_or_default();
        if rec.title != game.title {
            // A renamed game: earlier title-based answers no longer apply.
            rec.title = game.title.clone();
            rec.checked_at = 0;
            rec.resolved_appid = None;
            rec.searched_at = 0;
            rec.sgdb_id = None;
        }
        cache::sweep(&dir, &rec);
        let mut stale = [false; 4];
        if self.cfg.force {
            for s in Slot::ART {
                stale[s.index()] = rec.entry(s).is_some();
            }
        }
        Work {
            game,
            dir,
            details: rec.details.clone().unwrap_or_default(),
            rec,
            stale,
            details_changed: false,
            retry: false,
        }
    }

    fn needs_online(&self, w: &Work) -> bool {
        self.cfg.online
            && (self.cfg.force
                || w.rec.checked_at == 0
                || (!w.rec.complete()
                    && self.now
                        >= w.rec
                            .checked_at
                            .saturating_add(self.cfg.recheck_incomplete.as_secs())))
    }

    // ------------------------------------------------------------ local

    fn local(&mut self, w: &mut Work) {
        if let (Some(cache), Some(appid)) = (self.steam_cache.clone(), w.steam_appid()) {
            for slot in Slot::ART {
                for path in crate::steam_local::candidates(&cache, appid, slot) {
                    if !w.wants(slot) {
                        break;
                    }
                    if let Some(bytes) = cache::read_local(&path) {
                        self.offer(w, slot, Source::SteamLibraryCache, None, &bytes);
                    }
                }
            }
        }
        // Details from launcher caches cost nothing; their images need the network.
        // Steam and GOG games take their own store's details first (online), so the
        // caches are only consulted here for the other platforms.
        if !matches!(w.game.platform, Platform::Steam | Platform::Gog) {
            if let Some(f) = self.epic_find(w) {
                w.take_details(f.details.as_ref(), Source::EpicLauncherCache);
            }
            if let Some(f) = self.xbox_find(w) {
                w.take_details(f.details.as_ref(), Source::XboxAppCache);
            }
        }
        if self.cfg.program_icons
            && w.rec.entry(Slot::Cover).is_none()
            && w.rec.entry(Slot::Icon).is_none()
        {
            if let Some(png) = w
                .game
                .exe
                .as_deref()
                .and_then(crate::exeicon::program_icon_png)
            {
                self.offer(w, Slot::Icon, Source::ProgramIcon, None, &png);
            }
        }
    }

    fn epic_catalog(&mut self) -> Option<&EpicCatalog> {
        if self.epic.is_none() {
            let root = match &self.cfg.epic {
                Location::Auto => EpicCatalog::default_root(),
                Location::Path(p) => Some(p.clone()),
                Location::Off => None,
            };
            self.epic = Some(
                root.map(|r| EpicCatalog::load(&r))
                    .filter(|c| !c.is_empty()),
            );
        }
        self.epic.as_ref().and_then(Option::as_ref)
    }

    fn xbox_cache(&mut self) -> Option<&mut XboxCache> {
        if self.xbox.is_none() {
            let path = match &self.cfg.xbox {
                Location::Auto => XboxCache::default_path(),
                Location::Path(p) => Some(p.clone()),
                Location::Off => None,
            };
            self.xbox = Some(path.and_then(|p| XboxCache::open(&p)));
        }
        self.xbox.as_mut().and_then(Option::as_mut)
    }

    /// Ids are trusted for the game's own platform; any game may match by exact title.
    fn epic_find(&mut self, w: &Work) -> Option<Found> {
        let ids: &[String] = if w.game.platform == Platform::Epic {
            &w.game.store_ids
        } else {
            &[]
        };
        let title = normalize_title(&w.game.title);
        self.epic_catalog()?.find(ids, Some(&title)).cloned()
    }

    fn xbox_find(&mut self, w: &Work) -> Option<Found> {
        let ids: &[String] = if matches!(w.game.platform, Platform::Xbox | Platform::MsStore) {
            &w.game.store_ids
        } else {
            &[]
        };
        let title = normalize_title(&w.game.title);
        self.xbox_cache()?.find(ids, Some(&title))
    }

    // ------------------------------------------------------------ storing

    /// Keeps `bytes` for `slot` when they are a valid image that suits the slot and is
    /// better than what is there. Returns true when stored.
    fn offer(
        &mut self,
        w: &mut Work,
        slot: Slot,
        source: Source,
        url: Option<&str>,
        bytes: &[u8],
    ) -> bool {
        let Some(info) = inspect(bytes) else {
            return false;
        };
        let Some(fit) = judge(slot, &info) else {
            return false;
        };
        // a cover drawn from an icon only stands in: anything real replaces it
        let drawn = source == Source::ProgramIcon && slot != Slot::Icon;
        let low_res = drawn || fit == Fit::LowRes;
        let hash = fnv64(bytes);
        if slot == Slot::Logo && w.rec.entry(Slot::Cover).is_some_and(|c| c.hash == hash) {
            return false;
        }
        if let Some(cur) = w.rec.entry(slot) {
            if cur.hash == hash {
                if !cur.low_res {
                    w.stale[slot.index()] = false;
                }
                return false;
            }
            let area = |a: u32, b: u32| a as u64 * b as u64;
            let better = if cur.source == Source::ProgramIcon && !drawn {
                true
            } else if low_res {
                cur.low_res && area(info.width, info.height) > area(cur.width, cur.height)
            } else {
                cur.low_res || w.stale[slot.index()]
            };
            if !better {
                return false;
            }
        }
        let Ok(file) = cache::write_image(&w.dir, slot, info.ext, bytes) else {
            return false;
        };
        let path = w.dir.join(&file);
        w.rec.art[slot.index()] = Some(ArtEntry {
            file,
            source,
            url: url.map(String::from),
            width: info.width,
            height: info.height,
            low_res,
            hash,
            at: self.now,
        });
        if cache::save_record(&w.dir, &mut w.rec).is_err() {
            // Without a record the file would be an orphan; take it back.
            w.rec.art[slot.index()] = None;
            let _ = std::fs::remove_file(&path);
            return false;
        }
        if !low_res {
            w.stale[slot.index()] = false;
        }
        self.summary.files_written += 1;
        (self.emit)(Event::Art(ArtFile {
            key: w.game.key.clone(),
            slot,
            path,
            source,
            width: info.width,
            height: info.height,
            low_res,
        }));
        true
    }

    /// Downloads candidates in order until the slot is satisfied.
    fn try_urls(&mut self, w: &mut Work, slot: Slot, source: Source, urls: &[String]) {
        for url in urls {
            if !w.wants(slot) {
                return;
            }
            if !self.net.host_usable(url) {
                if crate::http::allowed_host(url).is_some() && self.cfg.online {
                    w.retry = true;
                }
                continue;
            }
            match self.net.get(url, None, MAX_IMAGE) {
                Ok(bytes) => {
                    self.offer(w, slot, source, Some(url), &bytes);
                }
                Err(e) => {
                    if self.failed(w, &e) {
                        return;
                    }
                }
            }
        }
    }

    fn try_found(&mut self, w: &mut Work, source: Source, found: &Found) {
        w.take_details(found.details.as_ref(), source);
        for slot in Slot::ART {
            self.try_urls(w, slot, source, found.urls(slot));
        }
    }

    /// Notes a failed request. Returns true when the caller should stop asking this source.
    fn failed(&mut self, w: &mut Work, e: &NetError) -> bool {
        if e.is_transient() {
            w.retry = true;
        }
        if let (Some(reason), false) = (&self.net.offline, self.offline_told) {
            self.offline_told = true;
            (self.emit)(Event::Offline {
                reason: reason.clone(),
            });
        }
        matches!(e, NetError::Offline(_) | NetError::Cancelled)
    }

    fn json(&mut self, w: &mut Work, url: &str, bearer: Option<&str>) -> Option<serde_json::Value> {
        if !self.net.usable() {
            w.retry = true;
            return None;
        }
        match self.net.json(url, bearer) {
            Ok(v) => Some(v),
            Err(e) => {
                if let NetError::Refused {
                    host,
                    status: 401 | 403,
                } = &e
                {
                    if host == "www.steamgriddb.com" && self.sgdb_ok {
                        self.sgdb_ok = false;
                        (self.emit)(Event::Warning {
                            message:
                                "SteamGridDB did not accept the API key; it is skipped for now."
                                    .into(),
                        });
                    }
                }
                self.failed(w, &e);
                None
            }
        }
    }

    // ------------------------------------------------------------ online

    fn online(&mut self, w: &mut Work) {
        match w.game.platform {
            Platform::Steam => {
                self.steam(w);
                self.launcher_art(w);
            }
            Platform::Epic => {
                self.launcher_art(w);
                self.gamesdb(w, "epic");
                self.steam(w);
            }
            Platform::Gog => {
                self.gamesdb(w, "gog");
                self.launcher_art(w);
                self.steam(w);
            }
            Platform::Xbox | Platform::MsStore => {
                self.launcher_art(w);
                self.microsoft(w);
                self.steam(w);
            }
            _ => {
                self.launcher_art(w);
                self.steam(w);
            }
        }
        self.steamgriddb(w);
        if self.net.cancelled() {
            w.retry = true;
        }
    }

    /// Art named by the Epic and Xbox caches on this PC.
    fn launcher_art(&mut self, w: &mut Work) {
        if !w.wants_art() {
            return;
        }
        if let Some(f) = self.epic_find(w) {
            self.try_found(w, Source::EpicLauncherCache, &f);
        }
        if let Some(f) = self.xbox_find(w) {
            self.try_found(w, Source::XboxAppCache, &f);
        }
    }

    fn gamesdb(&mut self, w: &mut Work, platform: &str) {
        if !w.wants_art() && !w.wants_details(self.cfg.force) {
            return;
        }
        let urls: Vec<String> = w
            .game
            .store_ids
            .iter()
            .filter_map(|id| catalogs::gamesdb_url(platform, id))
            .collect();
        for url in urls.into_iter().take(2) {
            if let Some(f) = self
                .json(w, &url, None)
                .as_ref()
                .and_then(catalogs::parse_gamesdb)
            {
                self.try_found(w, Source::GogGamesDb, &f);
                return;
            }
        }
    }

    fn microsoft(&mut self, w: &mut Work) {
        if !w.wants_art() && !w.wants_details(self.cfg.force) {
            return;
        }
        let urls: Vec<String> = w
            .game
            .store_ids
            .iter()
            .filter_map(|id| catalogs::ms_url(id))
            .collect();
        for url in urls.into_iter().take(2) {
            if let Some(f) = self
                .json(w, &url, None)
                .as_ref()
                .and_then(catalogs::parse_ms)
            {
                self.try_found(w, Source::MicrosoftStore, &f);
                return;
            }
        }
    }

    /// The Steam app id for a title, by store search. Remembered in the record.
    fn search_steam(&mut self, w: &mut Work, title: &str) -> Option<u32> {
        let v = self.json(w, &steam_store::search_url(title), None)?;
        steam_store::pick_search(&v, title)
    }

    fn steam(&mut self, w: &mut Work) {
        let want_details = w.wants_details(self.cfg.force);
        if !w.wants_art() && !want_details {
            return;
        }
        if w.steam_appid().is_none() {
            let recheck = self.cfg.recheck_incomplete.as_secs();
            let due = self.cfg.force
                || w.rec.searched_at == 0
                || self.now >= w.rec.searched_at.saturating_add(recheck);
            if !due {
                return;
            }
            if !self.net.usable() {
                w.retry = true;
                return;
            }
            let title = w.game.title.clone();
            let before = w.retry;
            let found = self.search_steam(w, &title);
            if w.retry && !before {
                return;
            }
            w.rec.searched_at = self.now;
            w.rec.resolved_appid = found;
        }
        let Some(appid) = w.steam_appid() else {
            return;
        };
        let mut fullgame = None;
        if want_details {
            if let Some(v) = self.json(w, &steam_store::details_url(appid), None) {
                if let Some(d) = steam_store::parse_details(&v, appid) {
                    w.take_details(Some(&d.details), Source::SteamStore);
                    fullgame = d.fullgame;
                }
            }
        }
        if w.wants_art() {
            self.steam_images(w, appid, &Slot::ART);
        }
        // A demo or playtest has no portrait of its own: use the full game's.
        if w.wants(Slot::Cover) && self.net.usable() {
            let parent = match fullgame {
                Some(id) => Some(id),
                None => {
                    without_demo_suffix(&w.game.title).and_then(|base| self.search_steam(w, &base))
                }
            };
            if let Some(parent) = parent.filter(|&p| p != appid) {
                self.steam_images(w, parent, &[Slot::Cover]);
            }
        }
    }

    fn steam_images(&mut self, w: &mut Work, appid: u32, slots: &[Slot]) {
        let assets = self
            .json(w, &steam_store::assets_url(appid), None)
            .map(|v| steam_store::assets_of(&v, appid))
            .unwrap_or(serde_json::Value::Null);
        let found = steam_store::image_urls(appid, &assets);
        for slot in slots {
            self.try_urls(w, *slot, Source::SteamStore, found.urls(*slot));
        }
    }

    fn steamgriddb(&mut self, w: &mut Work) {
        if !self.sgdb_ok || !w.wants_art() || !self.net.usable() {
            return;
        }
        let Some(key) = self.cfg.sgdb_key().map(String::from) else {
            return;
        };
        let target = match (w.steam_appid(), w.rec.sgdb_id) {
            (Some(id), _) => SgdbGame::Steam(id),
            (None, Some(id)) => SgdbGame::Id(id),
            (None, None) => {
                let title = w.game.title.clone();
                let Some(v) = self.json(w, &catalogs::sgdb_search_url(&title), Some(&key)) else {
                    return;
                };
                let Some(id) = catalogs::sgdb_pick(&v, &title) else {
                    return;
                };
                w.rec.sgdb_id = Some(id);
                SgdbGame::Id(id)
            }
        };
        for slot in Slot::ART {
            if !w.wants(slot) || !self.sgdb_ok {
                continue;
            }
            let Some(url) = catalogs::sgdb_art_url(slot, target) else {
                continue;
            };
            if let Some(v) = self.json(w, &url, Some(&key)) {
                let images = catalogs::sgdb_images(&v);
                self.try_urls(w, slot, Source::SteamGridDb, &images);
            }
        }
    }

    // ------------------------------------------------------------ finishing

    /// Saves the record and announces changed details.
    fn flush(&mut self, w: &mut Work) {
        if w.details_changed {
            w.details_changed = false;
            w.rec.details = Some(w.details.clone());
            self.summary.details_updated += 1;
            (self.emit)(Event::Details {
                key: w.game.key.clone(),
                details: w.details.clone(),
            });
        }
        let _ = cache::save_record(&w.dir, &mut w.rec);
    }

    /// For the user's own program: its maker, and pictures drawn from its icon when no
    /// catalogue had any.
    fn stand_in(&mut self, w: &mut Work) {
        if !w.game.own_program {
            return;
        }
        if w.details.developer.is_none() {
            if let Some(maker) = w.game.exe.as_deref().and_then(crate::exeicon::company_name) {
                let d = Details {
                    developer: Some(maker),
                    ..Default::default()
                };
                w.take_details(Some(&d), Source::ProgramIcon);
            }
        }
        if w.rec.entry(Slot::Cover).is_some() {
            return;
        }
        let Some(icon) = w
            .rec
            .entry(Slot::Icon)
            .and_then(|e| cache::read_local(&w.dir.join(&e.file)))
        else {
            return;
        };
        let Some((cover, backdrop)) = crate::poster::from_icon(&icon) else {
            return;
        };
        self.offer(w, Slot::Cover, Source::ProgramIcon, None, &cover);
        if w.rec.entry(Slot::Background).is_none() {
            self.offer(w, Slot::Background, Source::ProgramIcon, None, &backdrop);
        }
    }

    fn finish(&mut self, mut w: Work, online_ran: bool) {
        self.stand_in(&mut w);
        if online_ran && !w.retry && !self.net.cancelled() {
            w.rec.checked_at = self.now;
        }
        self.flush(&mut w);
        let retry_later = w.retry || (online_ran && w.rec.checked_at != self.now);
        if retry_later {
            self.summary.retry_later += 1;
        }
        (self.emit)(Event::Done(Outcome {
            key: w.game.key.clone(),
            missing: Slot::ART
                .into_iter()
                .filter(|s| w.rec.entry(*s).is_none())
                .collect(),
            low_res: Slot::ART
                .into_iter()
                .filter(|s| w.rec.entry(*s).is_some_and(|e| e.low_res))
                .collect(),
            retry_later,
        }));
    }
}

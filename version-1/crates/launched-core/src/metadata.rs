//! Metadata and artwork. Sources, in order: Steam's local library cache (offline),
//! the public Steam Store API/CDN (no key), and SteamGridDB (user-supplied key).
//! Nothing is invented: a game with no confident match simply has no metadata.

use crate::db::{ArtSlot, Db, MetadataUpdate};
use crate::launcher_cache::{self, CachedGame};
use crate::model::normalize_title;
use crossbeam_channel::{unbounded, Receiver, Sender};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct MetaRequest {
    pub game_id: i64,
    pub title: String,
    pub steam_appid: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct MetaSettings {
    pub online: bool,
    pub steamgriddb_key: String,
}

pub enum MetaCmd {
    Enqueue(Vec<MetaRequest>),
    /// Re-fetch even if checked before.
    Refresh(MetaRequest),
    Shutdown,
}

pub struct MetadataService {
    tx: Sender<MetaCmd>,
}

impl MetadataService {
    pub fn start(
        db_path: PathBuf,
        art_dir: PathBuf,
        settings: Arc<dyn Fn() -> MetaSettings + Send + Sync>,
        on_update: Arc<dyn Fn(i64) + Send + Sync>,
    ) -> MetadataService {
        let (tx, rx) = unbounded();
        std::thread::Builder::new()
            .name("metadata".into())
            .spawn(move || worker(rx, db_path, art_dir, settings, on_update))
            .expect("spawn metadata worker");
        MetadataService { tx }
    }
    pub fn send(&self, c: MetaCmd) {
        let _ = self.tx.send(c);
    }
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent("Launched-GameLauncher")
        .build()
        .into()
}

#[derive(Debug)]
enum NetErr {
    /// Definitive "not there" (404, no results) — do not retry.
    Missing,
    /// Offline, timeout, 5xx, rate limit — try again later.
    Transient(String),
}

fn classify_err(e: ureq::Error) -> NetErr {
    match e {
        ureq::Error::StatusCode(404) | ureq::Error::StatusCode(403) => NetErr::Missing,
        other => NetErr::Transient(other.to_string()),
    }
}

fn http_json(ag: &ureq::Agent, url: &str, bearer: Option<&str>) -> Result<Value, NetErr> {
    let mut req = ag.get(url);
    if let Some(k) = bearer {
        req = req.header("Authorization", &format!("Bearer {k}"));
    }
    let mut resp = req.call().map_err(classify_err)?;
    let text = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| NetErr::Transient(e.to_string()))?;
    serde_json::from_str(&text).map_err(|e| NetErr::Transient(format!("bad json: {e}")))
}

fn http_bytes(ag: &ureq::Agent, url: &str) -> Result<Vec<u8>, NetErr> {
    let mut resp = ag.get(url).call().map_err(classify_err)?;
    resp.body_mut()
        .with_config()
        .limit(25 * 1024 * 1024)
        .read_to_vec()
        .map_err(|e| NetErr::Transient(e.to_string()))
}

pub fn url_encode(s: &str) -> String {
    let mut o = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                o.push(b as char)
            }
            _ => o.push_str(&format!("%{b:02X}")),
        }
    }
    o
}

pub fn strip_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    let out = out
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&reg;", "®")
        .replace("&trade;", "™");
    let t = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 1500 {
        t.chars().take(1500).collect::<String>() + "…"
    } else {
        t
    }
}

fn image_ext(b: &[u8]) -> Option<&'static str> {
    let format = image::guess_format(b).ok()?;
    let ext = match format {
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Png => "png",
        image::ImageFormat::WebP => "webp",
        _ => return None,
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(b), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()?;
    Some(ext)
}

fn dimensions(path: &Path) -> Option<(u32, u32)> {
    image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .into_dimensions()
        .ok()
}

fn good_cover(path: &Option<PathBuf>) -> bool {
    path.as_deref()
        .and_then(dimensions)
        .is_some_and(|(w, h)| w >= 500 && h >= 750 && w <= h)
}

/// Saves validated image bytes as `<art>/<game>/<slot>.<ext>` and records the path.
fn store_art(db: &Db, art_dir: &Path, game: i64, slot: ArtSlot, name: &str, bytes: &[u8]) -> bool {
    let Some(ext) = image_ext(bytes) else {
        return false;
    };
    let dir = art_dir.join(game.to_string());
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let revision = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let path = dir.join(format!("{name}-{revision}.{ext}"));
    if std::fs::write(&path, bytes).is_err() {
        return false;
    }
    if db.set_provider_art(game, slot, &path).is_err() {
        let _ = std::fs::remove_file(&path);
        return false;
    }
    // Publish the complete new image first. A failed download/write must never
    // remove the previous working cover or change its database pointer.
    if let Ok(files) = std::fs::read_dir(&dir) {
        for file in files.flatten() {
            let old = file.path();
            let stem = old.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
            if old != path
                && (stem == name || stem.starts_with(&format!("{name}-")))
                && old
                    .extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| ["jpg", "png", "webp"].contains(&e))
            {
                let _ = std::fs::remove_file(old);
            }
        }
    }
    true
}

/// Looks for a file called `name` within `dir`, up to two levels (Steam's cache nests by hash).
fn find_file(dir: &Path, name: &str) -> Option<PathBuf> {
    let direct = dir.join(name);
    if direct.is_file() {
        return Some(direct);
    }
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        if e.path().is_dir() {
            let p = e.path().join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn steam_art_in(cache: &Path, appid: u32) -> [Option<PathBuf>; 4] {
    let dir = cache.join(appid.to_string());
    let find = |names: &[&str]| {
        names.iter().find_map(|name| {
            find_file(&dir, name).or_else(|| {
                let flat = cache.join(format!("{appid}_{name}"));
                flat.is_file().then_some(flat)
            })
        })
    };
    [
        find(&[
            "library_capsule_2x.jpg",
            "library_600x900_2x.jpg",
            "library_600x900.jpg",
            "library_600x900.png",
            "library_600x900.webp",
        ]),
        find(&["library_hero.jpg", "library_hero.png", "library_hero.webp"]),
        find(&["logo.png", "logo.webp"]),
        find(&["library_header.jpg", "header.jpg", "header.png"]),
    ]
}

fn local_steam_art(appid: u32) -> [Option<PathBuf>; 4] {
    let Some(root) = crate::detect::steam::steam_root() else {
        return [None, None, None, None];
    };
    steam_art_in(&root.join("appcache/librarycache"), appid)
}

struct Throttle {
    last: Instant,
    gap: Duration,
}
impl Throttle {
    fn wait(&mut self) {
        let el = self.last.elapsed();
        if el < self.gap {
            std::thread::sleep(self.gap - el);
        }
        self.last = Instant::now();
    }
}

fn resolve_appid(
    db: &Db,
    ag: &ureq::Agent,
    th: &mut Throttle,
    title: &str,
) -> Result<Option<u32>, NetErr> {
    let key = format!("steam:search:v2:{}", normalize_title(title));
    if let Ok(Some((body, at))) = db.meta_get(&key) {
        if crate::model::now_ts() - at < 30 * 86400 {
            return Ok(body.parse().ok());
        }
    }
    th.wait();
    let url = format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        url_encode(title)
    );
    let v = http_json(ag, &url, None)?;
    let want = normalize_title(title);
    let items = v.get("items").and_then(|i| i.as_array());
    let name_of = |it: &Value| it.get("name").and_then(|n| n.as_str()).map(normalize_title);
    let exact = items.and_then(|a| {
        a.iter()
            .find(|it| name_of(it).as_deref() == Some(want.as_str()))
    });
    // otherwise a near match: one name contains the other and they are about the same length
    let near = || {
        items.and_then(|a| {
            a.iter().find(|it| {
                name_of(it).is_some_and(|n| {
                    let (short, long) = if n.len() < want.len() {
                        (&n, &want)
                    } else {
                        (&want, &n)
                    };
                    short.len() >= 6
                        && long.starts_with(short.as_str())
                        && short.len() * 10 >= long.len() * 7
                })
            })
        })
    };
    let hit = exact
        .or_else(near)
        .and_then(|it| it.get("id").and_then(|i| i.as_u64()))
        .map(|i| i as u32);
    let _ = db.meta_put(&key, &hit.map(|h| h.to_string()).unwrap_or_default());
    Ok(hit)
}

/// For a demo or playtest, the id of the full game, read from the cached store details.
fn steam_fullgame_id(db: &Db, appid: u32) -> Option<u32> {
    let (body, _) = db.meta_get(&format!("steam:app:{appid}")).ok().flatten()?;
    let v: Value = serde_json::from_str(&body).ok()?;
    let id = &v[appid.to_string()]["data"]["fullgame"]["appid"];
    id.as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| id.as_u64().map(|n| n as u32))
}

/// "Some Game Demo" -> "Some Game": the title to search for when a demo has no portrait art.
fn without_demo_suffix(title: &str) -> Option<String> {
    let t = title.trim();
    for suffix in [" Demo", " Playtest", " Beta", " Prologue", " Free Trial"] {
        if let Some(base) = t.strip_suffix(suffix) {
            if base.trim().len() >= 3 {
                return Some(base.trim().to_string());
            }
        }
    }
    None
}

fn steam_asset_urls(appid: u32, assets: &Value, names: &[&str]) -> Vec<String> {
    let expected = format!("steam/apps/{appid}/${{FILENAME}}");
    let Some(format) = assets["asset_url_format"].as_str() else {
        return vec![];
    };
    let Some(tail) = format.strip_prefix(&expected) else {
        return vec![];
    };
    if !tail.is_empty()
        && !tail
            .strip_prefix("?t=")
            .is_some_and(|t| t.bytes().all(|b| b.is_ascii_digit()))
    {
        return vec![];
    }
    names
        .iter()
        .filter_map(|name| {
            let file = assets[name].as_str()?;
            if file.is_empty()
                || file.contains("..")
                || !file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"/_-.".contains(&b))
            {
                return None;
            }
            Some(format!(
                "https://shared.cloudflare.steamstatic.com/store_item_assets/{}",
                format.replace("${FILENAME}", file)
            ))
        })
        .collect()
}

fn steam_assets(db: &Db, ag: &ureq::Agent, th: &mut Throttle, appid: u32) -> Result<Value, NetErr> {
    let key = format!("steam:assets:{appid}");
    if let Ok(Some((body, at))) = db.meta_get(&key) {
        if crate::model::now_ts() - at < 7 * 86400 {
            if let Ok(value) = serde_json::from_str(&body) {
                return Ok(value);
            }
        }
    }
    let input = serde_json::json!({"ids":[{"appid":appid}],"context":{"language":"english","country_code":"US"},"data_request":{"include_assets":true}});
    th.wait();
    let value = http_json(
        ag,
        &format!(
            "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}",
            url_encode(&input.to_string())
        ),
        None,
    )?;
    let assets = value["response"]["store_items"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|i| i["appid"].as_u64() == Some(appid as u64) && i["success"] == 1)
        })
        .map(|i| i["assets"].clone())
        .unwrap_or(Value::Null);
    let _ = db.meta_put(&key, &assets.to_string());
    Ok(assets)
}

fn steam_details(
    db: &Db,
    ag: &ureq::Agent,
    th: &mut Throttle,
    appid: u32,
) -> Result<Option<MetadataUpdate>, NetErr> {
    let key = format!("steam:app:{appid}");
    let cached = db
        .meta_get(&key)
        .ok()
        .flatten()
        .filter(|(_, at)| crate::model::now_ts() - at < 30 * 86400);
    let v: Value = match cached {
        Some((body, _)) => serde_json::from_str(&body).unwrap_or(Value::Null),
        None => {
            th.wait();
            let v = http_json(
                ag,
                &format!("https://store.steampowered.com/api/appdetails?appids={appid}&l=english"),
                None,
            )?;
            let _ = db.meta_put(&key, &v.to_string());
            v
        }
    };
    let data = v
        .get(appid.to_string())
        .filter(|e| e.get("success").and_then(|s| s.as_bool()) == Some(true))
        .and_then(|e| e.get("data"));
    let Some(d) = data else { return Ok(None) };
    let s = |k: &str| d.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());
    let list = |k: &str| -> Option<String> {
        let a = d.get(k)?.as_array()?;
        let j = a
            .iter()
            .filter_map(|x| x.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        (!j.is_empty()).then_some(j)
    };
    let genres: Vec<String> = d
        .get("genres")
        .and_then(|g| g.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|g| {
                    g.get("description")
                        .and_then(|x| x.as_str())
                        .map(String::from)
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Some(MetadataUpdate {
        description: s("short_description")
            .map(|t| strip_html(&t))
            .filter(|t| !t.is_empty()),
        developer: list("developers"),
        publisher: list("publishers"),
        release_date: d
            .get("release_date")
            .filter(|r| r.get("coming_soon").and_then(|c| c.as_bool()) != Some(true))
            .and_then(|r| r.get("date"))
            .and_then(|x| x.as_str())
            .map(String::from)
            .filter(|t| !t.is_empty()),
        genres,
        source: Some("Steam Store".into()),
    }))
}

fn sgdb_art(
    ag: &ureq::Agent,
    th: &mut Throttle,
    key: &str,
    title: &str,
    appid: Option<u32>,
    kind: &str, // grids | heroes | logos
) -> Result<Option<String>, NetErr> {
    let extra = if kind == "grids" {
        "?dimensions=600x900&types=static"
    } else {
        "?types=static"
    };
    th.wait();
    let url = if let Some(id) = appid {
        format!("https://www.steamgriddb.com/api/v2/{kind}/steam/{id}{extra}")
    } else {
        let s = http_json(
            ag,
            &format!(
                "https://www.steamgriddb.com/api/v2/search/autocomplete/{}",
                url_encode(title)
            ),
            Some(key),
        )?;
        let want = normalize_title(title);
        let id = s
            .get("data")
            .and_then(|d| d.as_array())
            .and_then(|a| {
                a.iter().find(|g| {
                    g.get("name")
                        .and_then(|n| n.as_str())
                        .is_some_and(|n| normalize_title(n) == want)
                })
            })
            .and_then(|g| g.get("id").and_then(|i| i.as_u64()));
        let Some(id) = id else { return Ok(None) };
        th.wait();
        format!("https://www.steamgriddb.com/api/v2/{kind}/game/{id}{extra}")
    };
    let v = http_json(ag, &url, Some(key))?;
    Ok(v.get("data")
        .and_then(|d| d.as_array())
        .and_then(|a| a.first())
        .and_then(|g| g.get("url"))
        .and_then(|u| u.as_str())
        .filter(|u| u.starts_with("https://"))
        .map(String::from))
}

/// Processes one game. Returns `(changed, network_failed)`.
fn process(
    db: &Db,
    ag: &ureq::Agent,
    th: &mut Throttle,
    art_dir: &Path,
    req: &MetaRequest,
    set: &MetaSettings,
    catalog: &[CachedGame],
) -> (bool, bool) {
    let mut changed = false;
    let mut net_failed = false;
    let mut appid = req.steam_appid;
    let (cover0, bg0, logo0) = db.game_art(req.game_id).unwrap_or((None, None, None));
    let have = |p: &Option<PathBuf>| p.as_ref().is_some_and(|p| p.exists());
    let upgrade_key = format!("artwork:portrait-v2:{}", req.game_id);
    let upgrade = db.meta_get(&upgrade_key).ok().flatten().is_none();
    let (mut have_cover, mut have_bg, mut have_logo) = (
        good_cover(&cover0) && !(upgrade && set.online),
        have(&bg0),
        have(&logo0),
    );

    // 1. local Steam library cache — works offline
    if let Some(id) = appid {
        let [cover, hero, logo, _header] = local_steam_art(id);
        let read = |p: &Option<PathBuf>| p.as_ref().and_then(|p| std::fs::read(p).ok());
        if !(have_cover || upgrade && set.online) {
            if let Some(b) = read(&cover).filter(|_| good_cover(&cover)) {
                have_cover = store_art(db, art_dir, req.game_id, ArtSlot::Cover, "cover", &b);
                changed |= have_cover;
            }
        }
        if !have_bg {
            if let Some(b) = read(&hero) {
                have_bg = store_art(
                    db,
                    art_dir,
                    req.game_id,
                    ArtSlot::Background,
                    "background",
                    &b,
                );
                changed |= have_bg;
            }
        }
        if !have_logo {
            if let Some(b) = read(&logo) {
                have_logo = store_art(db, art_dir, req.game_id, ArtSlot::Logo, "logo", &b);
                changed |= have_logo;
            }
        }
    }

    if set.online {
        // Prefer real first-party portraits already associated with the game in
        // Epic/Xbox. Never replace a user-selected cover (stored separately).
        let identifiers=db.conn().prepare("SELECT platform,external_id FROM installs WHERE game_id=?1 AND external_id IS NOT NULL")
            .ok().and_then(|mut stmt|stmt.query_map([req.game_id],|row|Ok((crate::model::Platform::from_str(&row.get::<_,String>(0)?),row.get::<_,String>(1)?)))
                .ok().map(|rows|rows.flatten().collect::<Vec<_>>())).unwrap_or_default();
        for game in launcher_cache::find_art(catalog, &req.title, &identifiers) {
            for (present, slot, name, url) in [
                (have_cover, ArtSlot::Cover, "cover", game.cover.as_deref()),
                (
                    have_bg,
                    ArtSlot::Background,
                    "background",
                    game.background.as_deref(),
                ),
                (have_logo, ArtSlot::Logo, "logo", game.logo.as_deref()),
            ] {
                if present {
                    continue;
                }
                if let Some(url) = url {
                    th.wait();
                    if let Ok(bytes) = http_bytes(ag, url) {
                        if store_art(db, art_dir, req.game_id, slot, name, &bytes) {
                            changed = true;
                            match slot {
                                ArtSlot::Cover => have_cover = true,
                                ArtSlot::Background => have_bg = true,
                                ArtSlot::Logo => have_logo = true,
                            }
                        }
                    }
                }
            }
        }
        // 2. Steam store: resolve id for non-Steam games only on an exact title match
        if appid.is_none() {
            match resolve_appid(db, ag, th, &req.title) {
                Ok(id) => appid = id,
                Err(NetErr::Transient(e)) => {
                    tracing::debug!("metadata lookup failed: {e}");
                    net_failed = true;
                }
                Err(NetErr::Missing) => {}
            }
        }
        if let (Some(id), false) = (appid, net_failed) {
            match steam_details(db, ag, th, id) {
                Ok(Some(m)) => {
                    if db.set_metadata(req.game_id, &m).is_ok() {
                        changed = true;
                    }
                }
                Ok(None) => {}
                Err(NetErr::Transient(e)) => {
                    tracing::debug!("steam details failed: {e}");
                    net_failed = true;
                }
                Err(NetErr::Missing) => {}
            }
            let cdn = format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{id}");
            let assets = if !have_cover || !have_bg {
                match steam_assets(db, ag, th, id) {
                    Ok(assets) => assets,
                    Err(NetErr::Transient(_)) => {
                        net_failed = true;
                        Value::Null
                    }
                    Err(NetErr::Missing) => Value::Null,
                }
            } else {
                Value::Null
            };
            let wants: [(bool, ArtSlot, &str, &[&str]); 3] = [
                (
                    have_cover,
                    ArtSlot::Cover,
                    "cover",
                    &["library_600x900_2x.jpg", "library_600x900.jpg"],
                ),
                (
                    have_bg,
                    ArtSlot::Background,
                    "background",
                    &["library_hero.jpg", "page_bg_generated_v6b.jpg"],
                ),
                (have_logo, ArtSlot::Logo, "logo", &["logo.png"]),
            ];
            for (have_it, slot, name, files) in wants {
                if have_it || net_failed {
                    continue;
                }
                let names: &[&str] = match slot {
                    ArtSlot::Cover => &["library_capsule_2x", "library_capsule"],
                    ArtSlot::Background => &["library_hero_2x", "library_hero"],
                    ArtSlot::Logo => &["library_logo"],
                };
                let urls = steam_asset_urls(id, &assets, names)
                    .into_iter()
                    .chain(files.iter().map(|f| format!("{cdn}/{f}")));
                for url in urls {
                    th.wait();
                    match http_bytes(ag, &url) {
                        Ok(b) => {
                            if store_art(db, art_dir, req.game_id, slot, name, &b) {
                                changed = true;
                                match slot {
                                    ArtSlot::Cover => have_cover = true,
                                    ArtSlot::Background => have_bg = true,
                                    ArtSlot::Logo => have_logo = true,
                                }
                                break;
                            }
                        }
                        Err(NetErr::Missing) => continue,
                        Err(NetErr::Transient(e)) => {
                            tracing::debug!("art download failed: {e}");
                            net_failed = true;
                            break;
                        }
                    }
                }
            }
        }
        // 2b. A demo or playtest has no portrait of its own: borrow the full game's.
        if !have_cover && !net_failed {
            let parent = appid.and_then(|id| steam_fullgame_id(db, id)).or_else(|| {
                let base = without_demo_suffix(&req.title)?;
                resolve_appid(db, ag, th, &base).unwrap_or_default()
            });
            if let Some(pid) = parent {
                let cdn = format!("https://cdn.cloudflare.steamstatic.com/steam/apps/{pid}");
                for f in ["library_600x900_2x.jpg", "library_600x900.jpg"] {
                    th.wait();
                    if let Ok(b) = http_bytes(ag, &format!("{cdn}/{f}")) {
                        if store_art(db, art_dir, req.game_id, ArtSlot::Cover, "cover", &b) {
                            changed = true;
                            have_cover = true;
                            break;
                        }
                    }
                }
            }
        }
        // 3. SteamGridDB for what is still missing (requires the user's key)
        if !set.steamgriddb_key.is_empty() && !net_failed {
            let key = set.steamgriddb_key.as_str();
            for (have_it, slot, name, kind) in [
                (have_cover, ArtSlot::Cover, "cover", "grids"),
                (have_bg, ArtSlot::Background, "background", "heroes"),
                (have_logo, ArtSlot::Logo, "logo", "logos"),
            ] {
                if have_it {
                    continue;
                }
                match sgdb_art(ag, th, key, &req.title, appid, kind) {
                    Ok(Some(url)) => {
                        th.wait();
                        if let Ok(b) = http_bytes(ag, &url) {
                            changed |= store_art(db, art_dir, req.game_id, slot, name, &b);
                        }
                    }
                    Ok(None) | Err(NetErr::Missing) => {}
                    Err(NetErr::Transient(_)) => {
                        net_failed = true;
                        break;
                    }
                }
            }
        }
    }
    // 4. Nothing found anywhere: use the program's own icon so the game still gets a recognisable tile.
    if !have_cover && !have(&cover0) && !net_failed {
        let exe: Option<PathBuf> = db
            .conn()
            .prepare("SELECT exe FROM installs WHERE game_id=?1 AND exe IS NOT NULL ORDER BY is_default DESC")
            .ok()
            .and_then(|mut st| {
                st.query_map([req.game_id], |r| r.get::<_, String>(0))
                    .ok()
                    .map(|rows| rows.flatten().map(PathBuf::from).find(|p| p.is_file()))
            })
            .flatten();
        if let Some(png) = exe.and_then(|e| crate::exeicon::exe_icon_png(&e)) {
            changed |= store_art(db, art_dir, req.game_id, ArtSlot::Cover, "icon", &png);
        }
    }
    if !net_failed && set.online {
        let _ = db.meta_put(&upgrade_key, "checked");
    }
    (changed, net_failed)
}

fn worker(
    rx: Receiver<MetaCmd>,
    db_path: PathBuf,
    art_dir: PathBuf,
    settings: Arc<dyn Fn() -> MetaSettings + Send + Sync>,
    on_update: Arc<dyn Fn(i64) + Send + Sync>,
) {
    let Ok(db) = Db::open(&db_path) else { return };
    // Revisit covers once when the provider pipeline changes, including old
    // cached landscape banners which were previously considered complete.
    if db
        .meta_get("artwork:revision")
        .ok()
        .flatten()
        .is_none_or(|(v, _)| v != "2")
    {
        let _ = db
            .conn()
            .execute("UPDATE games SET meta_checked_at=NULL", []);
        let _ = db.meta_put("artwork:revision", "2");
    }
    let mut catalog = launcher_cache::load();
    let mut catalog_loaded = Instant::now();
    let ag = agent();
    let mut th = Throttle {
        last: Instant::now()
            .checked_sub(Duration::from_secs(10))
            .unwrap_or_else(Instant::now),
        gap: Duration::from_millis(1300),
    };
    let mut queue: std::collections::VecDeque<MetaRequest> = Default::default();
    let mut backoff_until: Option<Instant> = None;
    // Games that still lack a metadata check (first run, or a network failure cleared the queue)
    // are picked up again from the database whenever the queue runs dry.
    // `Instant - Duration` panics when the PC booted less than that long ago
    let mut last_refill = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .unwrap_or_else(Instant::now);
    loop {
        if queue.is_empty()
            && backoff_until.is_none_or(|t| Instant::now() >= t)
            && last_refill.elapsed() > Duration::from_secs(60)
        {
            last_refill = Instant::now();
            if settings().online {
                let cutoff = crate::model::now_ts() - 30 * 86400;
                if let Ok(rows) = db.games_needing_metadata(cutoff) {
                    queue.extend(rows.into_iter().take(1000).map(
                        |(game_id, title, steam_appid)| MetaRequest {
                            game_id,
                            title,
                            steam_appid,
                        },
                    ));
                }
            }
        }
        // drain commands
        let cmd = if queue.is_empty() || backoff_until.is_some_and(|t| Instant::now() < t) {
            match rx.recv_timeout(Duration::from_secs(30)) {
                Ok(c) => Some(c),
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => None,
                Err(_) => return,
            }
        } else {
            rx.try_recv().ok()
        };
        match cmd {
            Some(MetaCmd::Shutdown) => return,
            Some(MetaCmd::Enqueue(v)) => queue.extend(v),
            Some(MetaCmd::Refresh(r)) => {
                backoff_until = None;
                queue.push_front(r);
            }
            None => {}
        }
        if backoff_until.is_some_and(|t| Instant::now() < t) {
            continue;
        }
        let Some(req) = queue.pop_front() else {
            continue;
        };
        let set = settings();
        if catalog_loaded.elapsed() > Duration::from_secs(60) {
            catalog = launcher_cache::load();
            catalog_loaded = Instant::now();
        }
        let (changed, net_failed) = process(&db, &ag, &mut th, &art_dir, &req, &set, &catalog);
        if net_failed {
            // Offline or rate-limited: pause for a while and leave the game unchecked for the next run.
            backoff_until = Some(Instant::now() + Duration::from_secs(120));
            queue.clear();
        } else {
            let _ = db.mark_meta_checked(req.game_id);
        }
        if changed {
            on_update(req.game_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_html_and_entities() {
        assert_eq!(
            strip_html("<b>Hello</b> &amp; welcome<br>to&nbsp;it"),
            "Hello & welcome to it"
        );
        assert!(strip_html(&"a".repeat(3000)).chars().count() <= 1501);
    }

    #[test]
    fn url_encoding() {
        assert_eq!(url_encode("Hades II"), "Hades%20II");
        assert_eq!(url_encode("a&b=c"), "a%26b%3Dc");
    }

    #[test]
    fn image_validation_rejects_junk() {
        assert_eq!(image_ext(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 0]), None);
        assert_eq!(image_ext(b"<html>not an image</html>"), None);
        assert_eq!(image_ext(&vec![0u8; 2000]), None);
    }

    #[test]
    fn steam_cache_supports_flat_and_nested_layouts_and_image_formats() {
        let dir = crate::testutil::tmp().unwrap();
        let cache = dir.path();
        let flat = cache.join("123_library_600x900.png");
        std::fs::write(&flat, b"fixture").unwrap();
        assert_eq!(steam_art_in(cache, 123)[0].as_ref(), Some(&flat));
        let nested = cache.join("456/hash");
        std::fs::create_dir_all(&nested).unwrap();
        for file in [
            "library_600x900.webp",
            "library_hero.jpg",
            "logo.png",
            "library_header.jpg",
        ] {
            std::fs::write(nested.join(file), b"fixture").unwrap();
        }
        assert!(steam_art_in(cache, 456).iter().all(Option::is_some));
        assert!(steam_art_in(cache, 789).iter().all(Option::is_none));
    }

    #[test]
    fn offline_processing_uses_local_art_and_never_invents_data() {
        let dir = crate::testutil::tmp().unwrap();
        let db = Db::open(&dir.path().join("x.db")).unwrap();
        let ag = agent();
        let mut th = Throttle {
            last: Instant::now(),
            gap: Duration::ZERO,
        };
        let set = MetaSettings {
            online: false,
            steamgriddb_key: String::new(),
        };
        let mut db2 = Db::open(&dir.path().join("x.db")).unwrap();
        let mut d = crate::model::Discovered::new(
            crate::model::Platform::Gog,
            "Obscure Thing",
            crate::model::Launch::Uri("goggalaxy://x".into()),
            "t",
        );
        d.external_id = Some("1".into());
        let (g, _, _) = db2.upsert_discovered(&d).unwrap();
        let req = MetaRequest {
            game_id: g,
            title: "Obscure Thing".into(),
            steam_appid: None,
        };
        let (changed, failed) = process(&db, &ag, &mut th, dir.path(), &req, &set, &[]);
        assert!(!changed && !failed);
        let games = db.load_games().unwrap();
        assert!(games[0].description.is_none() && games[0].cover_path.is_none());
    }

    #[test]
    fn hashed_steam_assets_use_portraits_and_reject_untrusted_paths() {
        let assets = serde_json::json!({"asset_url_format":"steam/apps/123/${FILENAME}?t=42","library_capsule_2x":"abcdef/library_capsule_2x.jpg","library_capsule":"../other.jpg"});
        let urls = steam_asset_urls(123, &assets, &["library_capsule_2x", "library_capsule"]);
        assert_eq!(urls,vec!["https://shared.cloudflare.steamstatic.com/store_item_assets/steam/apps/123/abcdef/library_capsule_2x.jpg?t=42"]);
        assert!(steam_asset_urls(124, &assets, &["library_capsule_2x"]).is_empty());
    }

    #[test]
    fn banners_and_small_posters_need_upgrading() {
        let dir = crate::testutil::tmp().unwrap();
        for (name, w, h, good) in [
            ("banner", 460, 215, false),
            ("small", 300, 450, false),
            ("poster", 600, 900, true),
        ] {
            let path = dir.path().join(format!("{name}.png"));
            image::RgbaImage::new(w, h).save(&path).unwrap();
            assert_eq!(good_cover(&Some(path)), good);
        }
    }
}

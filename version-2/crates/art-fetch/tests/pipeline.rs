//! End-to-end runs against recorded-style answers. No network is used.

use art_fetch::{
    load_record, run, Cancel, Config, Event, Game, Job, Location, Platform, Response, Slot, Source,
    Transport, TransportError,
};
use image::ImageEncoder;
use std::path::Path;
use std::sync::{Arc, Mutex};

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out)
        .write_image(
            &vec![90u8; (w * h * 3) as usize],
            w,
            h,
            image::ExtendedColorType::Rgb8,
        )
        .unwrap();
    out
}

fn png(w: u32, h: u32, shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            &vec![shade; (w * h * 4) as usize],
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
    out
}

/// A status and body, or a connection failure.
type Answer = Result<(u16, Vec<u8>), String>;

/// Answers by URL prefix (longest wins); anything else is a 404. Records every request.
#[derive(Default)]
struct Fake {
    routes: Vec<(String, Answer)>,
    seen: Mutex<Vec<String>>,
    headers: Mutex<Vec<String>>,
}

impl Fake {
    fn on(mut self, prefix: &str, status: u16, body: impl Into<Vec<u8>>) -> Fake {
        self.routes.push((prefix.into(), Ok((status, body.into()))));
        self
    }
    fn down(mut self, prefix: &str) -> Fake {
        self.routes
            .push((prefix.into(), Err("connection refused".into())));
        self
    }
    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

impl Transport for Fake {
    fn get(&self, url: &str, headers: &[(&str, &str)], _: u64) -> Result<Response, TransportError> {
        self.seen.lock().unwrap().push(url.to_string());
        for (k, v) in headers {
            self.headers.lock().unwrap().push(format!("{k}: {v}"));
        }
        let hit = self
            .routes
            .iter()
            .filter(|(p, _)| url.starts_with(p.as_str()))
            .max_by_key(|(p, _)| p.len());
        match hit {
            Some((_, Ok((status, body)))) => Ok(Response {
                status: *status,
                body: if *status == 200 { body.clone() } else { vec![] },
            }),
            Some((_, Err(e))) => Err(TransportError::Connection(e.clone())),
            None => Ok(Response {
                status: 404,
                body: vec![],
            }),
        }
    }
}

fn config(cache: &Path) -> Config {
    let mut c = Config::new(cache);
    c.steam = Location::Off;
    c.epic = Location::Off;
    c.xbox = Location::Off;
    c.program_icons = false;
    c.pace = false;
    c
}

fn go(cfg: &Config, games: &[Game], t: &Fake) -> Vec<Event> {
    let mut events = Vec::new();
    run(cfg, games, t, &Cancel::new(), &mut |e| events.push(e));
    events
}

fn arts(events: &[Event]) -> Vec<(Slot, Source, bool)> {
    events
        .iter()
        .filter_map(|e| match e {
            Event::Art(a) => Some((a.slot, a.source, a.low_res)),
            _ => None,
        })
        .collect()
}

fn done(events: &[Event]) -> art_fetch::Outcome {
    events
        .iter()
        .find_map(|e| match e {
            Event::Done(o) => Some(o.clone()),
            _ => None,
        })
        .expect("a Done event")
}

const STORE: &str = "https://store.steampowered.com/api/";
const ITEMS: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/";
const IMG: &str = "https://shared.steamstatic.com/store_item_assets/steam/apps/";

fn details_json(appid: u32) -> String {
    format!(
        r#"{{"{appid}":{{"success":true,"data":{{"type":"game","short_description":"A test game.",
        "developers":["Test Dev"],"publishers":["Test Pub"],"genres":[{{"description":"Puzzle"}}],
        "release_date":{{"coming_soon":false,"date":"1 Jan, 2020"}}}}}}}}"#
    )
}

fn items_json(appid: u32) -> String {
    format!(
        r#"{{"response":{{"store_items":[{{"appid":{appid},"success":1,"assets":{{
        "asset_url_format":"steam/apps/{appid}/${{FILENAME}}?t=5",
        "library_capsule_2x":"abc/library_capsule_2x.jpg"}}}}]}}}}"#
    )
}

#[test]
fn local_steam_art_first_then_an_online_upgrade_then_nothing_to_do() {
    let tmp = tempfile::tempdir().unwrap();
    let steam = tmp.path().join("steam");
    let cached = steam.join("appcache/librarycache/620/0abc");
    std::fs::create_dir_all(&cached).unwrap();
    std::fs::write(cached.join("library_capsule.jpg"), jpeg(300, 450)).unwrap();
    std::fs::write(cached.join("library_hero.jpg"), jpeg(1920, 620)).unwrap();
    std::fs::write(cached.join("logo.png"), png(640, 360, 0)).unwrap();

    let t = Fake::default()
        .on(
            &format!("{STORE}appdetails?appids=620"),
            200,
            details_json(620),
        )
        .on(ITEMS, 200, items_json(620))
        .on(
            &format!("{IMG}620/abc/library_capsule_2x.jpg"),
            200,
            jpeg(600, 900),
        );
    let mut cfg = config(&tmp.path().join("cache"));
    cfg.steam = Location::Path(steam);
    let mut game = Game::new("1", "Some Steam Game", Platform::Steam);
    game.steam_appid = Some(620);

    let events = go(&cfg, std::slice::from_ref(&game), &t);
    assert_eq!(
        arts(&events),
        vec![
            (Slot::Cover, Source::SteamLibraryCache, true),
            (Slot::Background, Source::SteamLibraryCache, false),
            (Slot::Logo, Source::SteamLibraryCache, false),
            (Slot::Cover, Source::SteamStore, false),
        ]
    );
    let out = done(&events);
    assert!(out.missing.is_empty() && out.low_res.is_empty() && !out.retry_later);
    let rec = load_record(&cfg.cache_dir, "1").unwrap();
    let d = rec.details.clone().unwrap();
    assert_eq!(d.developer.as_deref(), Some("Test Dev"));
    assert_eq!(d.genres, vec!["Puzzle"]);
    assert_eq!(d.sources, vec![Source::SteamStore]);
    assert!(rec.checked_at > 0 && rec.complete());
    assert_eq!(rec.entry(Slot::Cover).unwrap().width, 600);
    // never asked for a title: the app id was known
    assert!(t.seen().iter().all(|u| !u.contains("storesearch")));

    let t2 = Fake::default();
    let again = go(&cfg, &[game], &t2);
    assert!(
        t2.seen().is_empty(),
        "a complete game is not asked about again"
    );
    assert!(arts(&again).is_empty());
    assert!(!done(&again).retry_later);
}

#[test]
fn offline_runs_keep_the_game_for_later_and_resume() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let game = Game::new("g", "Portal 2", Platform::Other);

    let down = Fake::default().down("https://");
    let events = go(&cfg, std::slice::from_ref(&game), &down);
    assert!(events.iter().any(|e| matches!(e, Event::Offline { .. })));
    assert!(done(&events).retry_later);
    assert_eq!(down.seen().len(), 1, "one failed request is enough to stop");
    assert_eq!(load_record(tmp.path(), "g").unwrap().checked_at, 0);
    match events.last() {
        Some(Event::Finished(s)) => assert!(s.offline.is_some() && s.retry_later == 1),
        other => panic!("{other:?}"),
    }

    let up = Fake::default()
        .on(
            &format!("{STORE}storesearch/"),
            200,
            r#"{"items":[{"type":"app","name":"Portal 2","id":620},{"type":"app","name":"Portal","id":400}]}"#,
        )
        .on(&format!("{STORE}appdetails?appids=620"), 200, details_json(620))
        .on(ITEMS, 200, items_json(620))
        .on(&format!("{IMG}620/abc/library_capsule_2x.jpg"), 200, jpeg(600, 900))
        .on(&format!("{IMG}620/library_hero.jpg"), 200, jpeg(1920, 620))
        .on(&format!("{IMG}620/logo.png"), 200, png(640, 360, 0));
    let events = go(&cfg, &[game], &up);
    assert_eq!(arts(&events).len(), 3);
    let rec = load_record(tmp.path(), "g").unwrap();
    assert_eq!(rec.resolved_appid, Some(620));
    assert!(rec.checked_at > 0);
    assert!(up.seen()[0].contains("storesearch/?term=Portal%202"));
}

#[test]
fn an_unmatched_game_gets_nothing_and_is_not_asked_again_soon() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let game = Game::new("u", "Portal", Platform::Gog);
    // Only the sequel exists in the answer: no guess is made.
    let t = Fake::default().on(
        &format!("{STORE}storesearch/"),
        200,
        r#"{"items":[{"type":"app","name":"Portal 2","id":620}]}"#,
    );
    let events = go(&cfg, std::slice::from_ref(&game), &t);
    assert!(arts(&events).is_empty());
    assert!(!events.iter().any(|e| matches!(e, Event::Details { .. })));
    let out = done(&events);
    assert_eq!(out.missing, vec![Slot::Cover, Slot::Background, Slot::Logo]);
    assert!(!out.retry_later);
    let rec = load_record(tmp.path(), "u").unwrap();
    assert!(rec.details.is_none() && rec.resolved_appid.is_none());

    let t2 = Fake::default();
    go(&cfg, &[game], &t2);
    assert!(t2.seen().is_empty());
}

#[test]
fn a_rejected_steamgriddb_key_warns_once_and_is_not_sent_again() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = config(tmp.path());
    cfg.steamgriddb_key = Some(" user-key ".into());
    let t = Fake::default()
        .on(&format!("{STORE}storesearch/"), 200, r#"{"items":[]}"#)
        .on("https://www.steamgriddb.com/", 401, "");
    let games = [
        Game::new("a", "First Thing", Platform::Other),
        Game::new("b", "Second Thing", Platform::Other),
    ];
    let events = go(&cfg, &games, &t);
    let warnings = events
        .iter()
        .filter(|e| matches!(e, Event::Warning { .. }))
        .count();
    assert_eq!(warnings, 1);
    let sgdb = t
        .seen()
        .iter()
        .filter(|u| u.contains("steamgriddb"))
        .count();
    assert_eq!(sgdb, 1);
    assert!(t
        .headers
        .lock()
        .unwrap()
        .contains(&"Authorization: Bearer user-key".to_string()));
}

#[test]
fn steamgriddb_fills_what_the_stores_lack() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = config(tmp.path());
    cfg.steamgriddb_key = Some("k".into());
    let t = Fake::default()
        .on(&format!("{STORE}storesearch/"), 200, r#"{"items":[]}"#)
        .on(
            "https://www.steamgriddb.com/api/v2/search/autocomplete/",
            200,
            r#"{"data":[{"id":77,"name":"Indie Thing"}]}"#,
        )
        .on(
            "https://www.steamgriddb.com/api/v2/grids/game/77",
            200,
            r#"{"data":[{"url":"https://cdn2.steamgriddb.com/grid/x.png"}]}"#,
        )
        .on(
            "https://cdn2.steamgriddb.com/grid/x.png",
            200,
            png(600, 900, 1),
        );
    let events = go(&cfg, &[Game::new("i", "Indie Thing", Platform::Other)], &t);
    assert_eq!(
        arts(&events),
        vec![(Slot::Cover, Source::SteamGridDb, false)]
    );
    assert_eq!(load_record(tmp.path(), "i").unwrap().sgdb_id, Some(77));
}

#[test]
fn refresh_replaces_only_with_a_good_new_file() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = config(tmp.path());
    let mut game = Game::new("r", "Refresh Me", Platform::Steam);
    game.steam_appid = Some(5);
    let ok = Fake::default()
        .on(&format!("{STORE}appdetails"), 200, details_json(5))
        .on(
            &format!("{IMG}5/library_600x900_2x.jpg"),
            200,
            jpeg(600, 900),
        );
    go(&cfg, std::slice::from_ref(&game), &ok);
    let first = load_record(tmp.path(), "r").unwrap();
    let cover = first.entry(Slot::Cover).unwrap().clone();

    cfg.force = true;
    let failing = Fake::default()
        .on(&format!("{STORE}appdetails"), 200, details_json(5))
        .on("https://shared.steamstatic.com/", 503, "");
    let events = go(&cfg, std::slice::from_ref(&game), &failing);
    assert!(done(&events).retry_later);
    let after = load_record(tmp.path(), "r").unwrap();
    assert_eq!(after.entry(Slot::Cover), Some(&cover));
    assert!(tmp.path().join("r").join(&cover.file).is_file());

    // the same image again is not written twice
    let same = Fake::default()
        .on(&format!("{STORE}appdetails"), 200, details_json(5))
        .on(
            &format!("{IMG}5/library_600x900_2x.jpg"),
            200,
            jpeg(600, 900),
        );
    let events = go(&cfg, &[game], &same);
    assert!(arts(&events).is_empty());
}

#[test]
fn a_demo_borrows_the_full_games_cover() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let mut game = Game::new("d", "Space Thing Demo", Platform::Steam);
    game.steam_appid = Some(11);
    let t = Fake::default()
        .on(
            &format!("{STORE}appdetails?appids=11"),
            200,
            r#"{"11":{"success":true,"data":{"type":"demo","fullgame":{"appid":"10"}}}}"#,
        )
        .on(
            &format!("{IMG}10/library_600x900_2x.jpg"),
            200,
            jpeg(600, 900),
        );
    let events = go(&cfg, &[game], &t);
    assert_eq!(
        arts(&events),
        vec![(Slot::Cover, Source::SteamStore, false)]
    );
}

#[test]
fn epic_and_gog_games_use_the_gog_database_by_id() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let mut game = Game::new("e", "Epic Thing", Platform::Epic);
    game.store_ids = vec!["EpicThingApp".into()];
    let fmt =
        |h: &str| format!("https://images.gog.com/{h}{{formatter}}.{{ext}}?namespace=gamesdb");
    let body = format!(
        r#"{{"game":{{"vertical_cover":{{"url_format":"{}"}},"background":{{"url_format":"{}"}},
        "logo":{{"url_format":"{}"}},"summary":{{"*":"From the database."}},"developers":[{{"name":"Dev"}}],
        "genres":[{{"name":{{"*":"Action"}}}}]}}}}"#,
        fmt("c"),
        fmt("b"),
        fmt("l")
    );
    let t = Fake::default()
        .on(
            "https://gamesdb.gog.com/platforms/epic/external_releases/EpicThingApp",
            200,
            body,
        )
        .on("https://images.gog.com/c.jpg", 200, jpeg(600, 800))
        .on("https://images.gog.com/b.jpg", 200, jpeg(1920, 1080))
        .on("https://images.gog.com/l.png", 200, png(500, 200, 3))
        .on(&format!("{STORE}storesearch/"), 200, r#"{"items":[]}"#);
    let events = go(&cfg, &[game], &t);
    assert_eq!(
        arts(&events),
        vec![
            (Slot::Cover, Source::GogGamesDb, false),
            (Slot::Background, Source::GogGamesDb, false),
            (Slot::Logo, Source::GogGamesDb, false),
        ]
    );
    let rec = load_record(tmp.path(), "e").unwrap();
    assert_eq!(rec.details.unwrap().sources, vec![Source::GogGamesDb]);
}

#[test]
fn xbox_games_use_the_microsoft_catalogue() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let mut game = Game::new("x", "Xbox Thing", Platform::Xbox);
    game.store_ids = vec!["9ABCDEFGHJKL".into()];
    let t = Fake::default()
        .on(
            "https://displaycatalog.mp.microsoft.com/v7.0/products?bigIds=9ABCDEFGHJKL",
            200,
            r#"{"Products":[{"LocalizedProperties":[{"DeveloperName":"D","PublisherName":"P","ShortDescription":"S",
              "Images":[{"ImagePurpose":"Poster","Uri":"//store-images.s-microsoft.com/image/p","Width":1440,"Height":2160}]}],
              "Properties":{"Category":"Action"}}]}"#,
        )
        .on("https://store-images.s-microsoft.com/image/p", 200, jpeg(720, 1080))
        .on(&format!("{STORE}storesearch/"), 200, r#"{"items":[]}"#);
    let events = go(&cfg, &[game], &t);
    assert_eq!(
        arts(&events),
        vec![(Slot::Cover, Source::MicrosoftStore, false)]
    );
}

#[test]
fn junk_and_wrong_shapes_are_never_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let mut game = Game::new("j", "Junk", Platform::Steam);
    game.steam_appid = Some(9);
    let mut cut = jpeg(600, 900);
    cut.truncate(cut.len() / 2);
    let t = Fake::default()
        .on(&format!("{STORE}appdetails"), 200, details_json(9))
        .on(&format!("{IMG}9/library_600x900_2x.jpg"), 200, cut)
        .on(&format!("{IMG}9/library_600x900.jpg"), 200, jpeg(460, 215))
        .on(
            &format!("{IMG}9/library_hero.jpg"),
            200,
            "<html>error page</html>",
        )
        .on(&format!("{IMG}9/logo.png"), 200, png(600, 900, 0));
    let events = go(&cfg, &[game], &t);
    assert_eq!(arts(&events), vec![]);
}

#[test]
fn offline_mode_reads_only_this_pc() {
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = config(tmp.path());
    cfg.online = false;
    let t = Fake::default();
    let events = go(&cfg, &[Game::new("o", "Anything", Platform::Other)], &t);
    assert!(t.seen().is_empty());
    assert!(!done(&events).retry_later);
}

#[test]
fn cancelling_first_sends_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let t = Fake::default();
    let cancel = Cancel::new();
    cancel.cancel();
    let mut events = Vec::new();
    let s = run(
        &cfg,
        &[Game::new("c", "Anything", Platform::Other)],
        &t,
        &cancel,
        &mut |e| events.push(e),
    );
    assert!(s.cancelled && t.seen().is_empty());
    assert!(matches!(events.last(), Some(Event::Finished(_))));
}

#[test]
fn a_job_runs_on_its_own_thread_and_ends_with_finished() {
    let tmp = tempfile::tempdir().unwrap();
    let cfg = config(tmp.path());
    let t = Arc::new(Fake::default().on(&format!("{STORE}storesearch/"), 200, r#"{"items":[]}"#));
    let games = (0..5)
        .map(|i| Game::new(i.to_string(), format!("Title {i}"), Platform::Other))
        .collect();
    let job = Job::start_with(cfg, games, t.clone()).unwrap();
    let mut done_count = 0;
    loop {
        match job.events().recv().unwrap() {
            Event::Done(_) => done_count += 1,
            Event::Finished(s) => {
                assert_eq!(s.games, 5);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(done_count, 5);
    assert!(job.wait().is_some());
    assert_eq!(t.seen().len(), 5);
}

#[cfg(windows)]
#[test]
fn a_program_icon_is_kept_apart_from_covers() {
    let exe = Path::new(r"C:\Windows\System32\notepad.exe");
    if !exe.exists() {
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let mut cfg = config(tmp.path());
    cfg.online = false;
    cfg.program_icons = true;
    let mut game = Game::new("p", "Tool", Platform::Other);
    game.exe = Some(exe.to_path_buf());
    let events = go(&cfg, &[game], &Fake::default());
    assert_eq!(
        arts(&events),
        vec![(Slot::Icon, Source::ProgramIcon, false)]
    );
    assert_eq!(
        done(&events).missing,
        vec![Slot::Cover, Slot::Background, Slot::Logo]
    );
}

#[test]
fn epic_launcher_cache_details_arrive_offline_and_its_art_online() {
    let tmp = tempfile::tempdir().unwrap();
    let epic = tmp.path().join("epic");
    let prod = epic.join("cache/prod");
    std::fs::create_dir_all(prod.join("account/a")).unwrap();
    std::fs::write(
        prod.join("account/a/library-cache.json"),
        r#"{"items":[{"appId":{"appName":"CacheApp","itemId":"i1","namespaceId":"n1"}}]}"#,
    )
    .unwrap();
    std::fs::write(
        prod.join("catalog-cache.json"),
        r#"{"items":{"k":{"item":{"id":"i1","namespace":"n1","title":"Cache Game","mainGameItem":null,
           "description":"From the launcher.","developer":"Cache Dev",
           "keyImages":[{"type":"DieselGameBoxTall","url":"https://cdn1.epicgames.com/t.jpg","width":1200,"height":1600}]}}}}"#,
    )
    .unwrap();
    let mut cfg = config(&tmp.path().join("cache"));
    cfg.epic = Location::Path(epic);
    let mut game = Game::new("c", "Renamed Locally", Platform::Epic);
    game.store_ids = vec!["CacheApp".into()];

    cfg.online = false;
    let events = go(&cfg, std::slice::from_ref(&game), &Fake::default());
    let details = events.iter().find_map(|e| match e {
        Event::Details { details, .. } => Some(details.clone()),
        _ => None,
    });
    assert_eq!(details.unwrap().developer.as_deref(), Some("Cache Dev"));
    assert!(arts(&events).is_empty());

    cfg.online = true;
    let t = Fake::default()
        .on("https://cdn1.epicgames.com/t.jpg", 200, jpeg(600, 800))
        .on(&format!("{STORE}storesearch/"), 200, r#"{"items":[]}"#);
    let events = go(&cfg, &[game], &t);
    assert_eq!(
        arts(&events),
        vec![(Slot::Cover, Source::EpicLauncherCache, false)]
    );
}

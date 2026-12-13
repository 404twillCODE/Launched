//! Seeds a throwaway library for stress and performance testing.
//! `LAUNCHED_DATA=<dir> cargo run -p launched-core --release --example seed -- 5000`
use launched_core::db::Db;
use launched_core::model::*;
use launched_core::paths::AppPaths;
use std::time::Instant;

const A: [&str; 16] = [
    "Crimson",
    "Silent",
    "Neon",
    "Iron",
    "Hollow",
    "Ancient",
    "Lost",
    "Rogue",
    "Burning",
    "Frozen",
    "Eternal",
    "Shattered",
    "Midnight",
    "Savage",
    "Cosmic",
    "Forgotten",
];
const B: [&str; 16] = [
    "Kingdom",
    "Horizon",
    "Legacy",
    "Frontier",
    "Odyssey",
    "Protocol",
    "Tides",
    "Citadel",
    "Vanguard",
    "Echoes",
    "Dominion",
    "Reckoning",
    "Harbor",
    "Skies",
    "Forge",
    "Requiem",
];

fn main() {
    let n: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1000);
    let paths = AppPaths::resolve();
    paths.ensure().unwrap();
    let mut db = Db::open(&paths.db).unwrap();
    // Keep the benchmark hermetic: no scans, no network, no watcher.
    let mut st = launched_core::config::Settings::load(&db);
    st.first_run_done = true;
    st.auto_scan_on_start = false;
    st.online_metadata = false;
    st.watch_filesystem = false;
    st.auto_backup = false;
    st.save(&db);
    if let Ok(exe) = std::env::var("SEED_MANUAL_EXE") {
        let id = db
            .add_manual_game(
                "Smoke Test Game",
                std::path::Path::new(&exe),
                "-n 12 127.0.0.1",
            )
            .unwrap();
        println!("manual game id {id}");
        return;
    }
    let plats = [
        Platform::Steam,
        Platform::Epic,
        Platform::Gog,
        Platform::Xbox,
        Platform::Ubisoft,
        Platform::Standalone,
        Platform::Itch,
    ];
    let t = Instant::now();
    for i in 0..n {
        let title = format!("{} {} {}", A[i % 16], B[(i / 16) % 16], i / 256 + 1);
        let pl = plats[i % plats.len()];
        let mut d = Discovered::new(
            pl,
            title,
            Launch::Uri(format!("steam://rungameid/{}", 900000 + i)),
            "seed",
        );
        d.external_id = Some(format!("seed-{i}"));
        d.size_bytes = Some(((i as u64 * 7919) % 90 + 1) * 1_000_000_000);
        if i % 3 == 0 {
            d.imported_playtime_secs = Some(((i * 37) % 4000 * 60) as i64);
            d.last_played = Some(now_ts() - ((i * 13) % 200) as i64 * 86400);
        }
        db.upsert_discovered(&d).unwrap();
    }
    println!("seeded {n} games in {:?}", t.elapsed());
    let t = Instant::now();
    let g = db.load_games().unwrap();
    println!("load_games: {} games in {:?}", g.len(), t.elapsed());
}

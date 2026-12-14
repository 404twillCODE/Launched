//! itch.io app: `butler.db` (installed "caves" joined with their games). The verdict JSON of a
//! cave names its folder and the executables butler found there.

use super::Ctx;
use crate::model::{Install, Launch, Platform, SizeSource, Source};
use crate::util;
use std::path::{Path, PathBuf};

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let Some(ad) = &cx.env.app_data else {
        return Vec::new();
    };
    from_db(cx, &ad.join("itch").join("db").join("butler.db"))
}

fn from_db(cx: &Ctx, db: &Path) -> Vec<Install> {
    let Some(conn) = super::amazon::open_foreign_db(db) else {
        return Vec::new();
    };
    let sql = "SELECT c.id, g.title, c.verdict, c.installed_size FROM caves c JOIN games g ON g.id = c.game_id";
    let Ok(mut st) = conn.prepare(sql) else {
        return Vec::new();
    };
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<i64>>(3)?,
        ))
    });
    let Ok(rows) = rows else { return Vec::new() };
    let mut out = Vec::new();
    for (id, title, verdict, size) in rows.flatten() {
        let Some(v) = verdict.and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
        else {
            continue;
        };
        let Some(base) = v["basePath"]
            .as_str()
            .and_then(util::path_from_record)
            .filter(|b| b.is_dir())
        else {
            continue;
        };
        let listed: Option<PathBuf> = v["candidates"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|c| c["path"].as_str())
            .filter(|p| p.to_lowercase().ends_with(".exe"))
            .map(|p| base.join(p.replace('/', "\\")))
            .find(|p| p.is_file());
        let Some(exe) = listed.or_else(|| cx.cache.classify(&base).map(|v| v.exe)) else {
            continue;
        };
        if title.trim().is_empty() {
            continue;
        }
        out.push(
            Install::new(
                Platform::Itch,
                title,
                Launch::exe(&exe, ""),
                Source::ItchDatabase,
            )
            .with_id(&id)
            .with_dir(&base)
            .with_exe(Some(exe))
            .with_size(size.map(|s| s.max(0) as u64), SizeSource::Manifest),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testing;
    use crate::sys::MemRegistry;
    use crate::ScanOptions;
    use rusqlite::Connection;

    #[test]
    fn reads_caves() {
        let t = tempfile::tempdir().unwrap();
        let env = testing::env(t.path(), MemRegistry::new());
        let db = env
            .app_data
            .as_ref()
            .unwrap()
            .join("itch")
            .join("db")
            .join("butler.db");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let game = t.path().join("apps").join("pebble-quest");
        testing::write(&game.join("bin").join("PebbleQuest.exe"), "x");
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch(
                "CREATE TABLE games (id INTEGER, title TEXT);
                 CREATE TABLE caves (id TEXT, game_id INTEGER, verdict TEXT, installed_size INTEGER);
                 INSERT INTO games VALUES (7, 'Pebble Quest');",
            )
            .unwrap();
            let verdict = serde_json::json!({"basePath": game, "candidates": [{"path": "bin/PebbleQuest.exe"}]}).to_string();
            c.execute(
                "INSERT INTO caves VALUES ('cave-1', 7, ?1, 4096)",
                [verdict],
            )
            .unwrap();
        }
        let found = testing::run(&env, &ScanOptions::default(), detect);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Pebble Quest");
        assert_eq!(found[0].size_bytes, Some(4096));
        assert!(found[0].launch.target.ends_with("bin\\PebbleQuest.exe"));
    }
}

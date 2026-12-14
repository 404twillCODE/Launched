//! Amazon Games: the launcher's `GameInstallInfo.sqlite`.

use super::Ctx;
use crate::model::{Install, Launch, Platform, Source};
use crate::util;
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

/// Opens another program's SQLite file strictly read-only: `immutable=1` means SQLite takes no
/// locks and creates no `-wal`/`-shm` files beside it.
pub(crate) fn open_foreign_db(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    let mut p = path.to_string_lossy().replace('\\', "/");
    for (from, to) in [("%", "%25"), ("?", "%3F"), ("#", "%23"), (" ", "%20")] {
        p = p.replace(from, to);
    }
    let uri = format!("file:///{}?mode=ro&immutable=1", p.trim_start_matches('/'));
    Connection::open_with_flags(
        &uri,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_URI
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let Some(la) = &cx.env.local_app_data else {
        return Vec::new();
    };
    from_db(
        &la.join("Amazon Games")
            .join("Data")
            .join("Games")
            .join("Sql")
            .join("GameInstallInfo.sqlite"),
    )
}

pub fn from_db(db: &Path) -> Vec<Install> {
    let Some(conn) = open_foreign_db(db) else {
        return Vec::new();
    };
    let Ok(mut st) =
        conn.prepare("SELECT Id, ProductTitle, InstallDirectory, Installed FROM DbSet")
    else {
        return Vec::new();
    };
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?.unwrap_or_default(),
            r.get::<_, Option<String>>(2)?.unwrap_or_default(),
            r.get::<_, Option<i64>>(3)?.unwrap_or(0),
        ))
    });
    let Ok(rows) = rows else { return Vec::new() };
    let mut out = Vec::new();
    for (id, title, dir, installed) in rows.flatten() {
        let Some(dir) = util::path_from_record(&dir).filter(|d| d.is_dir()) else {
            continue;
        };
        if installed == 0
            || title.trim().is_empty()
            || id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
        {
            continue;
        }
        out.push(
            Install::new(
                Platform::Amazon,
                title,
                Launch::uri(format!("amazon-games://play/{id}")),
                Source::AmazonDatabase,
            )
            .with_id(&id)
            .with_dir(&dir),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_installed_rows_without_touching_the_file() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("My Games #1").join("GameInstallInfo.sqlite");
        std::fs::create_dir_all(db.parent().unwrap()).unwrap();
        let game = t.path().join("Prime Run");
        std::fs::create_dir_all(&game).unwrap();
        {
            let c = Connection::open(&db).unwrap();
            c.execute_batch("CREATE TABLE DbSet (Id TEXT, ProductTitle TEXT, InstallDirectory TEXT, Installed INTEGER);").unwrap();
            c.execute(
                "INSERT INTO DbSet VALUES ('amzn1.adg.product.1', 'Prime Run', ?1, 1)",
                [game.to_string_lossy()],
            )
            .unwrap();
            c.execute(
                "INSERT INTO DbSet VALUES ('amzn1.adg.product.2', 'Not Here', 'Z:\\none', 1)",
                [],
            )
            .unwrap();
            c.execute(
                "INSERT INTO DbSet VALUES ('amzn1.adg.product.3', 'Removed', ?1, 0)",
                [game.to_string_lossy()],
            )
            .unwrap();
        }
        let before: Vec<_> = std::fs::read_dir(db.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        let found = from_db(&db);
        let after: Vec<_> = std::fs::read_dir(db.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(before, after, "no side files may appear");
        assert_eq!(found.len(), 1);
        assert_eq!(
            found[0].launch.target,
            "amazon-games://play/amzn1.adg.product.1"
        );
        assert!(from_db(&t.path().join("missing.sqlite")).is_empty());
    }
}

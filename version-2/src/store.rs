//! The Launched 2 database. It holds an imported copy of the library plus the things
//! Launched 2 owns itself (favourites, last played).

use rusqlite::{params, Connection, OptionalExtension};
use serde::Serialize;
use std::path::{Path, PathBuf};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS games (
    id INTEGER PRIMARY KEY,
    source TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    platform TEXT NOT NULL,
    favorite INTEGER NOT NULL DEFAULT 0,
    playtime_secs INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER,
    added_at INTEGER,
    developer TEXT,
    description TEXT,
    genres TEXT NOT NULL DEFAULT '',
    size_bytes INTEGER,
    install_dir TEXT,
    cover TEXT,
    background TEXT,
    logo TEXT,
    launch_kind TEXT NOT NULL,
    launch_target TEXT NOT NULL,
    launch_args TEXT NOT NULL DEFAULT '',
    working_dir TEXT,
    available INTEGER NOT NULL DEFAULT 1,
    present INTEGER NOT NULL DEFAULT 1
);
CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
";

/// Schema changes after the first version, applied in order. Index + 2 is the version reached.
const MIGRATIONS: &[&str] = &[
    // 2: hiding and removing games, and the ids platforms use for their own uninstall flows
    "ALTER TABLE games ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE games ADD COLUMN removed INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE games ADD COLUMN external_id TEXT;
     ALTER TABLE games ADD COLUMN steam_appid INTEGER;",
    // 3: tags, collections and play sessions carried over from Launched 1
    "ALTER TABLE games ADD COLUMN tags TEXT NOT NULL DEFAULT '';
     ALTER TABLE games ADD COLUMN collections TEXT NOT NULL DEFAULT '';
     CREATE TABLE IF NOT EXISTS sessions (
         game_id INTEGER NOT NULL,
         started_at INTEGER NOT NULL,
         secs INTEGER NOT NULL,
         source TEXT NOT NULL
     );
     CREATE INDEX IF NOT EXISTS sessions_time ON sessions(started_at);
     CREATE INDEX IF NOT EXISTS sessions_game ON sessions(game_id);",
    // 4: every install of a game (found by Launched 1 or by Launched 2's own search),
    // decisions to keep things out, measured sizes, launcher hours kept apart from recorded
    // play, and the per-game "don't record play time" choice
    "CREATE TABLE IF NOT EXISTS installs (
         id INTEGER PRIMARY KEY,
         key TEXT NOT NULL UNIQUE,
         game_id INTEGER NOT NULL,
         platform TEXT NOT NULL,
         title TEXT NOT NULL,
         install_dir TEXT,
         launch_kind TEXT NOT NULL,
         launch_target TEXT NOT NULL,
         launch_args TEXT NOT NULL DEFAULT '',
         working_dir TEXT,
         exe TEXT,
         external_id TEXT,
         steam_appid INTEGER,
         size_bytes INTEGER,
         available INTEGER NOT NULL DEFAULT 1,
         is_default INTEGER NOT NULL DEFAULT 0,
         origin TEXT NOT NULL,
         gone INTEGER NOT NULL DEFAULT 0,
         seen_at INTEGER
     );
     CREATE INDEX IF NOT EXISTS installs_game ON installs(game_id);
     CREATE TABLE IF NOT EXISTS decisions (key TEXT PRIMARY KEY, verdict TEXT NOT NULL);
     CREATE TABLE IF NOT EXISTS sizes (
         path TEXT PRIMARY KEY,
         bytes INTEGER,
         measured_at INTEGER NOT NULL,
         complete INTEGER NOT NULL
     );
     ALTER TABLE games ADD COLUMN imported_secs INTEGER NOT NULL DEFAULT 0;
     ALTER TABLE games ADD COLUMN track INTEGER;",
    // 5: what the user changed in Launched 2 itself (name, artwork, launch options, tags,
    // collections). Kept apart from the imported and found values, which are refreshed
    // from Launched 1 and the launchers; NULL follows those.
    "ALTER TABLE games ADD COLUMN user_title TEXT;
     ALTER TABLE games ADD COLUMN user_cover TEXT;
     ALTER TABLE games ADD COLUMN user_background TEXT;
     ALTER TABLE games ADD COLUMN user_logo TEXT;
     ALTER TABLE games ADD COLUMN user_args TEXT;
     ALTER TABLE games ADD COLUMN user_wd TEXT;
     ALTER TABLE games ADD COLUMN user_tags TEXT;
     ALTER TABLE games ADD COLUMN user_cols TEXT;",
    // 6: when each install was made, as Launched 1 recorded it (for sorting by Installed)
    "ALTER TABLE installs ADD COLUMN installed_at INTEGER;",
    // 7: hours and dates launchers and imported files recorded (see ledger.rs)
    crate::ledger::MIGRATION,
    // 8: Launched 1's id of each imported game, for its desktop shortcuts (`--launch <id>`)
    "ALTER TABLE games ADD COLUMN v1_id INTEGER;",
    // 9: artwork and details Launched 2 found itself (see artwork.rs). The user's own
    // choices come first, then these or Launched 1's.
    "ALTER TABLE games ADD COLUMN art_cover TEXT;
     ALTER TABLE games ADD COLUMN art_background TEXT;
     ALTER TABLE games ADD COLUMN art_logo TEXT;
     ALTER TABLE games ADD COLUMN art_desc TEXT;
     ALTER TABLE games ADD COLUMN art_dev TEXT;
     ALTER TABLE games ADD COLUMN art_genres TEXT;",
    // 10: the background came from the user's own choice in Launched 1, so it beats found art
    "ALTER TABLE games ADD COLUMN v1_user_bg INTEGER NOT NULL DEFAULT 0;",
];

/// The picture each slot shows: the user's own, then (for the backdrop) wide art found by
/// Launched 2, then Launched 1's, then anything else found.
pub const COVER_SQL: &str = "COALESCE(user_cover,cover,art_cover)";
/// A background the user chose in Launched 1 (`v1_user_bg`) also beats found art.
pub const BACKGROUND_SQL: &str = "COALESCE(user_background,CASE WHEN v1_user_bg=1 THEN background END,art_background,background)";
pub const LOGO_SQL: &str = "COALESCE(user_logo,logo,art_logo)";

fn with_art(sql: &str) -> String {
    sql.replace("COVER", COVER_SQL)
        .replace("BACKGROUND", BACKGROUND_SQL)
        .replace("LOGO", LOGO_SQL)
}

/// A game as the interface needs it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GameRow {
    pub id: i64,
    pub title: String,
    pub platform: String,
    pub fav: bool,
    pub secs: i64,
    pub last: Option<i64>,
    pub added: Option<i64>,
    /// When the game was installed, if known (the earliest of its installs).
    pub inst: Option<i64>,
    pub dev: Option<String>,
    pub genres: String,
    pub size: Option<i64>,
    pub dir: Option<String>,
    pub cover: bool,
    pub bg: bool,
    pub logo: bool,
    /// Whether there is a folder to show for it.
    pub folder: bool,
    /// Whether its files were found the last time Launched 1 looked.
    pub avail: bool,
    /// `|`-separated tags and collection names.
    pub tags: String,
    pub cols: String,
    /// Changes whenever the user sets or resets artwork, so the window asks for it again.
    pub av: String,
}

/// The parts of a game only the details page needs, loaded when it opens.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Details {
    pub id: i64,
    pub desc: Option<String>,
    pub kind: String,
    pub target: String,
    pub args: String,
    pub wd: Option<String>,
    /// The user's choice about recording play time: `None` follows the default.
    pub track: Option<bool>,
    /// What recording does for this game when the user has not chosen.
    pub track_default: bool,
    /// Play sessions Launched recorded: how many, how long in total, and the first one.
    pub sessions: i64,
    pub recorded: i64,
    pub first: Option<i64>,
    /// The name Launched 1 or the launcher gave it, before any rename.
    pub source_title: String,
    /// What the user changed here, so each change can be undone.
    pub custom: Custom,
    /// Hours and dates from launchers and imported files, each source apart.
    pub history: Option<history::GameHistory>,
    /// Every copy still installed, when there is more than one (Steam and Epic, say).
    pub copies: Vec<CopyRow>,
}

/// Which of a game's details the user changed in Launched 2.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Custom {
    pub title: bool,
    pub cover: bool,
    pub background: bool,
    pub logo: bool,
    pub launch: bool,
}

/// A recorded play session, carried over from Launched 1.
#[derive(Debug, Clone, PartialEq)]
pub struct Session {
    pub started_at: i64,
    pub secs: i64,
}

/// One installed copy of a game, for the Details page.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CopyRow {
    pub id: i64,
    pub platform: String,
    pub dir: Option<String>,
    pub available: bool,
    /// The copy Play starts.
    pub main: bool,
}

/// What is needed to start a game.
#[derive(Debug, Clone, PartialEq)]
pub struct LaunchRow {
    pub title: String,
    pub kind: String,
    pub target: String,
    pub args: String,
    pub working_dir: Option<String>,
    pub available: bool,
}

/// What is needed to open a game's folder or hand it to its platform's uninstaller.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ManageRow {
    pub title: String,
    pub platform: String,
    pub install_dir: Option<String>,
    pub launch_kind: String,
    pub launch_target: String,
    pub external_id: Option<String>,
    pub steam_appid: Option<i64>,
}

/// Artwork files for one game.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtRow {
    pub id: i64,
    pub cover: Option<PathBuf>,
    pub background: Option<PathBuf>,
    pub logo: Option<PathBuf>,
}

pub struct Store {
    pub(crate) conn: Connection,
}

/// A short stamp of the user's own artwork files (each copy gets a new name).
fn art_version(files: &str) -> String {
    if files == "||" {
        return String::new();
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    files.hash(&mut h);
    format!("{:x}", h.finish() & 0xff_ffff)
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Store> {
        let conn = Connection::open(path)?;
        // wait briefly instead of failing if another connection is writing
        conn.busy_timeout(std::time::Duration::from_secs(3))?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA synchronous = NORMAL;")?;
        Store::init(conn)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> rusqlite::Result<Store> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> rusqlite::Result<Store> {
        Store::migrate(&mut conn)?;
        Ok(Store { conn })
    }

    /// The game Launched 1 knew by this id, if it is still in the library.
    pub fn by_v1_id(&self, v1_id: i64) -> rusqlite::Result<Option<i64>> {
        use rusqlite::OptionalExtension;
        self.conn
            .query_row(
                "SELECT id FROM games WHERE v1_id=?1 AND removed=0 ORDER BY present DESC LIMIT 1",
                [v1_id],
                |r| r.get(0),
            )
            .optional()
    }

    /// Brings the tables up to this version (also after a backup was restored).
    pub fn migrate(conn: &mut Connection) -> rusqlite::Result<()> {
        conn.execute_batch(SCHEMA)?;
        let version: usize = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        for (i, step) in MIGRATIONS
            .iter()
            .enumerate()
            .skip(version.saturating_sub(1))
        {
            let tx = conn.transaction()?;
            tx.execute_batch(step)?;
            tx.execute_batch(&format!("PRAGMA user_version = {}", i + 2))?;
            tx.commit()?;
        }
        Ok(())
    }

    /// The newest schema version this Launched knows.
    pub fn schema_version() -> i64 {
        MIGRATIONS.len() as i64 + 1
    }

    /// Games on show (`hidden` false) or the ones the user hid (`hidden` true).
    pub fn games(&self, hidden: bool) -> rusqlite::Result<Vec<GameRow>> {
        let mut st = self.conn.prepare(
            "SELECT id,COALESCE(user_title,title),platform,favorite,
                    MAX(imported_secs,COALESCE(MAX_SECONDS,0)),
                    NULLIF(MAX(COALESCE(last_played,0),COALESCE(LAST_PLAYED,0)),0),added_at,
                    COALESCE(developer,art_dev),CASE WHEN genres='' THEN COALESCE(art_genres,'') ELSE genres END,
                    size_bytes,install_dir,COVER IS NOT NULL,
                    BACKGROUND IS NOT NULL,LOGO IS NOT NULL,
                    COALESCE(NULLIF(install_dir,''), CASE WHEN launch_kind='exe' THEN launch_target END) IS NOT NULL,
                    available,COALESCE(user_tags,tags),COALESCE(user_cols,collections),
                    COALESCE(COVER,'')||'|'||COALESCE(BACKGROUND,'')||'|'||COALESCE(LOGO,''),
                    (SELECT MIN(i.installed_at) FROM installs i WHERE i.game_id=games.id AND i.gone=0)
             FROM games WHERE present=1 AND removed=0 AND hidden=?1 ORDER BY id"
                .replace("COVER", COVER_SQL)
                .replace("BACKGROUND", BACKGROUND_SQL)
                .replace("LOGO", LOGO_SQL)
                .replace("MAX_SECONDS", crate::ledger::MAX_SECONDS_SQL)
                .replace("LAST_PLAYED", crate::ledger::LAST_PLAYED_SQL)
                .as_str(),
        )?;
        let rows = st.query_map([hidden], |r| {
            Ok(GameRow {
                id: r.get(0)?,
                title: r.get(1)?,
                platform: r.get(2)?,
                fav: r.get(3)?,
                secs: r.get(4)?,
                last: r.get(5)?,
                added: r.get(6)?,
                inst: r.get::<_, Option<i64>>(19)?.filter(|t| *t > 0),
                dev: r.get(7)?,
                genres: r.get(8)?,
                size: r.get(9)?,
                dir: r.get(10)?,
                cover: r.get(11)?,
                bg: r.get(12)?,
                logo: r.get(13)?,
                folder: r.get(14)?,
                avail: r.get(15)?,
                tags: r.get(16)?,
                cols: r.get(17)?,
                av: art_version(&r.get::<_, String>(18)?),
            })
        })?;
        let mut games: Vec<GameRow> = rows.collect::<rusqlite::Result<_>>()?;
        let recorded = self.recorded_totals()?;
        for g in &mut games {
            let mine = recorded.get(&g.id).copied().unwrap_or(0);
            // launcher hours and Launched's own sessions overlap, so the larger one stands
            g.secs = g.secs.max(mine);
        }
        Ok(games)
    }

    /// Every recorded session, with copies of the same play merged (Launched 1 could
    /// record one play more than once).
    pub fn sessions(&self) -> rusqlite::Result<Vec<playtime::Session>> {
        let mut st = self.conn.prepare(
            "SELECT s.game_id,s.started_at,s.secs FROM sessions s JOIN games g ON g.id=s.game_id
             WHERE s.secs>0 AND g.removed=0",
        )?;
        let rows = st.query_map([], |r| {
            Ok(playtime::Session {
                game_id: r.get(0)?,
                started_at: r.get(1)?,
                secs: r.get(2)?,
            })
        })?;
        let raw: Vec<playtime::Session> = rows.collect::<rusqlite::Result<_>>()?;
        Ok(playtime::model::merge_sessions(&raw, 0))
    }

    fn recorded_totals(&self) -> rusqlite::Result<std::collections::HashMap<i64, i64>> {
        let mut out = std::collections::HashMap::new();
        for s in self.sessions()? {
            *out.entry(s.game_id).or_insert(0) += s.secs;
        }
        Ok(out)
    }

    /// Stores a session the tracker saw, and moves "last played" to its end.
    pub fn add_session(&self, s: playtime::Session, source: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO sessions(game_id,started_at,secs,source) VALUES(?1,?2,?3,?4)",
            params![s.game_id, s.started_at, s.secs, source],
        )?;
        self.mark_played(s.game_id, s.ended_at())
    }

    pub fn details(&self, id: i64) -> rusqlite::Result<Option<Details>> {
        self.conn
            .query_row(
                "SELECT id,COALESCE(description,art_desc),launch_kind,launch_target,COALESCE(user_args,launch_args),
                        COALESCE(user_wd,working_dir),track,title,user_title IS NOT NULL,
                        user_cover IS NOT NULL,user_background IS NOT NULL,user_logo IS NOT NULL,
                        user_args IS NOT NULL OR user_wd IS NOT NULL
                 FROM games WHERE id=?1 AND removed=0",
                [id],
                |r| {
                    Ok(Details {
                        id: r.get(0)?,
                        desc: r.get(1)?,
                        kind: r.get(2)?,
                        target: r.get(3)?,
                        args: r.get(4)?,
                        wd: r.get::<_, Option<String>>(5)?.filter(|w| !w.is_empty()),
                        track: r.get(6)?,
                        track_default: true,
                        history: None,
                        copies: Vec::new(),
                        sessions: 0,
                        recorded: 0,
                        first: None,
                        source_title: r.get(7)?,
                        custom: Custom {
                            title: r.get(8)?,
                            cover: r.get(9)?,
                            background: r.get(10)?,
                            logo: r.get(11)?,
                            launch: r.get(12)?,
                        },
                    })
                },
            )
            .optional()
            .and_then(|d| {
                let Some(mut d) = d else { return Ok(None) };
                let mine: Vec<playtime::Session> = self
                    .sessions()?
                    .into_iter()
                    .filter(|s| s.game_id == id)
                    .collect();
                d.sessions = mine.len() as i64;
                d.recorded = mine.iter().map(|s| s.secs).sum();
                d.first = mine.iter().map(|s| s.started_at).min();
                Ok(Some(d))
            })
    }

    /// Recorded play time since `since`, per local day and game: `[day, game, seconds]`,
    /// where `day` counts days since 1970 in the user's time zone (`offset` seconds east of UTC).
    pub fn daily(&self, since: i64, offset: i64) -> rusqlite::Result<Vec<[i64; 3]>> {
        let mut totals: std::collections::BTreeMap<(i64, i64), i64> = Default::default();
        for s in self.sessions()? {
            if s.started_at >= since {
                let day = playtime::model::local_day(s.started_at, offset);
                *totals.entry((day, s.game_id)).or_insert(0) += s.secs;
            }
        }
        Ok(totals.into_iter().map(|((d, g), t)| [d, g, t]).collect())
    }

    pub fn art(&self) -> rusqlite::Result<Vec<ArtRow>> {
        let mut st = self.conn.prepare(&with_art(
            "SELECT id,COVER,BACKGROUND,LOGO FROM games WHERE present=1 AND removed=0",
        ))?;
        let rows = st.query_map([], |r| {
            let p = |s: Option<String>| s.map(PathBuf::from);
            Ok(ArtRow {
                id: r.get(0)?,
                cover: p(r.get(1)?),
                background: p(r.get(2)?),
                logo: p(r.get(3)?),
            })
        })?;
        rows.collect()
    }

    pub fn launch_info(&self, id: i64) -> rusqlite::Result<Option<LaunchRow>> {
        self.conn
            .query_row(
                "SELECT COALESCE(user_title,title),launch_kind,launch_target,
                        COALESCE(user_args,launch_args),COALESCE(user_wd,working_dir),available
                 FROM games WHERE id=?1 AND present=1 AND removed=0",
                [id],
                |r| {
                    Ok(LaunchRow {
                        title: r.get(0)?,
                        kind: r.get(1)?,
                        target: r.get(2)?,
                        args: r.get(3)?,
                        working_dir: r.get::<_, Option<String>>(4)?.filter(|w| !w.is_empty()),
                        available: r.get(5)?,
                    })
                },
            )
            .optional()
    }

    /// Sets the favourite flag and returns the stored value.
    pub fn set_favorite(&self, id: i64, on: bool) -> rusqlite::Result<bool> {
        let n = self
            .conn
            .execute("UPDATE games SET favorite=?2 WHERE id=?1", params![id, on])?;
        if n == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(on)
    }

    pub fn set_hidden(&self, id: i64, on: bool) -> rusqlite::Result<bool> {
        let n = self.conn.execute(
            "UPDATE games SET hidden=?2 WHERE id=?1 AND removed=0",
            params![id, on],
        )?;
        if n == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(on)
    }

    /// Stops listing a game. Only the Launched 2 record changes; no game file is touched,
    /// and re-importing does not bring it back.
    pub fn remove(&self, id: i64) -> rusqlite::Result<()> {
        let n = self
            .conn
            .execute("UPDATE games SET removed=1 WHERE id=?1", [id])?;
        if n == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    pub fn manage_info(&self, id: i64) -> rusqlite::Result<Option<ManageRow>> {
        self.conn
            .query_row(
                "SELECT COALESCE(user_title,title),platform,install_dir,launch_kind,launch_target,
                        external_id,steam_appid
                 FROM games WHERE id=?1 AND present=1 AND removed=0",
                [id],
                |r| {
                    Ok(ManageRow {
                        title: r.get(0)?,
                        platform: r.get(1)?,
                        install_dir: r.get(2)?,
                        launch_kind: r.get(3)?,
                        launch_target: r.get(4)?,
                        external_id: r.get(5)?,
                        steam_appid: r.get(6)?,
                    })
                },
            )
            .optional()
    }

    pub fn set_track(&self, id: i64, on: Option<bool>) -> rusqlite::Result<()> {
        let n = self
            .conn
            .execute("UPDATE games SET track=?2 WHERE id=?1", params![id, on])?;
        if n == 0 {
            return Err(rusqlite::Error::QueryReturnedNoRows);
        }
        Ok(())
    }

    pub fn mark_played(&self, id: i64, at: i64) -> rusqlite::Result<()> {
        self.conn.execute(
            "UPDATE games SET last_played=MAX(COALESCE(last_played,0),?2) WHERE id=?1",
            params![id, at],
        )?;
        Ok(())
    }

    pub fn meta(&self, key: &str) -> rusqlite::Result<Option<String>> {
        self.conn
            .query_row("SELECT value FROM meta WHERE key=?1", [key], |r| r.get(0))
            .optional()
    }

    pub fn set_meta(&self, key: &str, value: &str) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT INTO meta(key,value) VALUES(?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn insert(store: &Store, source: &str, title: &str) -> i64 {
        store
            .conn
            .execute(
                "INSERT INTO games(source,title,platform,launch_kind,launch_target) VALUES(?1,?2,'steam','uri','steam://rungameid/1')",
                params![source, title],
            )
            .unwrap();
        store.conn.last_insert_rowid()
    }

    #[test]
    fn favourite_and_last_played_round_trip() {
        let store = Store::open_in_memory().unwrap();
        let id = insert(&store, "v1:a", "Alpha");
        assert!(store.set_favorite(id, true).unwrap());
        store.mark_played(id, 500).unwrap();
        store.mark_played(id, 100).unwrap();
        let g = &store.games(false).unwrap()[0];
        assert!(g.fav);
        assert_eq!(g.last, Some(500));
        assert!(store.set_favorite(999, true).is_err());
    }

    #[test]
    fn hidden_games_are_listed_apart_and_removed_ones_not_at_all() {
        let store = Store::open_in_memory().unwrap();
        let a = insert(&store, "v1:a", "Alpha");
        let b = insert(&store, "v1:b", "Beta");
        insert(&store, "v1:c", "Gamma");
        store.set_hidden(a, true).unwrap();
        store.remove(b).unwrap();
        let shown: Vec<_> = store
            .games(false)
            .unwrap()
            .into_iter()
            .map(|g| g.title)
            .collect();
        let hidden: Vec<_> = store
            .games(true)
            .unwrap()
            .into_iter()
            .map(|g| g.title)
            .collect();
        assert_eq!(shown, ["Gamma"]);
        assert_eq!(hidden, ["Alpha"]);
        assert!(store.launch_info(b).unwrap().is_none());
        assert!(store.manage_info(b).unwrap().is_none());
        assert!(store.set_hidden(b, false).is_err());
        store.set_hidden(a, false).unwrap();
        assert_eq!(store.games(false).unwrap().len(), 2);
    }

    #[test]
    fn first_version_databases_are_migrated() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("old.db");
        {
            let c = Connection::open(&path).unwrap();
            c.execute_batch(SCHEMA).unwrap();
            c.execute_batch("PRAGMA user_version = 1").unwrap();
            c.execute("INSERT INTO games(source,title,platform,launch_kind,launch_target) VALUES('v1:a','Alpha','steam','uri','steam://rungameid/1')", []).unwrap();
        }
        let store = Store::open(&path).unwrap();
        let v: i64 = store
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, MIGRATIONS.len() as i64 + 1);
        assert_eq!(store.games(false).unwrap().len(), 1);
        drop(store);
        // opening again is a no-op
        assert_eq!(Store::open(&path).unwrap().games(false).unwrap().len(), 1);
    }

    #[test]
    fn details_and_daily_totals_come_from_sessions() {
        let store = Store::open_in_memory().unwrap();
        let a = insert(&store, "v1:a", "Alpha");
        let b = insert(&store, "v1:b", "Beta");
        for (g, at, secs) in [
            (a, 86_400 * 10 + 100, 600),
            (a, 86_400 * 10 + 5000, 300),
            // the same play recorded twice by Launched 1
            (a, 86_400 * 10 + 5000, 300),
            (b, 86_400 * 11, 60),
            (a, 5, 99),
        ] {
            store
                .conn
                .execute(
                    "INSERT INTO sessions(game_id,started_at,secs,source) VALUES(?1,?2,?3,'v1')",
                    params![g, at, secs],
                )
                .unwrap();
        }
        let d = store.details(a).unwrap().unwrap();
        assert_eq!((d.sessions, d.recorded, d.first), (3, 999, Some(5)));
        assert_eq!(store.details(b).unwrap().unwrap().sessions, 1);
        assert!(store.details(999).unwrap().is_none());
        assert_eq!(
            store.daily(86_400, 0).unwrap(),
            vec![[10, a, 900], [11, b, 60]]
        );
        // an hour east of UTC moves the last session into the next day
        assert_eq!(store.daily(86_400, 3600).unwrap()[1], [11, b, 60]);
    }

    #[test]
    fn meta_overwrites() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(store.meta("k").unwrap(), None);
        store.set_meta("k", "1").unwrap();
        store.set_meta("k", "2").unwrap();
        assert_eq!(store.meta("k").unwrap().as_deref(), Some("2"));
    }
}

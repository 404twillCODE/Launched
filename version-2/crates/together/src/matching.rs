//! Which games every player ticked: the same game by store id, else by normalised title.

use std::collections::BTreeMap;

use crate::protocol::{WireGame, MAX_KEY, MAX_KEYS, MAX_TITLE};

/// Stores whose ids mean the same on every PC. Other ids (a file added by hand, a ROM) can
/// be local paths, and are never sent.
const STORES: [&str; 12] = [
    "steam",
    "epic",
    "gog",
    "ubisoft",
    "ea",
    "xbox",
    "msstore",
    "battlenet",
    "rockstar",
    "amazon",
    "riot",
    "itch",
];

/// A game in this player's library. `id` is the library's own number and stays here.
#[derive(Debug, Clone, Default)]
pub struct LocalGame {
    pub id: i64,
    pub title: String,
    pub secs: u64,
    pub platform: String,
    pub steam_appid: Option<i64>,
    pub ids: Vec<String>,
}

impl LocalGame {
    pub fn wire(&self) -> WireGame {
        let mut keys = Vec::new();
        if let Some(appid) = self.steam_appid.filter(|a| *a > 0) {
            keys.push(format!("steam:{appid}"));
        }
        if STORES.contains(&self.platform.as_str()) {
            for id in &self.ids {
                let id = id.trim();
                let key = format!("{}:{}", self.platform, id.to_lowercase());
                let safe = !id.is_empty() && !id.contains(['\\', '/']);
                if safe && key.len() <= MAX_KEY && !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        keys.truncate(MAX_KEYS);
        WireGame {
            keys,
            title: self.title.trim().chars().take(MAX_TITLE).collect(),
            secs: self.secs.min(1_000_000_000),
        }
    }
}

/// Lower case, letters and numbers only: "Baldur's Gate(TM) 3" and "Baldurs Gate 3" agree.
pub fn norm_title(title: &str) -> String {
    title
        .replace('&', "and")
        .replace("(TM)", "")
        .replace("(R)", "")
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn same_id(a: &WireGame, b: &WireGame) -> bool {
    a.keys.iter().any(|k| b.keys.contains(k))
}

/// Same title, and no store that gives the two different ids.
fn same_title(a: &WireGame, b: &WireGame) -> bool {
    fn store(key: &str) -> &str {
        key.split(':').next().unwrap_or_default()
    }
    let title = norm_title(&a.title);
    !title.is_empty()
        && title == norm_title(&b.title)
        && !a
            .keys
            .iter()
            .any(|k| b.keys.iter().any(|j| store(k) == store(j)))
}

/// A game everyone ticked.
#[derive(Debug, Clone, PartialEq)]
pub struct Shared {
    pub key: String,
    pub title: String,
    /// Each player's copy, by player id.
    pub copies: BTreeMap<u32, WireGame>,
}

/// The games in every list, sorted by key. `lists` must be in the same order for everyone.
pub fn shared(lists: &[(u32, &[WireGame])]) -> Vec<Shared> {
    let Some(((first, anchor), rest)) = lists.split_first() else {
        return Vec::new();
    };
    let mut used: Vec<Vec<bool>> = rest.iter().map(|(_, l)| vec![false; l.len()]).collect();
    let mut out: Vec<Shared> = Vec::new();
    'games: for game in anchor.iter() {
        let mut found = Vec::with_capacity(rest.len());
        for ((_, list), used) in rest.iter().zip(&used) {
            let free = |same: fn(&WireGame, &WireGame) -> bool| {
                (0..list.len()).find(|&i| !used[i] && same(game, &list[i]))
            };
            match free(same_id).or_else(|| free(same_title)) {
                Some(i) => found.push(i),
                None => continue 'games,
            }
        }
        let mut copies = BTreeMap::from([(*first, game.clone())]);
        for (((id, list), used), i) in rest.iter().zip(&mut used).zip(found) {
            used[i] = true;
            copies.insert(*id, list[i].clone());
        }
        let key = copies
            .values()
            .flat_map(|g| &g.keys)
            .min()
            .cloned()
            .unwrap_or_else(|| format!("title:{}", norm_title(&game.title)));
        if out.iter().all(|s| s.key != key) {
            out.push(Shared {
                key,
                title: game.title.clone(),
                copies,
            });
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// A library game's store ids.
#[cfg(feature = "tauri")]
#[derive(Debug, Clone, Default)]
pub struct StoreIds {
    pub id: i64,
    pub platform: String,
    pub steam_appid: Option<i64>,
    pub ids: Vec<String>,
}

/// Reads every game's store ids from the launcher's library database.
#[cfg(feature = "tauri")]
pub fn store_ids(conn: &rusqlite::Connection) -> rusqlite::Result<Vec<StoreIds>> {
    let mut st = conn.prepare(
        "SELECT g.id,g.platform,g.steam_appid,g.external_id,
                (SELECT group_concat(DISTINCT i.external_id) FROM installs i
                   WHERE i.game_id=g.id AND i.gone=0 AND i.external_id IS NOT NULL)
         FROM games g WHERE g.present=1 AND g.removed=0",
    )?;
    let rows = st.query_map([], |r| {
        let mut ids: Vec<String> = r.get::<_, Option<String>>(3)?.into_iter().collect();
        if let Some(more) = r.get::<_, Option<String>>(4)? {
            ids.extend(more.split(',').map(str::to_string));
        }
        ids.dedup();
        Ok(StoreIds {
            id: r.get(0)?,
            platform: r.get(1)?,
            steam_appid: r.get(2)?,
            ids,
        })
    })?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(title: &str, keys: &[&str]) -> WireGame {
        WireGame {
            keys: keys.iter().map(|k| k.to_string()).collect(),
            title: title.into(),
            secs: 0,
        }
    }

    #[test]
    fn matches_by_id_then_title_and_keeps_only_what_all_ticked() {
        let a = [
            g("Portal 2", &["steam:620"]),
            g("Baldur's Gate 3", &["steam:1"]),
            g("Only Mine", &[]),
            g("Modern Warfare", &["steam:7"]),
        ];
        let b = [
            g("Portal Two (renamed)", &["steam:620"]),
            g("Baldurs Gate\u{2122} 3", &["gog:9"]),
            // same name, same store, another id: a different game
            g("Modern Warfare", &["steam:8"]),
        ];
        let c = [g("PORTAL 2", &[]), g("baldurs gate 3", &[])];
        let got = shared(&[(1, &a), (2, &b), (3, &c)]);
        let keys: Vec<&str> = got.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["gog:9", "steam:620"]);
        assert_eq!(got[1].copies.len(), 3);
        assert_eq!(shared(&[(1, &a), (2, &b)]).len(), 2);
        assert!(shared(&[(1, &a), (2, &[])]).is_empty());
        assert!(shared(&[]).is_empty());
    }

    #[test]
    fn nothing_local_goes_on_the_wire() {
        let mut game = LocalGame {
            id: 987654,
            title: "Home Brew".into(),
            secs: 60,
            platform: "manual".into(),
            steam_appid: None,
            ids: vec![r"C:\Users\someone\game.exe".into()],
        };
        let json = serde_json::to_string(&game.wire()).unwrap();
        assert!(!json.contains("someone") && !json.contains("987654"));
        game.platform = "epic".into();
        assert!(game.wire().keys.is_empty());
        game.ids = vec!["AbC".into()];
        assert_eq!(game.wire().keys, ["epic:abc"]);
    }

    #[cfg(feature = "tauri")]
    #[test]
    fn reads_store_ids() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE games(id INTEGER PRIMARY KEY,platform TEXT,steam_appid INTEGER,external_id TEXT,
                present INTEGER,removed INTEGER);
             CREATE TABLE installs(game_id INTEGER,external_id TEXT,gone INTEGER);
             INSERT INTO games VALUES(1,'steam',620,'620',1,0),(2,'epic',NULL,NULL,1,1);
             INSERT INTO installs VALUES(1,'620',0),(1,'999',1);",
        )
        .unwrap();
        let got = store_ids(&c).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].steam_appid, got[0].ids.len()), (Some(620), 1));
    }
}

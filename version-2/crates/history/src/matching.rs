//! Matching launcher and file records to games already in the library.
//!
//! A provider id match wins. Otherwise the normalized title must match exactly one game.
//! Records that match nothing are reported back and never add games to the library.

use crate::model::Observation;
use crate::platform::Platform;
use crate::title;
use std::collections::HashMap;

/// What the host knows about one library game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryGame {
    pub id: i64,
    /// Store title first, then any user-chosen title.
    pub titles: Vec<String>,
    /// Provider ids from the game's installs: `(platform, external_id)`.
    pub ids: Vec<(Platform, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatchedBy {
    Id,
    Title,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    pub game_id: i64,
    pub by: MatchedBy,
    pub observation: Observation,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MatchReport {
    pub matched: Vec<Matched>,
    /// No id match and no single title match.
    pub unmatched: Vec<Observation>,
    /// The title fits more than one library game, so it was not guessed.
    pub ambiguous: Vec<Observation>,
}

/// Xbox and Microsoft Store installs share package ids.
fn same_store(a: Platform, b: Platform) -> bool {
    a == b
        || matches!(
            (a, b),
            (Platform::Xbox, Platform::MsStore) | (Platform::MsStore, Platform::Xbox)
        )
}

pub fn match_library(games: &[LibraryGame], observations: Vec<Observation>) -> MatchReport {
    // provider id (lowercased) -> game ids, per platform
    let mut by_id: HashMap<(Platform, String), Vec<i64>> = HashMap::new();
    for g in games {
        for (p, id) in &g.ids {
            let key = (*p, id.trim().to_ascii_lowercase());
            let list = by_id.entry(key).or_default();
            if !list.contains(&g.id) {
                list.push(g.id);
            }
        }
    }
    let mut by_title: HashMap<String, Vec<i64>> = HashMap::new();
    for g in games {
        for t in &g.titles {
            let k = title::key(t);
            if k.is_empty() {
                continue;
            }
            let list = by_title.entry(k).or_default();
            if !list.contains(&g.id) {
                list.push(g.id);
            }
        }
    }
    let platforms_for = |p: Platform| -> Vec<Platform> {
        Platform::ALL
            .into_iter()
            .filter(|q| same_store(p, *q))
            .collect()
    };

    let mut report = MatchReport::default();
    for o in observations {
        let mut hits: Vec<i64> = Vec::new();
        for p in platforms_for(o.platform) {
            for id in o.external_id.iter().chain(o.aliases.iter()) {
                if let Some(list) = by_id.get(&(p, id.trim().to_ascii_lowercase())) {
                    for g in list {
                        if !hits.contains(g) {
                            hits.push(*g);
                        }
                    }
                }
            }
        }
        if hits.len() == 1 {
            report.matched.push(Matched {
                game_id: hits[0],
                by: MatchedBy::Id,
                observation: o,
            });
            continue;
        }
        let candidates = by_title
            .get(&title::key(&o.title))
            .map(Vec::as_slice)
            .unwrap_or_default();
        // With several id hits, a title can still settle which one it is.
        let candidates: Vec<i64> = if hits.len() > 1 {
            candidates
                .iter()
                .copied()
                .filter(|g| hits.contains(g))
                .collect()
        } else {
            candidates.to_vec()
        };
        match candidates.len() {
            1 => report.matched.push(Matched {
                game_id: candidates[0],
                by: if hits.is_empty() {
                    MatchedBy::Title
                } else {
                    MatchedBy::Id
                },
                observation: o,
            }),
            0 if hits.is_empty() => report.unmatched.push(o),
            _ => report.ambiguous.push(o),
        }
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Origin;

    fn game(id: i64, title: &str, ids: &[(Platform, &str)]) -> LibraryGame {
        LibraryGame {
            id,
            titles: vec![title.into()],
            ids: ids.iter().map(|(p, s)| (*p, s.to_string())).collect(),
        }
    }

    fn obs(p: Platform, id: Option<&str>, title: &str) -> Observation {
        let mut o = Observation::new(p, Origin::Launcher);
        o.external_id = id.map(str::to_string);
        o.title = title.into();
        o.seconds = Some(60);
        o
    }

    #[test]
    fn ids_first_then_unique_titles() {
        let games = vec![
            game(1, "Alpha", &[(Platform::Steam, "10")]),
            game(2, "Beta™", &[(Platform::Xbox, "Pkg.Beta_abc")]),
            game(3, "Twin", &[]),
            game(4, "Twin", &[]),
        ];
        let mut xbox = obs(Platform::Xbox, Some("12345"), "");
        xbox.aliases = vec!["pkg.beta_ABC".into()];
        let r = match_library(
            &games,
            vec![
                obs(Platform::Steam, Some("10"), "Renamed"),
                xbox,
                obs(Platform::Epic, Some("nope"), "BETA"),
                obs(Platform::Gog, None, "Twin"),
                obs(Platform::Gog, None, "Gamma"),
                // a Steam id on the wrong platform does not match by id
                obs(Platform::Epic, Some("10"), ""),
            ],
        );
        let ids: Vec<_> = r.matched.iter().map(|m| (m.game_id, m.by)).collect();
        assert_eq!(
            ids,
            vec![
                (1, MatchedBy::Id),
                (2, MatchedBy::Id),
                (2, MatchedBy::Title)
            ]
        );
        assert_eq!(r.ambiguous.len(), 1);
        assert_eq!(r.unmatched.len(), 2);
    }

    #[test]
    fn microsoft_store_installs_match_xbox_records() {
        let games = vec![game(9, "Store game", &[(Platform::MsStore, "Pkg.X_1")])];
        let mut o = obs(Platform::Xbox, Some("777"), "");
        o.aliases = vec!["Pkg.X_1".into()];
        assert_eq!(match_library(&games, vec![o]).matched[0].game_id, 9);
    }
}

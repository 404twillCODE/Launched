//! The made-up player used by the live example and the offline tests:
//! well-known public games and their public Steam tags. Not anyone's real
//! library.

#![allow(dead_code)]

use discover::{Exclusions, PlayedGame, TasteProfile};

fn game(title: &str, appid: u32, hours: f32, favourite: bool, tags: &[&str]) -> PlayedGame {
    PlayedGame {
        title: title.into(),
        steam_appid: Some(appid),
        hours,
        favourite,
        tags: tags.iter().map(|t| t.to_string()).collect(),
    }
}

pub fn sample_profile() -> TasteProfile {
    TasteProfile {
        games: vec![
            game(
                "Hades",
                1145360,
                120.0,
                true,
                &[
                    "Action Roguelike",
                    "Hack and Slash",
                    "Roguelike",
                    "Mythology",
                    "Isometric",
                    "Indie",
                ],
            ),
            game(
                "Slay the Spire",
                646570,
                80.0,
                false,
                &[
                    "Roguelike Deckbuilder",
                    "Deckbuilding",
                    "Card Game",
                    "Strategy",
                    "Roguelike",
                    "Turn-Based",
                ],
            ),
            game(
                "Hollow Knight",
                367520,
                35.0,
                true,
                &[
                    "Metroidvania",
                    "Souls-like",
                    "Platformer",
                    "Difficult",
                    "2D",
                    "Exploration",
                ],
            ),
            game(
                "Stardew Valley",
                413150,
                40.0,
                false,
                &[
                    "Farming Sim",
                    "Life Sim",
                    "Pixel Graphics",
                    "Relaxing",
                    "Cozy",
                    "RPG",
                ],
            ),
            game(
                "Portal 2",
                620,
                12.0,
                false,
                &["Puzzle", "First-Person", "Co-op", "Sci-fi", "Comedy"],
            ),
        ],
    }
}

/// Pretend Celeste is installed but never played.
pub fn sample_exclusions() -> Exclusions {
    Exclusions {
        steam_appids: vec![504230],
        titles: vec!["Celeste".into()],
    }
}

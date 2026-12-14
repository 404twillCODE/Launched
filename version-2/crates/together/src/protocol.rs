//! What travels between a player's app and the group's server.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const VERSION: u32 = 1;
pub const MAX_GAMES: usize = 300;
pub const MAX_TITLE: usize = 100;
pub const MAX_KEYS: usize = 3;
pub const MAX_KEY: usize = 64;

/// A ticked game as others see it: a title, store ids and time played. Nothing else.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WireGame {
    pub keys: Vec<String>,
    pub title: String,
    pub secs: u64,
}

#[derive(Debug, Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ClientMsg {
    Hello { v: u32, name: String, look: Value },
    Games { games: Vec<WireGame>, ready: bool },
    Look { look: Value },
    Start,
    Reroll,
    Lock,
    Back,
    Close,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum ServerMsg {
    Welcome { you: u32, code: String },
    Room { room: Room },
    Closed { why: String },
    Error { msg: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// Ticking games.
    #[default]
    Lobby,
    /// A game is picked; the host may reroll.
    Picked,
    /// The host settled on it: time to play.
    Locked,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Room {
    pub code: String,
    pub phase: Phase,
    pub host: u32,
    pub round: u32,
    pub seed: u32,
    pub n: u32,
    /// Whose lists the current pick is made from.
    #[serde(rename = "in")]
    pub taking_part: Vec<u32>,
    pub players: Vec<Player>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Player {
    pub id: u32,
    pub name: String,
    #[serde(default)]
    pub look: Value,
    pub ready: bool,
    pub here: bool,
    pub games: Vec<WireGame>,
}

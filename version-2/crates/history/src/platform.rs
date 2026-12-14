//! Platform identifiers, using the same lowercase ids the app stores in `installs.platform`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Steam,
    Epic,
    Xbox,
    MsStore,
    BattleNet,
    Ubisoft,
    Ea,
    Rockstar,
    Gog,
    Amazon,
    Riot,
    Itch,
    Emulator,
    Standalone,
    Manual,
}

impl Platform {
    pub const ALL: [Platform; 15] = [
        Platform::Steam,
        Platform::Epic,
        Platform::Xbox,
        Platform::MsStore,
        Platform::BattleNet,
        Platform::Ubisoft,
        Platform::Ea,
        Platform::Rockstar,
        Platform::Gog,
        Platform::Amazon,
        Platform::Riot,
        Platform::Itch,
        Platform::Emulator,
        Platform::Standalone,
        Platform::Manual,
    ];

    /// Launchers whose local caches this crate reads during a sync.
    pub const SYNCED: [Platform; 4] = [
        Platform::Steam,
        Platform::Epic,
        Platform::Xbox,
        Platform::Gog,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Steam => "steam",
            Platform::Epic => "epic",
            Platform::Xbox => "xbox",
            Platform::MsStore => "msstore",
            Platform::BattleNet => "battlenet",
            Platform::Ubisoft => "ubisoft",
            Platform::Ea => "ea",
            Platform::Rockstar => "rockstar",
            Platform::Gog => "gog",
            Platform::Amazon => "amazon",
            Platform::Riot => "riot",
            Platform::Itch => "itch",
            Platform::Emulator => "emulator",
            Platform::Standalone => "standalone",
            Platform::Manual => "manual",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Platform::Steam => "Steam",
            Platform::Epic => "Epic Games",
            Platform::Xbox => "Xbox",
            Platform::MsStore => "Microsoft Store",
            Platform::BattleNet => "Battle.net",
            Platform::Ubisoft => "Ubisoft Connect",
            Platform::Ea => "EA app",
            Platform::Rockstar => "Rockstar",
            Platform::Gog => "GOG Galaxy",
            Platform::Amazon => "Amazon Games",
            Platform::Riot => "Riot Games",
            Platform::Itch => "itch.io",
            Platform::Emulator => "Emulation",
            Platform::Standalone => "Standalone",
            Platform::Manual => "Added manually",
        }
    }

    /// Exact stored id (`"steam"`, `"msstore"`, ...).
    pub fn from_id(id: &str) -> Option<Platform> {
        Platform::ALL.into_iter().find(|p| p.as_str() == id)
    }

    /// Lenient name from an import file or a GOG release key prefix:
    /// `"Epic Games Store"`, `"Game Pass"`, `"uplay"`, `"Battle.net"`, ...
    pub fn parse(name: &str) -> Option<Platform> {
        let key: String = name
            .chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
        Some(match key.as_str() {
            "epicgames" | "epicgamesstore" | "egs" | "epiclauncher" => Platform::Epic,
            "xboxgamepass" | "gamepass" | "xboxlive" | "xboxpc" | "xboxapp" => Platform::Xbox,
            "microsoftstore" | "microsoft" => Platform::MsStore,
            "goggalaxy" | "gogcom" => Platform::Gog,
            "eaapp" | "origin" | "eadesktop" => Platform::Ea,
            "ubisoftconnect" | "uplay" | "ubi" => Platform::Ubisoft,
            "battlenet" | "blizzard" => Platform::BattleNet,
            "rockstargames" | "rockstargameslauncher" => Platform::Rockstar,
            "amazongames" | "primegaming" => Platform::Amazon,
            "riotgames" => Platform::Riot,
            "itchio" => Platform::Itch,
            other => return Platform::from_id(other),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ids_and_common_names() {
        assert_eq!(Platform::parse("steam"), Some(Platform::Steam));
        assert_eq!(Platform::parse("Epic Games Store"), Some(Platform::Epic));
        assert_eq!(Platform::parse("Game Pass"), Some(Platform::Xbox));
        assert_eq!(Platform::parse("Battle.net"), Some(Platform::BattleNet));
        assert_eq!(Platform::parse("itch.io"), Some(Platform::Itch));
        assert_eq!(Platform::parse("nowhere"), None);
        for p in Platform::ALL {
            assert_eq!(Platform::from_id(p.as_str()), Some(p));
            assert_eq!(Platform::parse(p.as_str()), Some(p));
        }
    }
}

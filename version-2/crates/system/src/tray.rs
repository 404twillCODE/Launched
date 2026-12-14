//! The tray icon's menu and what the close button does.
//!
//! The menu matches Launched 1: "Open Launched", a "Play" submenu with recently played games,
//! a separator and "Quit". (Launched 2 finds games by itself, so there is no scan item.) Each item has a text id ([`TrayCommand::id`]) that
//! comes back from the menu event and is read with [`TrayCommand::parse`]. A left click on the
//! icon opens the window. The Tauri side lives in `tauri_glue` (feature `tauri`).

/// Recent games offered under "Play".
pub const MAX_RECENT: usize = 8;
/// Longer titles are shortened in the menu.
const MAX_LABEL: usize = 48;

pub const TOOLTIP: &str = "Launched";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    /// Show and focus the window.
    Open,
    /// Start this game (no need to show the window).
    Play(i64),
    /// Leave Launched, even when the close button hides to the tray.
    Quit,
}

impl TrayCommand {
    pub fn id(&self) -> String {
        match self {
            TrayCommand::Open => "tray:open".into(),
            TrayCommand::Play(id) => format!("tray:play:{id}"),
            TrayCommand::Quit => "tray:quit".into(),
        }
    }

    pub fn parse(id: &str) -> Option<TrayCommand> {
        match id {
            "tray:open" => Some(TrayCommand::Open),
            "tray:quit" => Some(TrayCommand::Quit),
            _ => id
                .strip_prefix("tray:play:")?
                .parse::<i64>()
                .ok()
                .filter(|n| *n > 0)
                .map(TrayCommand::Play),
        }
    }
}

/// A game that can be started from the tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecentGame {
    pub id: i64,
    pub title: String,
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Item { id: String, label: String },
    Submenu { label: String, items: Vec<Entry> },
    Separator,
}

/// A title as a menu label: one line, shortened, and with `&` doubled so Windows does not
/// read it as a keyboard mnemonic.
pub fn label(title: &str) -> String {
    let one_line: String = title
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let t = one_line.trim();
    let short: String = if t.chars().count() > MAX_LABEL {
        let mut s: String = t.chars().take(MAX_LABEL - 1).collect();
        s = s.trim_end().to_string();
        s.push('…');
        s
    } else {
        t.to_string()
    };
    short.replace('&', "&&")
}

/// The most recently played games that can be started: newest first, at most
/// [`MAX_RECENT`]. Give it `(id, title, last_played, can_start)` for every game on show.
pub fn recent<'a, I>(games: I) -> Vec<RecentGame>
where
    I: IntoIterator<Item = (i64, &'a str, Option<i64>, bool)>,
{
    let mut played: Vec<(i64, i64, &str)> = games
        .into_iter()
        .filter(|(_, title, last, ok)| *ok && last.is_some() && !title.trim().is_empty())
        .map(|(id, title, last, _)| (last.unwrap_or(0), id, title))
        .collect();
    played.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    played
        .into_iter()
        .take(MAX_RECENT)
        .map(|(_, id, title)| RecentGame {
            id,
            title: title.to_string(),
        })
        .collect()
}

/// The whole menu for these recent games.
pub fn menu(recent: &[RecentGame]) -> Vec<Entry> {
    let mut out = vec![Entry::Item {
        id: TrayCommand::Open.id(),
        label: "Open Launched".into(),
    }];
    if !recent.is_empty() {
        out.push(Entry::Submenu {
            label: "Play".into(),
            items: recent
                .iter()
                .take(MAX_RECENT)
                .map(|g| Entry::Item {
                    id: TrayCommand::Play(g.id).id(),
                    label: label(&g.title),
                })
                .collect(),
        });
    }
    out.push(Entry::Separator);
    out.push(Entry::Item {
        id: TrayCommand::Quit.id(),
        label: "Quit".into(),
    });
    out
}

/// What to do when the window is asked to close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// Keep running: hide the window; the tray icon brings it back.
    HideToTray,
    /// Close the window and leave.
    Exit,
}

/// Hide only when "Close button hides to tray" is on, there is a tray icon to come back
/// from, and the user did not choose Quit.
pub fn on_close(close_to_tray: bool, tray_present: bool, quitting: bool) -> CloseAction {
    if close_to_tray && tray_present && !quitting {
        CloseAction::HideToTray
    } else {
        CloseAction::Exit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for c in [TrayCommand::Open, TrayCommand::Play(12), TrayCommand::Quit] {
            assert_eq!(TrayCommand::parse(&c.id()), Some(c));
        }
        for bad in [
            "",
            "open",
            "tray:play:",
            "tray:play:x",
            "tray:play:-1",
            "tray:other",
            "tray:scan",
        ] {
            assert_eq!(TrayCommand::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn menu_without_recent_games_has_no_play_submenu() {
        let m = menu(&[]);
        assert_eq!(m.len(), 3);
        assert!(!m.iter().any(|e| matches!(e, Entry::Submenu { .. })));
        assert_eq!(
            m[2],
            Entry::Item {
                id: "tray:quit".into(),
                label: "Quit".into()
            }
        );
    }

    #[test]
    fn menu_lists_recent_games_under_play() {
        let r = vec![
            RecentGame {
                id: 3,
                title: "Ori & the Will of the Wisps".into(),
            },
            RecentGame {
                id: 9,
                title: "Hades".into(),
            },
        ];
        let m = menu(&r);
        let Entry::Submenu { label, items } = &m[1] else {
            panic!("no Play submenu: {m:?}");
        };
        assert_eq!(label, "Play");
        assert_eq!(
            items[0],
            Entry::Item {
                id: "tray:play:3".into(),
                label: "Ori && the Will of the Wisps".into()
            }
        );
        assert_eq!(items.len(), 2);
    }

    #[test]
    fn labels_are_one_short_line() {
        assert_eq!(label("  A\nB\t"), "A B");
        let long = "x".repeat(100);
        let l = label(&long);
        assert_eq!(l.chars().count(), MAX_LABEL);
        assert!(l.ends_with('…'));
    }

    #[test]
    fn recent_takes_the_newest_startable_games() {
        let mut games: Vec<(i64, String, Option<i64>, bool)> = (1..=12)
            .map(|i| (i, format!("Game {i}"), Some(1000 + i), true))
            .collect();
        games.push((50, "Never played".into(), None, true));
        games.push((51, "Gone".into(), Some(9999), false));
        games.push((52, "   ".into(), Some(9998), true));
        let r = recent(games.iter().map(|(i, t, l, ok)| (*i, t.as_str(), *l, *ok)));
        let ids: Vec<i64> = r.iter().map(|g| g.id).collect();
        assert_eq!(ids, [12, 11, 10, 9, 8, 7, 6, 5]);
    }

    #[test]
    fn close_decision() {
        assert_eq!(on_close(true, true, false), CloseAction::HideToTray);
        assert_eq!(on_close(true, false, false), CloseAction::Exit);
        assert_eq!(on_close(false, true, false), CloseAction::Exit);
        assert_eq!(on_close(true, true, true), CloseAction::Exit);
    }
}

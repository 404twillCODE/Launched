//! What the window may ask for. Views arrive as `together` events.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use serde::Deserialize;
use serde_json::Value;
use tauri::{AppHandle, Emitter};

use crate::{Action, Client, LocalGame, Mode, StoreIds, View, SERVER};

type Ids = Box<dyn Fn() -> Vec<StoreIds> + Send + Sync>;

/// The group this window is in, if any. `manage` one of these.
pub struct Together {
    ids: Ids,
    client: Mutex<Option<Client>>,
    last: Arc<Mutex<Option<View>>>,
}

impl Together {
    /// `ids` reads the library's store ids (see [`crate::store_ids`]).
    pub fn new(ids: impl Fn() -> Vec<StoreIds> + Send + Sync + 'static) -> Self {
        Self {
            ids: Box::new(ids),
            client: Mutex::default(),
            last: Arc::default(),
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Whether a server is set; without one the window shows nothing of the feature.
#[tauri::command]
pub fn together_enabled() -> bool {
    !SERVER.is_empty()
}

/// Creates a group (no `code`) or joins one. Leaves any group already joined.
#[tauri::command(async)]
pub fn together_open(
    app: AppHandle,
    state: tauri::State<'_, Together>,
    code: Option<String>,
    name: String,
    look: Value,
) -> Result<(), String> {
    if !together_enabled() {
        return Err("Play together is not set up.".into());
    }
    let mut client = lock(&state.client);
    *client = None;
    *lock(&state.last) = None;
    let last = Arc::clone(&state.last);
    let mode = code.map_or(Mode::Create, Mode::Join);
    *client = Some(Client::connect(SERVER, mode, &name, look, move |view| {
        *lock(&last) = Some(view.clone());
        let _ = app.emit("together", view);
    })?);
    Ok(())
}

#[derive(Deserialize)]
pub struct Ticked {
    id: i64,
    title: String,
    secs: u64,
}

#[tauri::command(async)]
pub fn together_games(state: tauri::State<'_, Together>, games: Vec<Ticked>, ready: bool) {
    let mut ids: HashMap<i64, StoreIds> = (state.ids)().into_iter().map(|s| (s.id, s)).collect();
    let games = games
        .into_iter()
        .map(|g| {
            let s = ids.remove(&g.id).unwrap_or_default();
            LocalGame {
                id: g.id,
                title: g.title,
                secs: g.secs,
                platform: s.platform,
                steam_appid: s.steam_appid,
                ids: s.ids,
            }
        })
        .collect();
    if let Some(client) = lock(&state.client).as_ref() {
        client.set_games(games, ready);
    }
}

#[tauri::command(async)]
pub fn together_look(state: tauri::State<'_, Together>, look: Value) {
    if let Some(client) = lock(&state.client).as_ref() {
        client.set_look(look);
    }
}

/// `start`, `reroll`, `lock`, `back` or `close` (all for the host).
#[tauri::command(async)]
pub fn together_action(state: tauri::State<'_, Together>, action: String) -> Result<(), String> {
    let action = match action.as_str() {
        "start" => Action::Start,
        "reroll" => Action::Reroll,
        "lock" => Action::Lock,
        "back" => Action::Back,
        "close" => Action::Close,
        _ => return Err("Unknown action.".into()),
    };
    if let Some(client) = lock(&state.client).as_ref() {
        client.act(action);
    }
    Ok(())
}

#[tauri::command(async)]
pub fn together_leave(state: tauri::State<'_, Together>) {
    *lock(&state.client) = None;
    *lock(&state.last) = None;
}

/// The latest view, for a window that was reloaded.
#[tauri::command(async)]
pub fn together_state(state: tauri::State<'_, Together>) -> Option<View> {
    lock(&state.last).clone()
}

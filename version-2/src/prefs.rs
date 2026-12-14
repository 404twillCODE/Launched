//! The user's settings as the app reads them: what was chosen in Launched 2, else what
//! Launched 1 had (read-only, imported), else the default.

use crate::store::Store;
use serde_json::Value;

/// The Launched 2 settings object.
pub fn own(store: &Store) -> Value {
    read(store, "settings")
}

fn read(store: &Store, key: &str) -> Value {
    store
        .meta(key)
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| serde_json::json!({}))
}

/// One setting: Launched 2's own value, else Launched 1's.
pub fn get(store: &Store, key: &str) -> Option<Value> {
    let mine = own(store);
    if let Some(v) = mine.get(key).filter(|v| !v.is_null()) {
        return Some(v.clone());
    }
    read(store, "v1_settings")
        .get(key)
        .filter(|v| !v.is_null())
        .cloned()
}

pub fn flag(store: &Store, key: &str, default: bool) -> bool {
    get(store, key).and_then(|v| v.as_bool()).unwrap_or(default)
}

pub fn number(store: &Store, key: &str, default: f64) -> f64 {
    get(store, key).and_then(|v| v.as_f64()).unwrap_or(default)
}

/// Whether a settings object is the plain kind the window may save: flags, numbers, short
/// text and short lists of short text (the Library's platform order).
pub fn acceptable(settings: &Value) -> bool {
    let Some(obj) = settings.as_object() else {
        return false;
    };
    let short = |v: &Value| v.as_str().is_some_and(|s| s.len() <= 200);
    obj.len() <= 64
        && settings.to_string().len() <= 8192
        && obj.values().all(|v| {
            v.is_boolean()
                || v.is_number()
                || v.is_null()
                || short(v)
                || v.as_array().is_some_and(|a| {
                    a.len() <= 32 && a.iter().all(|x| x.as_str().is_some_and(|s| s.len() <= 40))
                })
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launched_2_wins_then_launched_1_then_the_default() {
        let store = Store::open_in_memory().unwrap();
        assert!(flag(&store, "close_to_tray", true));
        store
            .set_meta(
                "v1_settings",
                r#"{"close_to_tray":false,"backups_to_keep":3}"#,
            )
            .unwrap();
        assert!(!flag(&store, "close_to_tray", true));
        store
            .set_meta("settings", r#"{"close_to_tray":true}"#)
            .unwrap();
        assert!(flag(&store, "close_to_tray", false));
        assert_eq!(number(&store, "backups_to_keep", 7.0), 3.0);
    }

    #[test]
    fn only_plain_settings_are_saved() {
        assert!(acceptable(
            &serde_json::json!({"a":true,"b":1.5,"c":"x","lib_platform_order":["steam","epic"]})
        ));
        assert!(!acceptable(&serde_json::json!({"a":{"b":1}})));
        assert!(!acceptable(&serde_json::json!({"a":[1,2]})));
        assert!(!acceptable(&serde_json::json!([1])));
    }
}

//! Small values that should survive a restart: panel widths, collapsed groups, drafts. Kept in
//! memory and saved shortly after a change. Prefix keys with the feature: `"sidebar.width"`.
//!
//! ```ignore
//! let width: f32 = ui_state::get(app, "sidebar.width").unwrap_or(260.0);
//! ui_state::set(app, "sidebar.width", &width);
//! ```

use std::path::Path;
use std::time::Duration;

use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Map, Value};
use t3_core::App;

use crate::file::{Change, JsonFile};

struct UiState {
    values: Map<String, Value>,
    file: JsonFile,
}

pub(crate) fn register(app: &mut App, dir: &Path) {
    let quiet = Duration::from_millis(250);
    let (values, file) =
        JsonFile::open(dir.join("rune-ui-state.json"), None, quiet, app.handle.clone());
    app.insert(UiState { values, file });
}

pub(crate) fn flush(app: &App) {
    if let Some(state) = app.try_get::<UiState>() {
        state.file.flush();
    }
}

/// `None` when never set, or when what is stored no longer fits `T`. Decodes on every call, so
/// keep a large value in your own state and read it once.
pub fn get<T: DeserializeOwned>(app: &App, key: &str) -> Option<T> {
    T::deserialize(app.try_get::<UiState>()?.values.get(key)?).ok()
}

pub fn set<T: Serialize>(app: &mut App, key: &str, value: &T) {
    let Ok(value) = serde_json::to_value(value) else {
        return;
    };
    if app.try_get::<UiState>().is_none_or(|state| state.values.get(key) == Some(&value)) {
        return;
    }
    let state = app.get_mut::<UiState>();
    state.values.insert(key.into(), value.clone());
    state.file.save(vec![Change { path: vec![key.into()], value: Some(value) }]);
}

pub fn remove(app: &mut App, key: &str) {
    if app.try_get::<UiState>().is_none_or(|state| !state.values.contains_key(key)) {
        return;
    }
    let state = app.get_mut::<UiState>();
    state.values.remove(key);
    state.file.save(vec![Change { path: vec![key.into()], value: None }]);
}

/// Every stored key starting with `prefix`, such as `"draft."`.
pub fn keys<'a>(app: &'a App, prefix: &'a str) -> impl Iterator<Item = &'a str> {
    let values = app.try_get::<UiState>().map(|state| &state.values);
    values
        .into_iter()
        .flat_map(Map::keys)
        .map(String::as_str)
        .filter(move |k| k.starts_with(prefix))
}

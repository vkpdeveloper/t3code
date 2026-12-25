//! This device's settings.
//!
//! ```ignore
//! if client::settings(app).word_wrap { .. }
//! client::update(app, tx, |settings| settings.word_wrap = false);
//! app.on::<client::ClientSettingsChanged>(|app, tx, changed| ..);
//! ```

use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;

use rune::Tx;
use t3_core::App;

pub use crate::client_settings::*;
use crate::decode::{lenient, to_map};
use crate::file::{JsonFile, diff};

/// Emitted after every change, with the settings as they were; read the new ones with [`settings`].
#[derive(Clone, Debug)]
pub struct ClientSettingsChanged {
    pub before: ClientSettings,
}

struct Client {
    settings: ClientSettings,
    file: JsonFile,
}

pub(crate) fn register(app: &mut App, dir: &Path) {
    let path = dir.join("client-settings.json");
    let (raw, file) =
        JsonFile::open(path, Some("settings"), Duration::from_millis(50), app.handle.clone());
    let mut settings: ClientSettings = lenient(&raw);
    settings.clamp();
    app.insert(Client { settings, file });
}

pub(crate) fn flush(app: &App) {
    if let Some(client) = app.try_get::<Client>() {
        client.file.flush();
    }
}

pub fn settings(app: &App) -> &ClientSettings {
    static DEFAULTS: OnceLock<ClientSettings> = OnceLock::new();
    match app.try_get::<Client>() {
        Some(client) => &client.settings,
        None => DEFAULTS.get_or_init(ClientSettings::default),
    }
}

/// Changes settings, saves them, and emits [`ClientSettingsChanged`] if anything is different.
pub fn update(app: &mut App, tx: &mut Tx, change: impl FnOnce(&mut ClientSettings)) {
    if app.try_get::<Client>().is_none() {
        return;
    }
    let client = app.get_mut::<Client>();
    let before = client.settings.clone();
    change(&mut client.settings);
    client.settings.clamp();
    if client.settings == before {
        return;
    }
    client.file.save(diff(&to_map(&before), &to_map(&client.settings)));
    app.emit(tx, ClientSettingsChanged { before });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::fs;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("t3-prefs-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Loads `stored`, changes the word wrap, and returns what is on disk afterwards.
    fn save_over(name: &str, stored: &str) -> (App, String) {
        let dir = folder(name);
        let path = dir.join("client-settings.json");
        fs::write(&path, stored).unwrap();
        let mut app = App::default();
        register(&mut app, &dir);
        update(&mut app, &mut Tx::default(), |settings| {
            settings.word_wrap = false;
            settings.read_aloud.voice = "ada".into();
        });
        flush(&app);
        let saved = fs::read_to_string(&path).unwrap();
        fs::remove_dir_all(dir).unwrap();
        (app, saved)
    }

    #[test]
    fn a_save_keeps_fields_this_version_does_not_know() {
        let stored = json!({
            "fromTheFuture": {"a": 1},
            "chatWidth": "enormous",
            "fontSizeCode": 15,
            "readAloud": {"provider": "chatgpt", "newKnob": true},
        });
        let (app, saved) = save_over("unknown", &stored.to_string());
        assert_eq!(settings(&app).font_size_code, 15);
        assert_eq!(settings(&app).chat_width, ChatWidth::Comfortable);
        let mut expected = stored;
        expected["wordWrap"] = json!(false);
        expected["readAloud"]["voice"] = json!("ada");
        assert_eq!(serde_json::from_str::<Value>(&saved).unwrap(), expected);
    }

    #[test]
    fn a_save_keeps_the_older_file_shape() {
        let (app, saved) = save_over("wrapped", r#"{"v":1,"settings":{"confirmQuit":false}}"#);
        assert_eq!(settings(&app).confirm_quit, ConfirmQuit::Direct);
        assert_eq!(
            serde_json::from_str::<Value>(&saved).unwrap(),
            json!({"v": 1, "settings": {"confirmQuit": false, "wordWrap": false, "readAloud": {"voice": "ada"}}}),
        );
    }

    #[test]
    fn an_unreadable_file_is_left_alone() {
        let (app, saved) = save_over("broken", "{ not json");
        assert_eq!(saved, "{ not json");
        assert!(!settings(&app).word_wrap);
    }
}

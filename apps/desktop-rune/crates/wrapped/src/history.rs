//! Only the year of events is saved. Thread names are requested separately for live tooltips.
use super::*;
use std::{fs, path::PathBuf};

fn path(id: &str) -> Option<PathBuf> {
    if id.is_empty()
        || id.len() > 128
        || !id.bytes().all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
    {
        return None;
    }
    Some(t3_prefs::state_dir().join("wrapped-2026").join(format!("{id}.json")))
}

pub(super) fn load(app: &App, id: EnvironmentId, generation: u64, serial: u64, online: bool) {
    let Some(handle) = app.handle.clone() else { return };
    let _ = rune::task::spawn("wrapped-cache", move || {
        let saved = path(&id)
            .and_then(|file| fs::read(file).ok())
            .and_then(|data| serde_json::from_slice::<History>(&data).ok());
        handle.update(move |app: &mut App, tx: &mut Tx| {
            if !current(app, &id, generation, serial) {
                return;
            }
            if !online || saved.as_ref().is_some_and(History::complete) {
                finish(app, tx, &id, saved, online);
                return;
            }
            let Some(handle) = app.handle.clone() else { return };
            app.call(&id.clone(), "server.getWrappedHistory", json!({}), move |app, _, result| {
                if !current(app, &id, generation, serial) {
                    return;
                }
                let _ = rune::task::spawn("wrapped-read", move || {
                    let fresh = result.ok().and_then(|v| serde_json::from_value::<History>(v).ok());
                    if let Some(h) = &fresh
                        && let Some(file) = path(&id)
                        && let Ok(bytes) = serde_json::to_vec(h)
                    {
                        let _ = fs::create_dir_all(file.parent().unwrap());
                        let _ = fs::write(file, bytes);
                    }
                    handle.update(move |app: &mut App, tx: &mut Tx| {
                        if current(app, &id, generation, serial) {
                            finish(app, tx, &id, fresh.or(saved), true)
                        }
                    });
                });
            });
        });
    });
}
fn current(app: &App, id: &str, generation: u64, serial: u64) -> bool {
    let s = app.get::<Story>();
    generation == s.generation
        && !s.playing()
        && s.hosts.get(id).is_some_and(|h| h.serial == serial && h.status == Status::Loading)
}
fn finish(app: &mut App, tx: &mut Tx, id: &str, data: Option<History>, online: bool) {
    let host = app.get_mut::<Story>().hosts.get_mut(id).unwrap();
    host.history = data.map(Arc::new);
    host.status = if !online {
        Status::Offline
    } else if host.history.is_some() {
        Status::Ready
    } else {
        Status::Failed
    };
    rebuild(app, tx)
}

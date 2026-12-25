//! A record of crashes on this machine. Nothing is sent anywhere, as in the current app.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use t3_core::App;

const LIMIT: u64 = 10 * 1024 * 1024;

fn file() -> PathBuf {
    t3_prefs::state_dir().join("logs").join("desktop-rune.log")
}

fn record(line: &str) {
    let path = file();
    let Some(dir) = path.parent() else { return };
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > LIMIT) {
        let _ = fs::rename(&path, path.with_extension("log.1"));
    }
    if let Ok(mut log) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(log, "[{}] {line}", t3_store::Timestamp::now().to_iso());
    }
}

/// A panic in one view loses that frame, not the window and everything open in it.
pub(crate) fn configure(app: rune::App<App>) -> rune::App<App> {
    if rune::is_headless() {
        return app;
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        let trace = std::backtrace::Backtrace::force_capture();
        record(&format!("{panic}\n{trace}"));
        previous(panic);
    }));
    app.recover_panics(true)
}

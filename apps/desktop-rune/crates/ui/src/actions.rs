use std::path::PathBuf;
use std::sync::{Arc, Weak};
use std::time::Duration;

use rune::{El, FileDialogOptions, LiveRegion, Pixels, SubtreeCaptureOptions, Tx};
use t3_core::App;

use crate::button::{Button, ButtonSize};
use crate::icons::Icon;
use crate::state::Ui;
use crate::toast::{Toast, toast};

/// Runs `then` on the UI thread once `delay` has passed. There is no way to cancel it, so `then`
/// checks that it still applies.
pub fn after(app: &App, delay: Duration, then: impl FnOnce(&mut App, &mut Tx) + Send + 'static) {
    let Some(handle) = app.handle.clone() else { return };
    let window = app.window().cloned();
    let run = move || {
        handle.update(move |app: &mut App, tx: &mut Tx| {
            app.within(window.as_ref(), |app| then(app, tx));
        });
    };
    // The only failure is a machine that cannot start one more thread.
    let _ = rune::task::spawn_after("ui-after", delay, run);
}

/// Takes a picture of the element named `key`, from the next frame that draws it.
pub fn take_picture(
    app: &App,
    tx: &mut Tx,
    key: &str,
    options: SubtreeCaptureOptions,
    then: impl FnOnce(&mut App, Result<Pixels, String>, &mut Tx) + 'static,
) {
    // Rune looks for a finished picture only when something wakes the window, so an idle one
    // would keep it waiting until the pointer moves.
    let waiting = Arc::new(());
    keep_awake(app, Arc::downgrade(&waiting));
    tx.capture_subtree_with(key, options, move |app: &mut App, taken, tx: &mut Tx| {
        drop(waiting);
        then(app, taken, tx);
    });
}

fn keep_awake(app: &App, waiting: Weak<()>) {
    after(app, Duration::from_millis(16), move |app, _| {
        if waiting.strong_count() > 0 {
            keep_awake(app, waiting);
        }
    });
}

/// Copies text and says so to screen readers. Failures show a toast.
pub fn copy(tx: &mut Tx, value: impl Into<String>) {
    tx.copy_then(value, |app: &mut App, result, tx: &mut Tx| match result {
        Ok(()) => tx.announce("Copied", LiveRegion::Polite),
        // A newer copy replaced this one, which is what the person asked for.
        Err(rune::CopyError::Superseded) => {}
        Err(error) => toast(app, tx, Toast::error("Could not copy").description(error.to_string())),
    });
}

/// [`copy`], and [`is_copied`] answers true for `key` for a moment.
pub fn copy_marked(app: &mut App, tx: &mut Tx, key: &str, value: impl Into<String>) {
    copy(tx, value);
    let ui = app.get_mut::<Ui>();
    ui.copies += 1;
    let (turn, key) = (ui.copies, key.to_owned());
    ui.copied.insert(key.clone(), turn);
    tx.animated();
    after(app, Duration::from_millis(1500), move |app, tx| {
        let copied = &mut app.get_mut::<Ui>().copied;
        // Copying again starts the moment over.
        if copied.get(&key) == Some(&turn) {
            copied.remove(&key);
            tx.animated();
        }
    });
}

pub fn is_copied(app: &App, key: &str) -> bool {
    app.get::<Ui>().copied.contains_key(key)
}

/// An icon button that copies and turns into a check for a moment. `value` runs on press.
pub fn copy_button(
    app: &App,
    key: &str,
    label: &str,
    size: ButtonSize,
    value: impl Fn(&App) -> String + 'static,
) -> El {
    let owned = key.to_owned();
    let copied = is_copied(app, key);
    let (icon, label) = if copied { (Icon::Check, "Copied") } else { (Icon::Copy, label) };
    Button::icon(icon, label)
        .key(key)
        .size(size)
        .on_press(move |app, tx| {
            let value = value(app);
            copy_marked(app, tx, &owned, value);
        })
        .build(app)
}

/// Opens a web or mail address outside the app. Failures show a toast.
pub fn open_link(app: &mut App, tx: &mut Tx, url: &str) {
    if let Err(error) = tx.open_url(url) {
        toast(app, tx, Toast::error("Could not open the link").description(error.to_string()));
    }
}

/// Asks for files. `then` runs only when at least one was picked. `filters` holds
/// `(name, extensions)` pairs and may be empty.
pub fn choose_files(
    tx: &mut Tx,
    title: &str,
    filters: &[(&str, &[&str])],
    then: impl FnOnce(&mut App, Vec<PathBuf>, &mut Tx) + 'static,
) {
    tx.open_files(
        options(title, filters),
        move |app: &mut App, answer, tx: &mut Tx| match answer {
            Ok(Some(paths)) if !paths.is_empty() => then(app, paths, tx),
            Ok(_) => {}
            Err(error) => dialog_failed(app, tx, &error),
        },
    );
}

/// Asks for one existing folder.
pub fn choose_folder(
    tx: &mut Tx,
    title: &str,
    then: impl FnOnce(&mut App, PathBuf, &mut Tx) + 'static,
) {
    tx.open_folder(options(title, &[]), move |app: &mut App, answer, tx: &mut Tx| match answer {
        Ok(Some(path)) => then(app, path, tx),
        Ok(None) => {}
        Err(error) => dialog_failed(app, tx, &error),
    });
}

/// Asks where to save, suggesting `file_name`.
pub fn choose_save_path(
    tx: &mut Tx,
    title: &str,
    file_name: &str,
    then: impl FnOnce(&mut App, PathBuf, &mut Tx) + 'static,
) {
    let options = FileDialogOptions { file_name: Some(file_name.into()), ..options(title, &[]) };
    tx.save_file(options, move |app: &mut App, answer, tx: &mut Tx| match answer {
        Ok(Some(path)) => then(app, path, tx),
        Ok(None) => {}
        Err(error) => dialog_failed(app, tx, &error),
    });
}

fn options(title: &str, filters: &[(&str, &[&str])]) -> FileDialogOptions {
    let owned = |list: &[&str]| list.iter().map(|item| (*item).to_owned()).collect();
    FileDialogOptions {
        title: title.into(),
        filters: filters.iter().map(|(name, list)| ((*name).to_owned(), owned(list))).collect(),
        ..FileDialogOptions::default()
    }
}

fn dialog_failed(app: &mut App, tx: &mut Tx, error: &dyn std::fmt::Display) {
    toast(app, tx, Toast::error("Could not open the file picker").description(error.to_string()));
}

/// Linked words that open `url` outside the app.
pub fn link(app: &App, label: &str, url: impl Into<String>) -> El {
    let (c, url) = (&app.colors, url.into());
    rune::row()
        .key(format!("link-{url}"))
        .role("link")
        .label(label)
        .focusable(true)
        .press_on_return()
        .radius(3.0)
        .focus_ring(1.5, 0.0, c.focus)
        .cursor(rune::Cursor::Pointer)
        .hover_group()
        .on_press(move |app: &mut App, tx: &mut Tx| open_link(app, tx, &url))
        .child(rune::text(label).color(c.link).group_color(c.link_hover))
}

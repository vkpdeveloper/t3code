//! What a panel shows while there is no file to show, and the strips above one.

use rune::{Align, El, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, busy_mark, font, icon};

use crate::asset::Grants;
use crate::state::{Content, Failed, FileKey, Files, OpenFile, TextFile};
use crate::write;

fn centered(content: El) -> El {
    let page = col().w_full().grow(1.0).min_h(0.0).items_center().justify_center();
    page.px(24.0).py(16.0).child(content)
}

pub fn loading(app: &App) -> El {
    let mark = busy_mark(app, 20.0).label(t(app, "Loading file", &[]));
    centered(mark)
}

pub fn checking(app: &App) -> El {
    centered(t3_ui::busy(app, t(app, "Checking file access...", &[])))
}

fn line(app: &App, message: String) -> El {
    text(message).font(font::SMALL).color(app.colors.text_muted).wrap().align(Align::Center)
}

pub fn failure(app: &App, key: &FileKey, message: String, retry: bool) -> El {
    failed(app, key, &Failed { message, fixed: !retry, ..Failed::default() })
}

pub fn failed(app: &App, key: &FileKey, failed: &Failed) -> El {
    let c = &app.colors;
    let message =
        text(failed.message.clone()).font(font::ROW).color(c.text).wrap().align(Align::Center);
    let mark = el().pb(4.0).child(icon(Icon::TriangleAlert, 20.0).color(c.attention));
    let mut lines = col().gap(4.0).max_w(420.0).items_center().child(mark).child(message);
    if let Some(reason) = &failed.reason {
        lines = lines.child(line(app, reason.clone()));
    }
    if let Some(size) = failed.size {
        lines = lines.child(line(app, tr(app).bytes(size)));
    }
    if let Some(path) = &failed.attempted {
        let path =
            text(path.clone()).font(font::MONO).color(c.text).wrap_anywhere().selectable(true);
        lines =
            lines.child(line(app, t(app, "Attempted path", &[]))).child(path.align(Align::Center));
    }
    if let Some(folder) = &failed.folder {
        let hint = "Workspace folder: {cwd}. Check the link's path or locate the file in Files.";
        lines = lines.child(line(app, t!(app, hint, cwd = folder.clone())));
    }
    let any_size = failed.too_large;
    let label = if any_size { "Load anyway" } else { "Try again" };
    let of = key.clone();
    let action = Button::new(t(app, label, &[])).key("retry").size(ButtonSize::Sm).on_press(
        move |app, tx| {
            if let Some(file) = app.get_mut::<Files>().file_mut(&of) {
                file.any_size |= any_size;
                if !matches!(file.content, Content::Text(_)) {
                    file.content = Content::Loading;
                }
            }
            write::reload(app, tx, &of);
        },
    );
    let action = (!failed.fixed).then(|| action.build(app));
    centered(col().gap(12.0).items_center().role("alert").child(lines).children(action))
}

/// A strip under the header, for a limit the person should know about.
pub fn notice(app: &App, message: String) -> El {
    let c = &app.colors;
    let mark = icon(Icon::TriangleAlert, 14.0).color(c.attention);
    let message = text(message).font(font::SMALL).color(c.text_muted).wrap().shrink();
    strip(app, row().gap(8.0).items_center().child(mark).child(message)).role("status")
}

pub fn strip(app: &App, content: El) -> El {
    let line = el().w_full().h(1.0).fill(app.colors.hairline);
    col().w_full().child(content.w_full().px(12.0).py(6.0)).child(line)
}

/// The strips above a text: no write access, a changed file, a text cut short.
pub fn strips(app: &App, key: &FileKey, file: &OpenFile, content: Option<&TextFile>) -> Vec<El> {
    let c = &app.colors;
    let grants = app.get::<Files>().grants.get(&key.environment);
    let mut strips = Vec::new();
    if !key.is_host() && matches!(grants, Some(Grants { write: false, .. })) {
        let message = "Read-only connection. Unsaved edits are kept until write access returns.";
        let message = text(t(app, message, &[])).font(font::SMALL).color(c.text_muted);
        strips.push(strip(app, row().child(message.wrap().shrink())).key("read-only"));
    }
    let Some(content) = content else { return strips };
    if content.saves.changed_on_disk() {
        strips.push(changed(app, key, content.saves.is_overwriting()).key("changed"));
    }
    // The rest is usually on its way.
    if content.truncated && !file.loading {
        let size = tr(app).count(content.bytes as i64);
        let message = "Preview limited to the first 1 MB of a {formatted} byte file.";
        strips.push(notice(app, t!(app, message, formatted = size)).key("cut-short"));
    }
    strips
}

fn changed(app: &App, key: &FileKey, busy: bool) -> El {
    let message = "The file changed on disk while you were editing. Saving replaces that change.";
    let message = text(t(app, message, &[])).font(font::SMALL).color(app.colors.text_muted);
    let button = |id: &str, label: &str| {
        let button = Button::new(t(app, label, &[])).key(id);
        button.kind(ButtonKind::Outline).size(ButtonSize::Xs).disabled(busy)
    };
    let (keep, drop) = (key.clone(), key.clone());
    let writable = app.get::<Files>().can_write(key);
    let save = button("overwrite", "Save")
        .disabled(busy || !writable)
        .on_press(move |app, _| write::overwrite(app, &keep));
    let load = button("discard", "Load the file and drop my changes")
        .on_press(move |app, tx| write::discard(app, tx, &drop));
    let buttons = row().gap(8.0).child(save.build(app)).child(load.build(app));
    strip(app, col().gap(6.0).role("status").child(message.w_full().wrap()).child(buttons))
}

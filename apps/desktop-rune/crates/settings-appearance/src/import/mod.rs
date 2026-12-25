//! "Add a theme": from Open VSX, from files, or from pasted JSON.

mod community;
mod openvsx;
mod package;

use std::io::Read;
use std::path::{Path, PathBuf};

use rune::{El, TextEdit, Tx, col, el, row, text};
use t3_core::{App, motion};
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, Icon, Toast, Tone, choose_files, close, font, notice,
    open, separator, toast,
};

use crate::theme::{self, Appearance, Problem, Theme};
use crate::{in_background, library, names, vscode};
use community::Search;

const DIALOG: &str = "theme-import";
const MAX_FILE: u64 = 256 * 1024;
const EXAMPLE: &str = "{\n  \"version\": 1,\n  \"name\": \"Rosewood\",\n  \"appearance\": \"light\",\n  \"colors\": { ... }\n}";

/// One opening of the dialog.
#[derive(Default)]
struct Import {
    /// Numbers the work on other threads. It outlives an opening, so what comes back late for a
    /// closed dialog is not taken for the open one's.
    tickets: u64,
    json: TextEdit,
    file: Option<String>,
    problem: Option<String>,
    /// The ticket of the files being read.
    reading: Option<u64>,
    dropping: bool,
    /// Themes whose ids are taken, waiting for the person to say what to do.
    conflicts: Vec<Theme>,
    conflict_file: Option<String>,
    search: Search,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Import::default());
}

fn state(app: &App) -> &Import {
    app.get::<Import>()
}

fn state_mut(app: &mut App) -> &mut Import {
    app.get_mut::<Import>()
}

fn ticket(app: &mut App) -> u64 {
    let import = state_mut(app);
    import.tickets += 1;
    import.tickets
}

/// Drops everything the last opening held, and with it the results still on their way.
fn reset(app: &mut App) {
    let import = state_mut(app);
    import.search.stop();
    *import = Import { tickets: import.tickets, ..Import::default() };
}

pub fn open_import(app: &mut App, tx: &mut Tx) {
    reset(app);
    open(app, tx, DIALOG);
}

fn finish(app: &mut App, tx: &mut Tx) {
    close(app, tx, DIALOG);
    reset(app);
}

struct Picked {
    name: String,
    text: Result<String, Unread>,
}

enum Unread {
    TooLarge(u64),
    Failed,
}

fn read(path: &Path) -> Picked {
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let load = || {
        let about = std::fs::metadata(path).ok().filter(std::fs::Metadata::is_file);
        let size = about.ok_or(Unread::Failed)?.len();
        if size > MAX_FILE {
            return Err(Unread::TooLarge(size));
        }
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path).map_err(|_| Unread::Failed)?;
        file.take(MAX_FILE).read_to_end(&mut bytes).map_err(|_| Unread::Failed)?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    Picked { name, text: load() }
}

fn oversized(app: &App, size: u64) -> String {
    let says = "That file is {size}. Theme files are only a few KB, so this one was not read (limit {limit}).";
    let size = tr(app).bytes(size);
    t(app, says, &[("size", size.into()), ("limit", tr(app).bytes(MAX_FILE).into())])
}

fn unread(app: &App, why: &Unread) -> String {
    match why {
        Unread::TooLarge(size) => oversized(app, *size),
        Unread::Failed => t(app, "Could not read that file. Paste the JSON below instead.", &[]),
    }
}

/// One file fills the editor. Several are installed at once.
fn take_files(app: &mut App, paths: Vec<PathBuf>) {
    let ticket = ticket(app);
    state_mut(app).reading = Some(ticket);
    let work = move || paths.iter().map(|path| read(path)).collect::<Vec<_>>();
    in_background(app, work, move |app, tx, mut picked| {
        if state(app).reading != Some(ticket) {
            return;
        }
        state_mut(app).reading = None;
        tx.animated();
        if picked.len() != 1 {
            install_all(app, tx, picked);
            return;
        }
        let Picked { name, text } = picked.remove(0);
        match text {
            Ok(text) => {
                let import = state_mut(app);
                import.json = TextEdit::new(text);
                import.file = Some(name);
                import.problem = None;
            }
            Err(why) => state_mut(app).problem = Some(unread(app, &why)),
        }
    });
}

fn is_taken(app: &App, theme: &Theme) -> bool {
    library::custom(app).iter().any(|known| known.id == theme.id)
}

fn install_all(app: &mut App, tx: &mut Tx, picked: Vec<Picked>) {
    let mut failures = Vec::new();
    let mut parsed = Vec::new();
    for Picked { name, text } in picked {
        let theme = match &text {
            Ok(text) => vscode::parse_import(text).map_err(|problem| problem.text(app)),
            Err(why) => Err(unread(app, why)),
        };
        match theme {
            Ok(theme) => parsed.push((theme, Some(name))),
            Err(problem) => failures.push(format!("{name}: {problem}")),
        }
    }
    let joined = names::paired(names::told_apart(parsed), None);
    let mut installed = Vec::new();
    let mut conflicts = Vec::new();
    for theme in names::told_apart(joined.into_iter().map(|theme| (theme, None)).collect()) {
        let theme = theme::with_installed_id(theme, library::custom(app));
        if is_taken(app, &theme) {
            conflicts.push(theme);
            continue;
        }
        match library::install(app, tx, &theme) {
            Ok(()) => installed.push(theme),
            Err(problem) => failures.push(format!("{}: {}", theme.label, problem.text(app))),
        }
    }
    say_added(app, tx, &installed, false);
    let done = !installed.is_empty() && conflicts.is_empty() && failures.is_empty();
    let import = state_mut(app);
    import.problem = (!failures.is_empty()).then(|| failures.join("; "));
    import.conflict_file = None;
    import.conflicts = conflicts;
    if done {
        finish(app, tx);
    }
}

fn say_added(app: &mut App, tx: &mut Tx, themes: &[Theme], updated: bool) {
    let Some(first) = themes.first() else {
        return;
    };
    let says = if updated {
        "{count, plural, =1 {{label} updated} other {{count} themes updated}}"
    } else {
        "{count, plural, =1 {{label} added} other {{count} themes added}}"
    };
    let title =
        t(app, says, &[("count", themes.len().into()), ("label", first.label.as_str().into())]);
    toast(app, tx, Toast::success(title).description(labels(themes)));
}

fn labels(themes: &[Theme]) -> String {
    themes.iter().map(|theme| theme.label.as_str()).collect::<Vec<_>>().join(", ")
}

fn submit(app: &mut App, tx: &mut Tx) {
    let import = state(app);
    let size = import.json.text.len() as u64;
    if size > MAX_FILE {
        state_mut(app).problem = Some(oversized(app, size));
        return;
    }
    let theme = match vscode::parse_import(&import.json.text) {
        Ok(theme) => theme::with_installed_id(theme, library::custom(app)),
        Err(problem) => return report(app, &problem),
    };
    if is_taken(app, &theme) {
        let import = state_mut(app);
        import.problem = None;
        import.conflict_file = import.file.clone();
        import.conflicts = vec![theme];
        tx.animated();
        return;
    }
    if let Err(problem) = library::install(app, tx, &theme) {
        return report(app, &problem);
    }
    library::use_theme(app, tx, &theme);
    let now = match theme.only_appearance() {
        None => "It’s now active.",
        Some(Appearance::Light) => "It’s now your light theme.",
        Some(Appearance::Dark) => "It’s now your dark theme.",
    };
    let added = t(app, "{label} added", &[("label", theme.label.as_str().into())]);
    toast(app, tx, Toast::success(added).description(t(app, now, &[])));
    finish(app, tx);
}

fn report(app: &mut App, problem: &Problem) {
    state_mut(app).problem = Some(problem.text(app));
}

fn settle_conflicts(app: &mut App, tx: &mut Tx, update: bool) {
    let import = state_mut(app);
    let conflicts = std::mem::take(&mut import.conflicts);
    let file = import.conflict_file.take().filter(|_| conflicts.len() == 1);
    let preferred = file.map(|file| names::humanized(names::file_stem(&file)));
    let mut done = Vec::new();
    let mut failures: Vec<String> = import.problem.take().into_iter().collect();
    for theme in conflicts {
        let label = theme.label.clone();
        let installed = library::custom(app);
        let result = if update {
            // A theme from a collection stays in it.
            let known = installed.iter().find(|known| known.id == theme.id);
            let kept = known.and_then(|known| known.collection.clone());
            let theme = Theme { collection: kept.or(theme.collection.clone()), ..theme };
            library::update(app, tx, &theme).map(|()| theme)
        } else {
            names::copy_of(&theme, preferred.as_deref(), installed)
                .and_then(|copy| library::install(app, tx, &copy).map(|()| copy))
        };
        match result {
            Ok(theme) => done.push(theme),
            Err(problem) => failures.push(format!("{label}: {}", problem.text(app))),
        }
    }
    say_added(app, tx, &done, update);
    if failures.is_empty() {
        finish(app, tx);
    } else {
        state_mut(app).problem = Some(failures.join("; "));
        tx.animated();
    }
}

pub(crate) fn dialog(app: &App) {
    let dialog = Dialog::new(DIALOG, t(app, "Add a theme", &[])).width(768.0);
    dialog.on_close(|app, _| reset(app)).build(app, |dialog| {
        let import = state(app);
        let dialog = dialog.child(community::section(app)).child(divider(app));
        let dialog = if import.conflicts.is_empty() {
            dialog.child(file_box(app)).child(json_field(app))
        } else {
            dialog.child(installed_already(app))
        };
        let problem = import.problem.as_ref();
        let dialog = match problem {
            Some(problem) => {
                dialog.child(notice(app, Tone::Error, problem.as_str(), None).key("import-problem"))
            }
            None => dialog,
        };
        let button = |label: &str, key: &str| Button::new(t(app, label, &[])).key(key);
        let cancel = button("Cancel", "theme-import-cancel").ghost().on_press(finish);
        if import.conflicts.is_empty() {
            let blank = import.json.text.trim().is_empty() || import.reading.is_some();
            let add = button("Add theme", "theme-import-add").lead(Icon::Plus).primary();
            return dialog.action(cancel).action(add.disabled(blank).on_press(submit));
        }
        let back = button("Back", "theme-import-back").ghost().on_press(|app, tx| {
            state_mut(app).conflicts.clear();
            tx.animated();
        });
        let both = button("Keep both", "theme-import-both").kind(ButtonKind::Outline);
        let update = button("Update existing", "theme-import-update").primary();
        dialog
            .action(cancel)
            .action(back)
            .action(both.on_press(|app, tx| settle_conflicts(app, tx, false)))
            .action(update.on_press(|app, tx| settle_conflicts(app, tx, true)))
    });
}

fn divider(app: &App) -> El {
    let line = || el().w(0.0).grow(1.0).child(separator(app));
    let words = t(app, "or import a file", &[]).to_uppercase();
    row()
        .w_full()
        .gap(12.0)
        .items_center()
        .a11y_hidden()
        .child(line())
        .child(text(words).font(font::LABEL).color(app.colors.text_faint))
        .child(line())
}

fn installed_already(app: &App) -> El {
    let c = &app.colors;
    let labels = labels(&state(app).conflicts);
    col()
        .key("theme-import-conflicts")
        .w_full()
        .padding(12.0)
        .gap(4.0)
        .radius(12.0)
        .fill(c.surface)
        .border(1.0, c.hairline)
        .child(text(t(app, "Already installed", &[])).font(font::BODY_MEDIUM).color(c.text))
        .child(text(labels).font(font::SMALL).color(c.text_muted).wrap())
}

fn file_box(app: &App) -> El {
    let c = &app.colors;
    let import = state(app);
    let hint = || t(app, "Drop T3 Code or VS Code .json files", &[]);
    let file = import.file.clone().unwrap_or_else(hint);
    let reading = import.reading.is_some();
    let choose = Button::new(t(app, if reading { "Reading…" } else { "Choose files" }, &[]))
        .key("theme-import-choose")
        .lead(Icon::Download)
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .disabled(reading)
        .on_press(|app, tx| {
            let title = t(app, "Choose files", &[]);
            choose_files(tx, &title, &[("JSON", &["json"])], |app, paths, _| {
                take_files(app, paths)
            });
        });
    let words = col()
        .w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(text(t(app, "Theme file", &[])).font(font::BODY_MEDIUM).color(c.text))
        .child(text(file).font(font::SMALL).color(c.text_muted).truncate());
    row()
        .key("theme-import-files")
        .w_full()
        .padding(12.0)
        .gap(12.0)
        .items_center()
        .radius(12.0)
        .fill(if import.dropping { c.accent.alpha(0.1) } else { c.surface })
        .border(1.0, if import.dropping { c.focus } else { c.border })
        .border_dash(4.0, 4.0)
        .on_drop_files(|app: &mut App, paths: &[PathBuf], _: &mut Tx| {
            state_mut(app).dropping = false;
            take_files(app, paths.to_vec());
        })
        .on_drop_hover(|app: &mut App, here: bool, tx: &mut Tx| {
            state_mut(app).dropping = here;
            tx.motion(motion::CONTROL);
        })
        .child(words)
        .child(choose.build(app))
}

fn json_field(app: &App) -> El {
    let c = &app.colors;
    let label = t(app, "Theme JSON", &[]);
    let field = rune::text_input(&state(app).json, font::MONO)
        .key("theme-json-editor")
        .label(label.clone())
        .placeholder(EXAMPLE, c.text_faint)
        .color(c.text)
        .caret_color(c.text)
        .on_edit(|app: &mut App| &mut state_mut(app).json)
        .on_input_change(|app: &mut App, _: &mut Tx| state_mut(app).problem = None)
        .w_full()
        .min_h(152.0);
    let field = col()
        .key("theme-json-box")
        .w_full()
        .max_h(320.0)
        .padding(12.0)
        .radius(12.0)
        .fill(c.surface)
        .border(1.0, c.border)
        .scroll(Default::default())
        .child(field);
    col().w_full().gap(8.0).child(text(label).font(font::BODY_MEDIUM).color(c.text)).child(field)
}

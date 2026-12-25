//! The row above a file: where it is, and what can be done with it.

use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use rune::{Cx, El, GrowthSpec, ScrollSpec, Tx, col, el, row, text};
use serde::Deserialize;
use serde_json::json;
use t3_core::App;
use t3_core::intent::{OpenPanel, Panel};
use t3_prefs::t;
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, Popover, busy_mark, file_icon, folder_icon, font, icon};

use crate::actions;
use crate::state::{FileKey, Files, OpenFile};

const ROW: f32 = 28.0;

/// The folder menus between the parts of a path.
#[derive(Default)]
pub struct Folders {
    /// The folder the open menu lists, empty for the project's own.
    at: String,
    listed: HashMap<(FileKey, String), Listing>,
}

enum Listing {
    Loading,
    Failed,
    Ready { entries: Arc<[Entry]>, partial: bool },
}

#[derive(Clone, Deserialize)]
struct Entry {
    path: String,
    kind: String,
    #[serde(default)]
    ignored: bool,
}

#[derive(Deserialize)]
struct Entries {
    entries: Vec<Entry>,
    #[serde(default)]
    truncated: bool,
}

impl Entry {
    fn is_folder(&self) -> bool {
        self.kind == "directory"
    }

    fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

/// Compares names the way people count: "file 2" comes before "file 10".
fn natural(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left.chars().peekable(), right.chars().peekable());
    let number = |chars: &mut std::iter::Peekable<std::str::Chars>| {
        let mut value = 0u64;
        while let Some(digit) = chars.peek().and_then(|it| it.to_digit(10)) {
            value = value.saturating_mul(10).saturating_add(digit.into());
            chars.next();
        }
        value
    };
    loop {
        let order = match (left.peek().copied(), right.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
            (Some(a), Some(b)) if a.is_ascii_digit() && b.is_ascii_digit() => {
                number(&mut left).cmp(&number(&mut right))
            }
            (Some(a), Some(b)) => {
                left.next();
                right.next();
                a.to_lowercase().cmp(b.to_lowercase())
            }
        };
        if order.is_ne() {
            return order;
        }
    }
}

fn children(entries: Vec<Entry>, folder: &str) -> Arc<[Entry]> {
    let inside = |entry: &Entry| {
        let rest = match folder {
            "" => Some(entry.path.as_str()),
            _ => entry.path.strip_prefix(folder).and_then(|rest| rest.strip_prefix('/')),
        };
        rest.is_some_and(|rest| !rest.is_empty() && !rest.contains('/'))
    };
    let mut entries: Vec<_> = entries.into_iter().filter(inside).collect();
    entries.sort_by(|a, b| {
        b.is_folder().cmp(&a.is_folder()).then_with(|| natural(a.name(), b.name()))
    });
    entries.into()
}

fn list(app: &mut App, key: &FileKey, folder: &str) {
    let folders = &mut app.get_mut::<Files>().folders;
    folders.at = folder.to_owned();
    let at = (key.clone(), folder.to_owned());
    // A listing already here stays in view while it is read again.
    if !matches!(folders.listed.get(&at), Some(Listing::Ready { .. })) {
        folders.listed.insert(at.clone(), Listing::Loading);
    }
    let payload = json!({ "cwd": key.cwd, "directoryPath": folder });
    app.call(&key.environment, "projects.listEntries", payload, move |app, _, result| {
        let entries = result.ok().and_then(|it| serde_json::from_value::<Entries>(it).ok());
        let listing = match entries {
            Some(read) => {
                Listing::Ready { entries: children(read.entries, &at.1), partial: read.truncated }
            }
            None => Listing::Failed,
        };
        app.get_mut::<Files>().folders.listed.insert(at, listing);
    });
}

fn project_name(app: &App, key: &FileKey, file: Option<&OpenFile>) -> String {
    let title = file.and_then(|file| {
        let store = app.try_get::<Store>()?;
        let thread = store.thread(&file.thread)?;
        Some(store.project(&key.environment, &thread.project_id)?.title.clone())
    });
    title.unwrap_or_else(|| crate::kind::file_name(&key.cwd).to_owned())
}

/// Every folder on the way to the file, then the file: label and path.
fn crumbs(path: &str, project: Option<&str>) -> Vec<(String, String)> {
    let mut crumbs: Vec<_> =
        project.map(|name| (name.to_owned(), String::new())).into_iter().collect();
    let mut start = 0;
    for part in path.split_inclusive(['/', '\\']) {
        let end = start + part.len();
        let label = part.trim_end_matches(['/', '\\']);
        let label = if label.is_empty() { part } else { label };
        let whole = path[..end].trim_end_matches(['/', '\\']);
        crumbs.push((label.to_owned(), if whole.is_empty() { part } else { whole }.to_owned()));
        start = end;
    }
    crumbs
}

pub fn crumbs_key(key: &FileKey) -> String {
    format!("{}:crumbs", key.id())
}

pub fn view(app: &App, cx: &mut Cx<App>, key: &FileKey, file: Option<&OpenFile>) -> El {
    let project = (!key.is_host()).then(|| project_name(app, key, file));
    let crumbs = crumbs(&key.path, project.as_deref());
    let last = crumbs.len().saturating_sub(1);
    let mut strip = row().h_full().items_center();
    for (at, (label, path)) in crumbs.iter().enumerate() {
        strip = strip.child(crumb(app, key, file, label, path, at == last));
        if at < last {
            strip = strip.child(between(app, key, project.as_deref(), at, label, path));
        }
    }
    let strip = el()
        .key(crumbs_key(key))
        .role("navigation")
        .label(t(app, "File path", &[]))
        .grow(1.0)
        .shrink()
        .h_full()
        .scroll_x()
        .child(strip);
    let header = row()
        .w_full()
        .h(39.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .child(strip)
        .child(row().gap(2.0).children(actions::buttons(app, cx, key, file)));
    let line = el().w_full().h(1.0).fill(app.colors.hairline);
    col().key("header").w_full().child(header).child(line)
}

fn crumb(
    app: &App,
    key: &FileKey,
    file: Option<&OpenFile>,
    label: &str,
    path: &str,
    current: bool,
) -> El {
    let c = &app.colors;
    let name = text(label.to_owned()).truncate();
    let tip = if path.is_empty() { label } else { path };
    let crumb = el().key(format!("crumb:{path}")).max_w(160.0).px(2.0).py(1.0).radius(3.0);
    let crumb = crumb.help(tip.to_owned());
    if current {
        return crumb.child(name.font(font::SMALL_MEDIUM).color(c.text));
    }
    let name = name.font(font::SMALL).color(c.text_muted);
    let Some(file) = file.filter(|_| !key.is_host()) else { return crumb.child(name) };
    let thread = file.thread.clone();
    crumb
        .hover_group()
        .role("button")
        .label(label.to_owned())
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .child(name.group_color(c.text))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, OpenPanel { thread: thread.clone(), panel: Panel::Files });
        })
}

/// The chevron after a folder, which opens what is in it.
fn between(
    app: &App,
    key: &FileKey,
    project: Option<&str>,
    at: usize,
    label: &str,
    path: &str,
) -> El {
    let c = &app.colors;
    let Some(project) = project else {
        return el().px(4.0).child(icon(Icon::ChevronRight, 14.0).color(c.text_faint));
    };
    let popover = format!("{}:folder:{at}", key.id());
    let button = format!("{popover}:button");
    let menu = Popover::new(popover.clone()).padding(4.0).width(260.0);
    let menu = menu.label(t!(app, "Browse {folder}", folder = label.to_owned()));
    menu.build_beside(app, &button, || folder_menu(app, key, &popover, path, project));
    let (of, folder, id) = (key.clone(), path.to_owned(), popover.clone());
    row()
        .key(button)
        .size(16.0, 20.0)
        .center()
        .radius(3.0)
        .hover_group()
        .role("button")
        .label(t!(app, "Browse {folder}", folder = label.to_owned()))
        .expanded(t3_ui::is_open(app, &popover))
        .focusable(true)
        .press_on_return()
        .hover_fill(c.row_highlight)
        .focus_ring(1.5, -1.5, c.focus)
        .child(icon(Icon::ChevronRight, 14.0).color(c.text_faint).group_color(c.text))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            if !t3_ui::is_open(app, &id) {
                list(app, &of, &folder);
            }
            t3_ui::toggle(app, tx, &id);
        })
}

fn menu_row(app: &App, id: String, lead: El, label: &str, muted: bool) -> El {
    let c = &app.colors;
    let ink = if muted { c.text_muted } else { c.text };
    row()
        .key(id)
        .w_full()
        .h(ROW)
        .gap(8.0)
        .px(8.0)
        .items_center()
        .radius(5.0)
        .child(lead)
        .child(text(label.to_owned()).font(font::SMALL).color(ink).truncate().grow(1.0).shrink())
}

fn pressable(app: &App, item: El, press: impl Fn(&mut App, &mut Tx) + 'static) -> El {
    let item = item.role("menuitem").focusable(true).press_on_return();
    item.hover_fill(app.colors.row_highlight)
        .focus_ring(1.5, -1.5, app.colors.focus)
        .on_press(press)
}

fn said(app: &App, message: &str) -> El {
    let message = text(t(app, message, &[])).font(font::SMALL).color(app.colors.text_muted);
    el().w_full().px(8.0).py(6.0).child(message.wrap())
}

fn folder_menu(app: &App, key: &FileKey, popover: &str, root: &str, project: &str) -> El {
    let folders = &app.get::<Files>().folders;
    let at = folders.at.as_str();
    let line = || el().w_full().py(4.0).child(t3_ui::separator(app));
    let mut menu = col().w_full();
    if at != root {
        let parent = at.rsplit_once('/').map_or("", |(parent, _)| parent).to_owned();
        let folder = match parent.rsplit('/').next() {
            None | Some("") => project,
            Some(name) => name,
        };
        let label = t!(app, "Back to {folder}", folder = folder.to_owned());
        let lead = icon(Icon::ArrowLeft, 14.0).color(app.colors.text_muted);
        let back = menu_row(app, "back".into(), lead, &label, false);
        let of = key.clone();
        menu = menu.child(pressable(app, back, move |app, _| list(app, &of, &parent)));
        menu = menu.child(line());
    }
    let (entries, partial) = match folders.listed.get(&(key.clone(), at.to_owned())) {
        None | Some(Listing::Loading) => {
            let label = t(app, "Loading folder…", &[]);
            let row = menu_row(app, "loading".into(), busy_mark(app, 14.0), &label, true);
            return menu.child(row);
        }
        Some(Listing::Failed) => {
            let lead = icon(Icon::RefreshCw, 14.0).color(app.colors.text_muted);
            let label = t(app, "Retry loading folder", &[]);
            let retry = menu_row(app, "retry".into(), lead, &label, false);
            let (of, folder) = (key.clone(), at.to_owned());
            return menu.child(pressable(app, retry, move |app, _| list(app, &of, &folder)));
        }
        Some(Listing::Ready { entries, partial }) => (entries.clone(), *partial),
    };
    if entries.is_empty() {
        menu = menu.child(said(app, "This folder is empty."));
    } else {
        let height = (entries.len() as f32 * ROW).min(ROW * 12.0);
        let (of, id, names) = (key.clone(), popover.to_owned(), entries.clone());
        let rows = col().w_full().growth(GrowthSpec::default()).virtual_rows(
            entries.len(),
            ROW,
            move |_: &App, at| names[at].path.clone().into(),
            move |app: &App, at| entry_row(app, &of, &id, &entries[at]),
        );
        let list = el()
            .key(format!("{popover}:{at}"))
            .w_full()
            .h(height)
            .scroll(ScrollSpec::default())
            .child(rows);
        menu = menu.child(list);
    }
    if partial {
        menu = menu.child(line()).child(said(app, "Some workspace entries are not shown."));
    }
    menu
}

fn entry_row(app: &App, key: &FileKey, popover: &str, entry: &Entry) -> El {
    let lead =
        if entry.is_folder() { folder_icon(app, 14.0) } else { file_icon(&entry.path, 14.0) };
    let item = menu_row(app, entry.path.clone(), lead, entry.name(), entry.ignored);
    let (of, path) = (key.clone(), entry.path.clone());
    if entry.is_folder() {
        let more = icon(Icon::ChevronRight, 14.0).color(app.colors.text_faint);
        return pressable(app, item.child(more), move |app, _| list(app, &of, &path));
    }
    let current = *entry.path == *key.path;
    let mark = current.then(|| icon(Icon::Check, 14.0).color(app.colors.text_muted));
    let popover = popover.to_owned();
    pressable(app, item.children(mark), move |app, tx| {
        t3_ui::close(app, tx, &popover);
        let Some(file) = app.get::<Files>().file(&of) else { return };
        let panel = Panel::File { path: path.clone(), line: None };
        let open = OpenPanel { thread: file.thread.clone(), panel };
        app.emit(tx, open);
    })
}

/// A small icon button for the rows above a file.
pub fn tool(id: &str, mark: Icon, label: String) -> Button {
    let button = Button::icon(mark, label.clone()).key(id.to_owned());
    button.size(ButtonSize::Compact).tooltip(label)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_become_crumbs() {
        let labels = |path, project| {
            crumbs(path, project).into_iter().map(|(a, b)| format!("{a}={b}")).collect::<Vec<_>>()
        };
        assert_eq!(labels("src/a.rs", Some("app")), ["app=", "src=src", "a.rs=src/a.rs"]);
        assert_eq!(labels("/etc/hosts", None), ["/=/", "etc=/etc", "hosts=/etc/hosts"]);
    }

    #[test]
    fn folders_come_first_and_numbers_count() {
        let entry =
            |path: &str, kind: &str| Entry { path: path.into(), kind: kind.into(), ignored: false };
        let entries = vec![
            entry("src/b10.rs", "file"),
            entry("src/B2.rs", "file"),
            entry("src/z", "directory"),
            entry("src/z/inner.rs", "file"),
            entry("srcs/other.rs", "file"),
        ];
        let names: Vec<_> =
            children(entries, "src").iter().map(|it| it.name().to_owned()).collect();
        assert_eq!(names, ["z", "B2.rs", "b10.rs"]);
    }
}

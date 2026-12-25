//! The palette's panel: the field, the list and the keys that work in it.

use std::borrow::Cow;

use rune::{Align, Cx, El, GrowthSpec, ScrollSpec, Transition, Tx, col, el, row, text, text_input};
use rune_kit::headless;
use t3_core::{App, motion};
use t3_prefs::{server, t};
use t3_ui::{Button, ButtonSize, Icon, font, icon, keycaps, text_button};

use crate::add_project;
use crate::content::{self, Toggle};
use crate::state::{FIELD, LIST, Page, Purpose, back, close, edited, palette, palette_mut};
use crate::{browse, keys, pages, row_view};

const WIDTH: f32 = 576.0;
const HEIGHT: f32 = 440.0;
const GUTTER: f32 = 16.0;

pub fn view(app: &App, cx: &mut Cx<App>) -> El {
    if palette(app).open {
        let (width, height) = cx.window_size();
        dialog(app, width, height);
    }
    el()
}

/// The panel keeps one size and place while its list changes, so nothing moves under the pointer.
fn dialog(app: &App, width: f32, height: f32) {
    let c = &app.colors;
    let tall = HEIGHT.min(height * 0.8);
    let top = (height * 0.25).min(height * 0.9 - tall).max(height * 0.1);
    let page = palette(app).page();
    let panel = col()
        .key("palette-panel")
        .w(WIDTH.min(width - 2.0 * GUTTER))
        .h(tall)
        .radius(16.0)
        .clip_rounded(16.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .child(header(app))
        .children(note(app))
        .child(match page {
            Page::Repository(..) => empty(app),
            _ if palette(app).rows.is_empty() => empty(app),
            _ => list(app),
        })
        .child(footer(app))
        .on_mount(|_: &mut App, _: &mut Tx| {});
    let dialog = headless::Dialog::new("palette")
        .open(true)
        .label(t(app, "Command palette", &[]))
        .role("dialog")
        .click_outside(true)
        .scrim(
            el().fill(app.kit.c.scrim).transition(Transition::opacity().springs(motion::OVERLAY)),
        )
        .layer_box(
            col().w_full().h_full().pt(top).items_center().transition(motion::popup(0.5, 0.3)),
        )
        .content(panel)
        .on_close_tx(|app: &mut App, tx: &mut Tx| close(app, tx));
    app.popups(|layer| dialog.build(layer));
}

fn header(app: &App) -> El {
    let c = &app.colors;
    let state = palette(app);
    let lead = if state.has_parent() {
        let button = Button::icon(Icon::ArrowLeft, t(app, "Back", &[]))
            .key("back")
            .size(ButtonSize::Compact)
            .ghost()
            .on_press(back)
            .build(app);
        row().key("lead").size(24.0, 24.0).center().child(button)
    } else {
        let mark = icon(pages::icon(state.page()), 16.0).color(c.text_muted);
        row().key("lead").size(24.0, 24.0).center().child(mark)
    };
    let field = text_input(&state.input, font::BODY)
        .color(c.text)
        .key(FIELD)
        .label(pages::placeholder(app))
        .placeholder(pages::placeholder(app), c.text_faint)
        .caret_color(c.text)
        .single_line()
        .on_edit(|app: &mut App| &mut palette_mut(app).input)
        .on_input_change(edited)
        .autofocus()
        .min_w(0.0)
        .grow(1.0)
        .shrink();
    row()
        .key("header")
        .w_full()
        .h(48.0)
        .px(12.0)
        .gap(6.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(lead)
        .child(field)
        .children(accessory(app))
}

fn accessory(app: &App) -> Option<El> {
    let state = palette(app);
    let typed = state.typed().trim();
    let t = |text| t(app, text, &[]);
    let (label, busy, ready) = match state.page() {
        Page::Content => return Some(toggles(app)),
        Page::NewProject(_) => (t("Create"), t("Creating"), !typed.is_empty()),
        Page::Repository(_, add_project::Source::Url) => {
            (t("Continue"), t("Working"), !typed.is_empty())
        }
        Page::Repository(..) => (t("Lookup"), t("Working"), !typed.is_empty()),
        Page::Folder(environment, purpose) => {
            let busy = if matches!(purpose, Purpose::Clone(_)) { "Cloning" } else { "Working" };
            let ready = browse::resolve(app, environment, typed).is_ok();
            (add_project::folder_label(app, environment, purpose), t(busy), ready)
        }
        _ => return None,
    };
    let keys = if state.at.is_some() { "mod+enter" } else { "enter" };
    let label = if state.working { busy } else { label };
    let button = Button::new(label)
        .key("submit")
        .size(ButtonSize::Compact)
        .disabled(!ready)
        .busy(state.working)
        .trail_el(keycaps(app, keys))
        .on_press(keys::submit);
    Some(button.build(app))
}

fn toggles(app: &App) -> El {
    let on = &palette(app).content;
    let toggle = |toggle, mark: &str, key: &str, label| {
        let ink = if on.is_on(toggle) { app.colors.text } else { app.colors.text_muted };
        let mut mark = text(mark).font(font::SMALL_MEDIUM).color(ink);
        if toggle == Toggle::Word {
            mark = row().border_sides([0.0, 0.0, 1.0, 0.0], ink).child(mark);
        }
        Button::icon(Icon::Search, t(app, label, &[]))
            .lead_el(mark)
            .key(key)
            .size(ButtonSize::Compact)
            .ghost()
            .pressed(on.is_on(toggle))
            .tooltip(t(app, label, &[]))
            .on_press(move |app, tx| content::toggle(app, tx, toggle))
            .build(app)
    };
    row()
        .key("toggles")
        .gap(2.0)
        .child(toggle(Toggle::Case, "Aa", "case", "Match case"))
        .child(toggle(Toggle::Word, "ab", "word", "Match whole word"))
        .child(toggle(Toggle::Regex, ".*", "regex", "Use regular expression"))
}

/// One line about what will happen, or what was found.
fn note(app: &App) -> Option<El> {
    let line = match palette(app).page() {
        Page::NewProject(environment) => add_project::new_project_summary(app, environment),
        Page::Folder(_, Purpose::Clone(clone)) => {
            Some(clone.repository.clone().unwrap_or_else(|| clone.remote.clone()))
        }
        Page::Content => content::status(app),
        _ => None,
    }?;
    let line = text(line).font(font::SMALL).color(app.colors.text_muted).truncate().shrink();
    Some(row().key("note").w_full().px(16.0).pt(10.0).pb(2.0).child(line))
}

fn list(app: &App) -> El {
    let rows = col()
        .key("rows")
        .w_full()
        .py(6.0)
        .growth(GrowthSpec::default())
        .role("listbox")
        .virtual_rows(
            palette(app).rows.len(),
            34.0,
            |app: &App, i| Cow::Borrowed(palette(app).rows.get(i).map_or("", |row| row.key())),
            row_view::row_at,
        )
        .virtual_row_heights(|app: &App, i| palette(app).rows.get(i).map(|row| row.height()));
    col()
        .key(LIST)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .shrink()
        .scroll(ScrollSpec::default())
        .scroll_margin(24.0)
        .child(rows)
}

fn empty(app: &App) -> El {
    let line = text(pages::empty(app))
        .font(font::BODY)
        .color(app.colors.text_muted)
        .align(Align::Center)
        .wrap();
    col().key("empty").w_full().grow(1.0).min_h(0.0).px(32.0).center().child(line)
}

fn footer(app: &App) -> El {
    let c = &app.colors;
    let state = palette(app);
    let t = |text| t(app, text, &[]);
    let hint = |key: &str, caps: El, label: String| {
        let label = text(label).font(font::SMALL).color(c.text_muted);
        row().key(key).gap(6.0).items_center().child(caps).child(label)
    };
    let arrows = row().gap(4.0).children([Icon::ArrowUp, Icon::ArrowDown].map(|arrow| {
        let mark = icon(arrow, 11.0).color(c.text_muted);
        row().size(18.0, 18.0).center().radius(4.0).border(1.0, c.text.alpha(0.1)).child(mark)
    }));
    let enter = match state.page() {
        Page::Files | Page::Content => t("Open file"),
        _ if state.at.is_some() => t("Select"),
        Page::NewProject(_) => t("Create"),
        Page::Repository(_, add_project::Source::Url) => t("Continue"),
        Page::Repository(..) => t("Lookup"),
        Page::Folder(environment, purpose) => add_project::folder_label(app, environment, purpose),
        _ => t("Select"),
    };
    let nested = state.has_parent();
    let escape = if nested { t("Back") } else { t("Close") };
    row()
        .key("footer")
        .w_full()
        .h(40.0)
        .px(14.0)
        .gap(14.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
        .child(hint("move", arrows, t("Navigate")))
        .child(hint("enter", keycaps(app, "enter"), enter))
        .children(
            (nested && state.typed().is_empty())
                .then(|| hint("back", keycaps(app, "backspace"), t("Back"))),
        )
        .child(hint("escape", keycaps(app, "escape"), escape))
        .child(el().grow(1.0))
        .children(trailing(app))
}

fn trailing(app: &App) -> Option<El> {
    let state = palette(app);
    match state.page() {
        Page::Root if state.searching > 0 && !state.rows.is_empty() => {
            let label = t(app, "Searching messages…", &[]);
            Some(text(label).key("searching").font(font::SMALL).color(app.colors.text_muted))
        }
        Page::Folder(environment, _) if is_here(app, environment) => {
            let files = match std::env::consts::OS {
                "macos" => "Finder",
                "windows" => "File Explorer",
                _ => "Files",
            };
            let label = t(app, "Open in {app}", &[("app", files.into())]);
            Some(text_button(app, "on-disk", label, add_project::pick_on_disk))
        }
        _ => None,
    }
}

/// Whether a machine's folders are this computer's.
fn is_here(app: &App, environment: &str) -> bool {
    let base = app.environments.get(environment).map_or("", |it| &it.http_base);
    server::primary_environment(app).is_some_and(|id| *id == *environment)
        && ["://127.0.0.1", "://localhost", "://[::1]"].iter().any(|host| base.contains(host))
}

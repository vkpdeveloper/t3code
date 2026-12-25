//! Sizes and small pieces shared by the rows and what they open to.

use rune::{Color, El, ScrollSpec, Span, TextStyle, col, row, text};
use rune_kit::ScrollBar;
use rune_kit::syntax::Highlighter;
use t3_core::intent::{OpenPanel, Panel};
use t3_core::{App, ThreadRef};
use t3_prefs::{client, t};
use t3_settings_appearance::library::syntax_theme;
use t3_store::Store;
use t3_ui::{Icon, font, icon, text_button};

use crate::{paths, state};

/// How tall a row is. Its icon starts where the prose around it does.
pub const LINE: f32 = 28.0;
pub const MARK: f32 = 16.0;
pub const GAP: f32 = 8.0;
/// Where a row's text starts, and what it opens to.
pub const INDENT: f32 = MARK + GAP;
/// The space inside a panel, left and right.
pub const PAD: f32 = 12.0;
pub const TEXT: TextStyle = TextStyle::new(13.5, 400.0).lh(22.0);
pub const TEXT_MEDIUM: TextStyle = TextStyle::new(13.5, 500.0).lh(22.0);

pub fn code_font(app: &App) -> TextStyle {
    let size = (client::settings(app).font_size_code as f32).clamp(10.0, 24.0);
    TextStyle::new(size, 400.0).lh((size * 1.55).round()).mono()
}

/// The surface under code, output and results.
pub fn panel(app: &App) -> El {
    col().w_full().radius(12.0).fill(t3_markdown::code_fill(&app.colors)).clip_rounded(12.0)
}

/// Where paths of a thread are shown from: its worktree, or its project's folder.
pub fn root(app: &App, thread: &ThreadRef) -> String {
    let store = app.get::<Store>();
    let Some(found) = store.thread(thread) else { return String::new() };
    match &found.worktree_path {
        Some(path) => path.clone(),
        None => store
            .project(&thread.environment, &found.project_id)
            .map(|project| project.workspace_root.clone())
            .unwrap_or_default(),
    }
}

/// `content` in a box that scrolls once it is taller than `most`.
pub fn scroller(app: &App, key: String, most: f32, follows: bool, content: El) -> El {
    let spec = ScrollSpec { stick_bottom: follows };
    // The scroll bar wraps what it is given, so it comes last.
    col().key(key).w_full().max_h(most).scroll(spec).child(content).scroll_bar(&app.kit)
}

/// Colours for `code`, which may be the start of a longer text.
pub fn syntax(app: &App, language: Option<&str>, code: &str) -> Vec<Span> {
    let Some(language) = language else { return Vec::new() };
    let found = Highlighter::builtin().highlight(Some(language), code);
    syntax_theme(app).spans(&found, 0)
}

/// A quiet line of explanation in place of output.
pub fn aside(app: &App, words: &str) -> El {
    note(app, words, app.colors.text_faint)
}

pub fn note(app: &App, words: &str, color: Color) -> El {
    let _ = app;
    text(words).font(font::SMALL).color(color).wrap().shrink().selectable(true)
}

pub fn show_more(app: &App, key: &str) -> El {
    let target = key.to_owned();
    let label = t(app, "Show more", &[]);
    row().w_full().px(PAD).pt(4.0).pb(10.0).child(text_button(
        app,
        format!("{key}-more"),
        label,
        move |app, tx| state::show_more(app, tx, &target),
    ))
}

/// A file's name after its quiet folder. Pressing it opens the file beside the chat.
pub fn file_link(
    app: &App,
    thread: &ThreadRef,
    root: &str,
    key: String,
    path: &str,
    line: Option<u32>,
) -> El {
    let c = &app.colors;
    let shown = paths::shown(path, root);
    let (folder, _) = paths::split_name(&shown);
    let spans = vec![
        Span::new(0, folder.len()).color(c.text_muted),
        Span::new(folder.len(), shown.len()).color(c.text),
    ];
    let target = paths::relative(path, root).unwrap_or(path).to_owned();
    let thread = thread.clone();
    row()
        .key(key)
        .gap(6.0)
        .items_center()
        .shrink()
        .min_w(0.0)
        .radius(4.0)
        .role("button")
        .label(shown.clone())
        .help(t(app, "Open file", &[]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .cursor(rune::Cursor::Pointer)
        .hover_group()
        .on_press(move |app: &mut App, tx: &mut rune::Tx| {
            let panel = Panel::File { path: target.clone(), line };
            app.emit(tx, OpenPanel { thread: thread.clone(), panel });
        })
        .child(t3_ui::file_icon(path, 14.0))
        .child(rune::rich(shown, spans).font(font::SMALL).truncate().shrink())
        .child(icon(Icon::ChevronRight, 11.0).color(c.text_faint).group_opacity(0.0, 1.0))
}

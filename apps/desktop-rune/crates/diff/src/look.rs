//! Diff colours and labels shared by every place that draws a patch.

use std::sync::atomic::{AtomicU32, Ordering};

use rune::{Color, El, TextStyle, row, text};
use rune_kit::diff::{DiffLabel, DiffLook, DiffState, DiffView, FileStatus, FoldRow, LineKind};
use t3_core::App;
use t3_prefs::client::{self, DiffColorScheme};
use t3_settings_appearance::library::syntax_theme;
use t3_ui::font;

pub const HEADER_HEIGHT: f32 = 36.0;

/// The hues that mean added and removed, following the person's "Diff colors" setting.
#[derive(Clone, Copy, Debug, PartialEq, Hash)]
pub struct ChangeColors {
    pub added: Color,
    pub removed: Color,
}

pub fn change_colors(app: &App) -> ChangeColors {
    match client::settings(app).diff_color_scheme {
        DiffColorScheme::RedGreen => {
            ChangeColors { added: app.colors.added, removed: app.colors.removed }
        }
        DiffColorScheme::BlueOrange => ChangeColors {
            added: Color::srgb_u8(0x51, 0xa2, 0xff),
            removed: Color::srgb_u8(0xff, 0x89, 0x04),
        },
    }
}

/// `+12 −3`, with a side left out when it is zero.
pub fn stat(app: &App, added: usize, removed: usize) -> El {
    let hues = change_colors(app);
    let side = |sign: &str, n: usize, color: Color| {
        (n > 0).then(|| text(format!("{sign}{n}")).font(font::SMALL).color(color))
    };
    row().gap(6.0).items_center().children(side("+", added, hues.added)).children(side(
        "\u{2212}",
        removed,
        hues.removed,
    ))
}

pub fn code_font(app: &App) -> TextStyle {
    let size = (client::settings(app).font_size_code as f32).clamp(10.0, 24.0);
    TextStyle::new(size, 400.0).lh((size * 1.55).round()).mono()
}

pub fn look(app: &App) -> DiffLook {
    let c = &app.colors;
    let ChangeColors { added, removed } = change_colors(app);
    DiffLook::from_kit(&app.kit)
        .bg(c.canvas)
        .text(c.text_prose)
        .muted(c.text_muted)
        .faint(c.text_faint)
        .border(c.hairline)
        .header(c.surface)
        .hover(c.text.alpha(0.05))
        .added(added.alpha(0.06), added.alpha(0.1), added.alpha(0.24))
        .added_bar(added)
        .added_count(added)
        .removed(removed.alpha(0.07), removed.alpha(0.12), removed.alpha(0.28))
        .removed_bar(removed)
        .removed_count(removed)
        .gap(c.surface)
        .separator(c.canvas)
        .empty(c.surface)
        .selected(c.focus.alpha(0.14), c.focus.alpha(0.24))
        .selection(c.selection)
        .accent(c.accent, c.text)
        .code_font(code_font(app))
}

/// Tells the rows of one diff from those of every other. Rune keeps drawn rows by line number and
/// a count of the diff's changes, so without this a diff can show lines of another one.
#[derive(Clone, Copy)]
pub struct DiffId(u32);

impl Default for DiffId {
    fn default() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl DiffId {
    /// The usual look, with the id in a colour only Rune's own file headers use.
    pub fn look(self, app: &App) -> DiffLook {
        look(app).added_count(Color { r: self.0 as f32, ..Color::default() })
    }
}

/// rune-kit's diff in the app's colours, type and language. `get` and `get_mut` reach the
/// [`DiffState`] the caller keeps in its own state.
pub fn view(
    app: &App,
    get: impl Fn(&App) -> &DiffState + 'static,
    get_mut: impl Fn(&mut App) -> &mut DiffState + 'static,
) -> DiffView<App> {
    let tr = t3_prefs::tr(app);
    DiffView::new(get, get_mut)
        .look(look(app))
        .syntax_theme(syntax_theme(app))
        .fold_row(FoldRow::LineInfo)
        .header_height(HEADER_HEIGHT)
        .scroll_bar(true)
        .focusable(true)
        .labels(move |label| {
            let count = |one: &str, many: &str, n: u32| {
                Some(tr.t(if n == 1 { one } else { many }, &[("count", n.into())]))
            };
            match label {
                DiffLabel::UnmodifiedLines(n) | DiffLabel::UnchangedLines(n) => {
                    count("{count} unmodified line", "{count} unmodified lines", n)
                }
                DiffLabel::ExpandFile => Some(tr.t("Expand diff", &[])),
                DiffLabel::CollapseFile => Some(tr.t("Collapse diff", &[])),
                DiffLabel::CommentLine => Some(tr.t("Add comment", &[])),
                DiffLabel::BinaryFile => Some(tr.t("Binary file not shown", &[])),
                DiffLabel::NoChanges => Some(tr.t("No changes", &[])),
                _ => None,
            }
        })
}

/// The change letter a file list shows, and its colour.
pub fn status_mark(app: &App, status: FileStatus) -> (&'static str, Color) {
    let hues = change_colors(app);
    match status {
        FileStatus::Added => ("A", hues.added),
        FileStatus::Deleted => ("D", hues.removed),
        FileStatus::Renamed | FileStatus::Copied => ("R", app.colors.link),
        _ => ("M", app.colors.text_faint),
    }
}

pub(crate) fn line_tint(hues: ChangeColors, kind: LineKind) -> Option<Color> {
    match kind {
        LineKind::Added => Some(hues.added),
        LineKind::Removed => Some(hues.removed),
        _ => None,
    }
}

/// A path with its folder dimmed. The name always stays; the folder gives way first.
pub fn path_label(app: &App, path: &str) -> El {
    let (folder, name) = path.rsplit_once('/').map_or(("", path), |(f, n)| (f, n));
    let folder = (!folder.is_empty()).then(|| {
        text(format!("{folder}/"))
            .font(font::SMALL)
            .color(app.colors.text_faint)
            .truncate_head()
            .min_w(0.0)
            .shrink_by(1000.0)
    });
    row()
        .min_w(0.0)
        .shrink()
        .items_center()
        .children(folder)
        .child(text(name).font(font::SMALL_MEDIUM).color(app.colors.text).truncate())
}

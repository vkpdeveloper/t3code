//! The row standing for unchanged lines a diff leaves out: how many, and ways to open them.

use std::rc::Rc;

use rune::{El, Tx, el, row, text};
use rune_kit::diff::{DiffState, DiffView, EXPAND_STEP, Expand};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{Icon, font, icon};

use crate::head::spring_under;

/// The height rune-kit keeps for this row before it is drawn.
const HEIGHT: f32 = 32.0;
/// Where rune-kit starts a line of code, from the end of the line numbers.
const CODE_START: f32 = 12.0;

type FileText = Rc<dyn Fn(&mut App, usize, &mut Tx)>;

type HeaderKey = Rc<dyn Fn(&App, usize) -> String>;

/// How a gap reaches the diff it is in.
#[derive(Clone)]
pub struct Opener {
    pub get: Rc<dyn Fn(&App) -> &DiffState>,
    pub get_mut: Rc<dyn Fn(&mut App) -> &mut DiffState>,
    /// Reads the whole text of a file, which the lines come from.
    pub fetch: FileText,
    /// The key of a file's header.
    pub head: HeaderKey,
}

impl Opener {
    fn open(&self, app: &mut App, tx: &mut Tx, file: usize, gap: usize, how: Option<Expand>) {
        let state = (self.get_mut)(app);
        let must_read = match how {
            Some(_) if tx.mods().shift => state.request_expand(file, gap, Expand::All),
            Some(how) => state.request_expand(file, gap, how),
            None => state.request_expand_around(file, gap),
        };
        if must_read {
            (self.fetch)(app, file, tx);
        }
        spring_under(tx, (self.head)(app, file));
    }
}

/// Draws the unchanged lines before hunk `gap` of `file`, for `DiffView::decorate_row`.
pub fn gap(app: &App, file: usize, gap: usize, opener: &Opener) -> El {
    let c = &app.colors;
    let state = (opener.get)(app);
    let hunks = &state.files()[file].hunks;
    let hidden = state.hidden(file, gap).unwrap_or(0);
    let step = hidden.min(EXPAND_STEP);
    let above = (Expand::Up, Icon::ChevronUp, "Show {count} more lines above", step);
    let below = (Expand::Down, Icon::ChevronDown, "Show {count} more lines below", step);
    let steps = match gap {
        _ if hidden == 0 => vec![],
        0 => vec![above],
        _ if gap == hunks.len() => vec![below],
        _ if hidden <= EXPAND_STEP => {
            vec![(Expand::All, Icon::ChevronsUpDown, "Show {count} hidden lines", hidden)]
        }
        _ => vec![below, above],
    };
    let buttons = steps.into_iter().map(|(how, mark, label, count)| {
        let opener = opener.clone();
        el().key(label)
            .grow(1.0)
            .h_full()
            .center()
            .radius(6.0)
            .hover_group()
            .hover_fill(c.hover())
            .role("button")
            .label(t(app, label, &[("count", count.into())]))
            .on_press(move |app: &mut App, tx: &mut Tx| opener.open(app, tx, file, gap, Some(how)))
            .child(icon(mark, 14.0).color(c.text_faint).group_color(c.text))
    });
    let (get, get_mut) = (opener.get.clone(), opener.get_mut.clone());
    // Given no look, it measures with the width of a digit in the diff being drawn.
    let gutter = DiffView::new(move |app: &App| get(app), move |app: &mut App| get_mut(app))
        .annotation_gutter_w(state, file);
    let words = if hidden == 1 { "{count} unmodified line" } else { "{count} unmodified lines" };
    let words = t(app, words, &[("count", hidden.into())]);
    let around = opener.clone();
    // The function the next lines are in, when the patch names one.
    let section = hunks.get(gap).map(|hunk| hunk.section.trim()).filter(|name| !name.is_empty());
    let words = row()
        .key("words")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .pl(CODE_START)
        .pr(12.0)
        .gap(12.0)
        .items_center()
        .hover_group()
        .role("button")
        .label(words.clone())
        .on_press(move |app: &mut App, tx: &mut Tx| around.open(app, tx, file, gap, None))
        .child(text(words).font(font::SMALL).color(c.text_muted).group_color(c.text).nowrap())
        .children(section.map(|name| {
            text(name.to_owned()).font(font::MONO).color(c.text_faint).truncate().min_w(0.0)
        }));
    let line = row()
        .w_full()
        .h(HEIGHT)
        .child(row().w(gutter).h_full().px(3.0).py(4.0).gap(2.0).children(buttons))
        .child(words);
    row().w_full().h(HEIGHT).fill(c.surface).child(DiffView::<App>::sticky_annotation(state, line))
}

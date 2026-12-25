//! The page: colour scheme, themes, then the interface and typography settings.

use std::collections::{HashMap, HashSet};

use rune::{Cursor, Cx, El, Tx, col, el, row, text};
use t3_core::{App, Slot, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, section_label};

use crate::editor::{self, Session};
use crate::library::{self, Mode};
use crate::theme::{self, Appearance};
use crate::{cards, fonts, import, interface, preview, removal, typography};

/// Passing state of the page.
#[derive(Default)]
pub(crate) struct Page {
    /// The collection whose variants are fanned out, and for which appearance.
    pub fan: Option<(String, Appearance)>,
    /// The variant a collection's card shows, once one was picked on it.
    pub variants: HashMap<String, usize>,
    pub removal: removal::Removal,
    /// Advanced groups the person opened.
    pub unfolded: HashSet<&'static str>,
    /// Whether the panel animation preview shows its panels closed.
    pub panels_closed: bool,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Page::default());
    app.fill(Slot::Settings("appearance"), view);
    app.command("appearance.cycle", |app, tx| {
        let next = match library::mode(app) {
            Mode::System => Mode::Light,
            Mode::Light => Mode::Dark,
            Mode::Dark => Mode::System,
        };
        library::set_mode(app, tx, next);
    });
}

fn view(app: &App, cx: &mut Cx<App>) -> El {
    let width = cx.layout_with("appearance-themes", |[_, _, width, _]| width).unwrap_or(856.0);
    removal::dialog(app);
    import::dialog(app);
    let schemes =
        col().w_full().gap(8.0).child(section_label(app, &t(app, "Color scheme", &[])).px(16.0));
    let themes = col()
        .key("appearance-themes")
        .w_full()
        .gap(8.0)
        .child(themes_header(app))
        .child(cards::grid(app, width));
    col()
        .w_full()
        .gap(24.0)
        .child(
            col()
                .key("appearance")
                .w_full()
                .gap(24.0)
                .child(schemes.child(tiles(app)))
                .child(themes),
        )
        .child(interface::section(app))
        .child(typography::section(app))
        .on_layout_tx(|app: &mut App, _, _| fonts::look_up(app))
}

/// The colours one appearance of the chosen theme has.
fn owner_colors(app: &App, appearance: Appearance) -> crate::roles::Palette {
    let owner = library::owner(app, appearance).and_then(|id| library::find(app, &id));
    let colors = owner.as_ref().and_then(|theme| theme.colors_for(appearance));
    colors.unwrap_or_else(|| theme::stock(appearance)).clone()
}

fn tiles(app: &App) -> El {
    let c = &app.colors;
    let active = library::mode(app);
    let tile = |mode: Mode, says: &str| {
        let on = mode == active;
        let picture = match mode {
            Mode::System => preview::split_window(
                &owner_colors(app, Appearance::Light),
                &owner_colors(app, Appearance::Dark),
            ),
            Mode::Light => preview::window(&owner_colors(app, Appearance::Light)),
            Mode::Dark => preview::window(&owner_colors(app, Appearance::Dark)),
        };
        let picture = el()
            .w_full()
            .h(140.0)
            .radius(8.0)
            .clip_rounded(8.0)
            .border(1.0, c.border)
            .child(picture);
        let word = text(cards::mode_word(app, mode)).font(font::SMALL_MEDIUM);
        col()
            .key(format!("color-scheme-{mode:?}"))
            .padding(8.0)
            .gap(6.0)
            .items_center()
            .radius(12.0)
            .fill(if on { c.accent.alpha(0.1) } else { c.accent.alpha(0.0) })
            .border(2.0, if on { c.focus } else { c.focus.alpha(0.0) })
            .hover(if on { c.accent.alpha(0.1) } else { c.row_hover })
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(on)
            .label(t(app, says, &[]))
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 1.0, c.focus)
            .child(picture)
            .child(word.color(if on { c.text } else { c.text_muted }))
            .on_press(move |app: &mut App, tx: &mut Tx| {
                tx.motion(motion::CONTROL);
                library::set_mode(app, tx, mode);
            })
    };
    el().w_full()
        .equal_columns(3)
        .gap(12.0)
        .role("radiogroup")
        .label(t(app, "Appearance mode", &[]))
        .child(tile(Mode::System, "Follow the system appearance"))
        .child(tile(Mode::Light, "Use light mode"))
        .child(tile(Mode::Dark, "Use dark mode"))
}

fn themes_header(app: &App) -> El {
    let button = |label: &str, icon: Icon, key: &str| {
        Button::new(t(app, label, &[]))
            .key(key)
            .lead(icon)
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Xs)
    };
    let create = button("Create theme", Icon::Paintbrush, "create-theme").on_press(|app, tx| {
        let seed = library::owner(app, library::appearance(app));
        editor::open(app, tx, Session { seed, ..Session::default() });
    });
    row()
        .w_full()
        .pl(16.0)
        .gap(8.0)
        .items_center()
        .child(section_label(app, &t(app, "Themes", &[])))
        .child(el().grow(1.0))
        .child(create.build(app))
        .child(
            button("Add theme", Icon::Plus, "add-theme").on_press(import::open_import).build(app),
        )
}

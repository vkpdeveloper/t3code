//! The tools at the right of the bar: what runs in the folder, the next git step, then the panels.

use std::sync::Arc;

use rune::{Cx, El, Live, row};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_store::{Project, ProjectScript};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, MenuItem, Placement, icon, menu, motion};

use crate::{ToolWidths, Width, open_in, scripts, shortcut};

const OPEN: &str = "header-open-in";
const SCRIPTS: &str = "header-scripts";
const MORE: &str = "header-more";
const TOGGLE_DETAILS: &str = "threadPanel.toggle";
const TOGGLE_TERMINAL: &str = "terminal.toggle";
const TOGGLE_PANEL: &str = "rightPanel.toggle";
const DETAILS: &str = "Toggle thread details";
const TERMINAL: &str = "Toggle terminal drawer";
const PANEL: &str = "Toggle right panel";
/// The width of a compact button, of the chevron against it, and the space between two of them.
const BUTTON: f32 = 28.0;
const CHEVRON: f32 = 16.0;
const GAP: f32 = 2.0;

pub fn tools(
    app: &App,
    cx: &mut Cx<App>,
    reference: &ThreadRef,
    project: &Arc<Project>,
    width: Width,
) -> El {
    let own = scripts::model::of_project(app, &reference.environment, project);
    let control = scripts::control(app, SCRIPTS, reference, project, &own, width);
    let run = match width {
        Width::Wide => control,
        // Without its name the button is a mark, with a chevron once there is something to run.
        _ => {
            let natural = if own.is_empty() { BUTTON } else { BUTTON + CHEVRON };
            fold(app, "scripts-room", width > Width::Narrow, natural, control)
        }
    };
    let folds = width <= Width::Folded;
    // Beside the conversation, the panel's own bar has this button at the same end of the window.
    let docked = t3_right_panel::is_docked(app, cx, reference);
    let panels_width = if docked { 2.0 * BUTTON + GAP } else { 3.0 * BUTTON + 2.0 * GAP };
    let open_in = row().pl(GAP).child(open_control(app, reference));
    row()
        .key("tools")
        .gap(if width == Width::Wide { 12.0 } else { 6.0 })
        .items_center()
        .child(row().key("folder").items_center().child(run).child(fold(
            app,
            "open-in-room",
            !folds,
            GAP + BUTTON + CHEVRON,
            open_in,
        )))
        .child(t3_git_actions::control(app, cx, reference).key("git"))
        .child(
            row()
                .key("panels")
                .items_center()
                .child(fold(
                    app,
                    "panels-room",
                    !folds,
                    panels_width,
                    panels(app, reference, docked),
                ))
                .child(fold(
                    app,
                    "more-room",
                    folds,
                    BUTTON,
                    more(app, reference, project, &own, width, docked),
                )),
        )
}

/// Makes room for its content, or closes over it, while its neighbours move along.
///
/// `El::animated_width` would stay as it was: it forgets a new width when a second commit lands in
/// the same frame, as resizing the window makes happen.
fn fold(app: &App, key: &'static str, open: bool, width: f32, content: El) -> El {
    let width = if open { width } else { 0.0 };
    let mut folds = app.get::<ToolWidths>().0.borrow_mut();
    let room = folds.entry(key).or_insert_with(|| Live::new(width));
    if room.get() != width {
        room.set(width);
    }
    row()
        .key(key)
        .items_center()
        .live_width(room.smooth(motion::LAYOUT))
        .clip_x()
        .child(row().items_center().child(content.disabled(!open)))
}

/// A main button with a narrow one for its menu against it.
pub fn split(main: El, chevron: El) -> El {
    row().items_center().child(main).child(chevron)
}

pub fn chevron(app: &App, label: String) -> El {
    Button::icon(Icon::ChevronDown, label)
        .size(ButtonSize::Compact)
        .lead_el(icon(Icon::ChevronDown, 12.0).color(app.colors.text_faint))
        .build(app)
        .w(CHEVRON)
}

pub fn button(label: String, named: bool, icon: El) -> Button {
    let button = if named {
        Button::new(label).lead_el(icon)
    } else {
        // The icon given here is replaced; it only makes the button a square one.
        Button::icon(Icon::Play, label).lead_el(icon)
    };
    button.kind(ButtonKind::GhostMuted).size(ButtonSize::Compact)
}

fn open_control(app: &App, reference: &ThreadRef) -> El {
    let editors = open_in::editors(app, &reference.environment);
    let preferred = open_in::preferred(app, &editors);
    let verb = "verb, opens the project in the preferred editor";
    let label = t_in(app, verb, "Open", &[]);
    let mark = match preferred {
        Some(editor) => open_in::mark(app, editor, 14.0),
        None => t3_ui::icon(open_in::FALLBACK, 14.0).color(app.colors.text_muted),
    };
    let tip = match preferred {
        Some(editor) => t3_prefs::t!(app, "Open in {editor}", editor = editor.name(app)),
        None => t(app, "No installed editors found", &[]),
    };
    let thread = reference.clone();
    let main = button(label, false, mark)
        .key("open-in")
        .tooltip(tip)
        .shortcut(shortcut(app, "editor.openFavorite"))
        .disabled(preferred.is_none())
        .on_press(move |app, tx| open_in::open_preferred(app, tx, &thread))
        .build(app);
    let chevron = chevron(app, t(app, "Choose editor", &[]));
    split(
        main,
        menu(app, OPEN, chevron, |menu| {
            open_in::fill(app, menu.placement(Placement::BottomEnd), reference, false)
        }),
    )
}

/// The panels and editors in one menu, where their buttons do not fit. In the narrowest bar it has
/// the scripts too.
fn more(
    app: &App,
    reference: &ThreadRef,
    project: &Arc<Project>,
    own: &[ProjectScript],
    width: Width,
    docked: bool,
) -> El {
    let button = Button::icon(Icon::Ellipsis, t(app, "More thread actions", &[]))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .build(app);
    let toggle = |icon: Icon, label: &str, command: &'static str, on: bool| {
        MenuItem::new(t(app, label, &[]))
            .icon(icon)
            .shortcut(shortcut(app, command))
            .checked(on)
            .on_select(move |app, tx| {
                app.run_command(command, tx);
            })
    };
    menu(app, MORE, button, |menu| {
        let details = t3_thread_details::is_open(app, reference);
        let panel = t3_right_panel::is_open(app, reference);
        let menu = menu
            .placement(Placement::BottomEnd)
            .item(toggle(Icon::SquareMenu, DETAILS, TOGGLE_DETAILS, details))
            .item(toggle(Icon::PanelBottom, TERMINAL, TOGGLE_TERMINAL, t3_terminal::is_open(app)))
            .maybe((!docked).then(|| toggle(Icon::PanelRight, PANEL, TOGGLE_PANEL, panel)))
            .separator();
        let menu = match width {
            Width::Narrow => scripts::fill(app, menu, reference, project, own).separator(),
            _ => menu,
        };
        open_in::fill(app, menu, reference, true)
    })
}

/// Shows and hides the thread's details, which float below the button.
pub fn details(app: &App, reference: &ThreadRef) -> El {
    let thread = reference.clone();
    Button::icon(Icon::SquareMenu, t(app, DETAILS, &[]))
        .key(TOGGLE_DETAILS)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .shortcut(shortcut(app, TOGGLE_DETAILS))
        .pressed(t3_thread_details::is_open(app, reference))
        .on_press(move |app, tx| t3_thread_details::toggle(app, tx, &thread))
        .build(app)
}

fn panels(app: &App, reference: &ThreadRef, docked: bool) -> El {
    let toggle = |icon: Icon, label: &str, command: &'static str, on: bool| {
        Button::icon(icon, t(app, label, &[]))
            .key(command)
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Compact)
            .shortcut(shortcut(app, command))
            .pressed(on)
            .on_press(move |app, tx| {
                app.run_command(command, tx);
            })
            .build(app)
    };
    let open = t3_right_panel::is_open(app, reference);
    row()
        .gap(GAP)
        .child(details(app, reference))
        .child(toggle(Icon::PanelBottom, TERMINAL, TOGGLE_TERMINAL, t3_terminal::is_open(app)))
        .children((!docked).then(|| toggle(Icon::PanelRight, PANEL, TOGGLE_PANEL, open)))
}

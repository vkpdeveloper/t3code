//! The tools at the right of the bar. They stay dim until the pointer or the keyboard is on it.

use std::sync::Arc;

use rune::{Cx, El, row};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, t_in};
use t3_store::{Project, ProjectScript};
use t3_thread_details::POPUP as DETAILS;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, Placement, Popover, menu, vertical_separator};

use crate::{BAR, Width, open_in, scripts, shortcut};

const OPEN: &str = "header-open-in";
const SCRIPTS: &str = "header-scripts";
const MORE: &str = "header-more";
const TOGGLE_DETAILS: &str = "threadPanel.toggle";
const REST: f32 = 0.6;

pub fn tools(
    app: &App,
    cx: &mut Cx<App>,
    reference: &ThreadRef,
    project: &Arc<Project>,
    width: Width,
) -> El {
    let own = scripts::model::of_project(app, &reference.environment, project);
    let busy = [DETAILS, OPEN, SCRIPTS, MORE].iter().any(|key| t3_ui::is_open(app, key));
    let folder = if width == Width::Narrow {
        vec![more(app, reference, project, &own)]
    } else {
        vec![
            scripts::control(app, SCRIPTS, reference, project, &own, width),
            open_control(app, reference, width),
        ]
    };
    row()
        .key("tools")
        .gap(if width == Width::Wide { 6.0 } else { 2.0 })
        .items_center()
        .group_opacity(if busy { 1.0 } else { REST }, 1.0)
        .group_focus_within(BAR)
        .children(folder)
        .child(t3_git_actions::control(app, cx, reference))
        .child(row().px(4.0).child(vertical_separator(app, 16.0)))
        .child(panels(app, cx, reference))
}

/// A main button with a narrow one for its menu against it.
pub fn split(main: El, chevron: El) -> El {
    row().items_center().child(main).child(chevron)
}

pub fn chevron(app: &App, label: String) -> El {
    Button::icon(Icon::ChevronDown, label)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .build(app)
        .w(18.0)
}

pub fn button(label: String, width: Width, icon: El) -> Button {
    let button = if width == Width::Wide {
        Button::new(label).lead_el(icon)
    } else {
        // The icon given here is replaced; it only makes the button a square one.
        Button::icon(Icon::Play, label).lead_el(icon)
    };
    button.kind(ButtonKind::GhostMuted).size(ButtonSize::Compact)
}

fn open_control(app: &App, reference: &ThreadRef, width: Width) -> El {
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
    let main = button(label, width, mark)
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

/// Scripts and editors in one menu, where their buttons do not fit.
fn more(app: &App, reference: &ThreadRef, project: &Arc<Project>, own: &[ProjectScript]) -> El {
    let button = Button::icon(Icon::Ellipsis, t(app, "More actions", &[]))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .build(app);
    menu(app, MORE, button, |menu| {
        let menu = menu.placement(Placement::BottomEnd);
        let menu = scripts::fill(app, menu, reference, project, own).separator();
        open_in::fill(app, menu, reference, true)
    })
}

/// Shows and hides the thread's details, which float below the button where there is no room to pin
/// them.
pub fn details(app: &App, cx: &mut Cx<App>, reference: &ThreadRef) -> El {
    Popover::new(DETAILS)
        .label(t(app, "Thread details", &[]))
        .placement(Placement::BottomEnd)
        .padding(0.0)
        .build_beside(app, TOGGLE_DETAILS, || t3_thread_details::card(app, cx, reference));
    let thread = reference.clone();
    Button::icon(Icon::SquareMenu, t(app, "Toggle thread details", &[]))
        .key(TOGGLE_DETAILS)
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .shortcut(shortcut(app, TOGGLE_DETAILS))
        .pressed(t3_thread_details::is_open(app, reference))
        .on_press(move |app, tx| t3_thread_details::toggle(app, tx, &thread))
        .build(app)
}

fn panels(app: &App, cx: &mut Cx<App>, reference: &ThreadRef) -> El {
    let toggle = |icon: Icon, label: &str, command: &'static str| {
        Button::icon(icon, t(app, label, &[]))
            .key(command)
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Compact)
            .shortcut(shortcut(app, command))
    };
    let run = |button: Button, command: &'static str| {
        button
            .on_press(move |app, tx| {
                app.run_command(command, tx);
            })
            .build(app)
    };
    let terminal = toggle(Icon::PanelBottom, "Toggle terminal drawer", "terminal.toggle");
    let panel = toggle(Icon::PanelRight, "Toggle right panel", "rightPanel.toggle");
    row()
        .gap(2.0)
        .child(details(app, cx, reference))
        .child(run(terminal, "terminal.toggle"))
        .child(run(panel, "rightPanel.toggle"))
}

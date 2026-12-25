//! What can be opened in the panel: the menu behind the plus, and the list an empty panel shows.

use rune::{El, Key, KeyEvent, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{keys, t};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, MenuItem, font, icon};

use crate::state::{Surface, Tabs};
use crate::{Shown, current, show, subagents, tabs};

pub const LAUNCHER: &str = "right-panel-launcher";
const MENU: &str = "panel-add";

struct Action {
    letter: char,
    icon: Icon,
    label: String,
    /// What it opens, or why it cannot.
    opens: Result<Surface, String>,
}

fn actions(app: &App, thread: &ThreadRef) -> Vec<Action> {
    let store = app.get::<Store>();
    let row = store.thread(thread);
    let in_project = tabs::has_project(app, thread);
    let pull = row.and_then(|row| {
        let own = row.linked_pull_request.as_ref().or(row.branch_pull_request.as_ref());
        let link = || row.shown_pull_requests().next().map(|link| &link.url);
        own.map(|own| &own.url).or_else(link).cloned()
    });
    let has_links =
        row.is_some_and(|row| row.shown_pull_requests().next().is_some() || !row.issues.is_empty());
    let has_agents = !subagents::is_empty(app, thread);
    let environment = thread.environment.to_string();
    let action = |letter, icon, label, opens: Option<Surface>, blocked: &str| Action {
        letter,
        icon,
        label: t(app, label, &[]),
        opens: opens.ok_or_else(|| t(app, blocked, &[])),
    };
    let needs = |met: bool, surface| met.then_some(surface);
    vec![
        action('B', Icon::Globe, "Browser", Some(Surface::Browser), ""),
        action(
            'T',
            Icon::SquareTerminal,
            "Terminal",
            needs(in_project, Surface::Terminal),
            "Terminal surfaces are only available from a project thread.",
        ),
        action(
            'F',
            Icon::Files,
            "Files",
            needs(in_project, Surface::Files),
            "Files are only available when a project is open.",
        ),
        action(
            'D',
            Icon::FileDiff,
            "Diff",
            needs(in_project, Surface::Diff),
            "Diff is only available for server threads in Git repositories.",
        ),
        action(
            'P',
            Icon::GitPullRequestArrow,
            "Pull request",
            pull.map(|url| Surface::PullRequest { environment, url }),
            "This thread's branch has no pull request yet.",
        ),
        action(
            'L',
            Icon::Link2,
            "Linked items",
            needs(has_links, Surface::LinkedItems),
            "This thread has no linked items.",
        ),
        action('M', Icon::Smartphone, "Device", Some(Surface::Device), ""),
        action(
            'A',
            Icon::Bot,
            "Subagents",
            needs(has_agents, Surface::Subagents),
            "This thread has no subagents yet.",
        ),
    ]
}

pub fn menu_button(app: &App, thread: &ThreadRef) -> El {
    let button = Button::icon(Icon::Plus, t(app, "Add panel surface", &[]))
        .key("panel-add-button")
        .size(ButtonSize::Xs);
    let button = match keys::label(app, "rightPanel.new") {
        Some(keys) => button.shortcut(keys),
        None => button,
    };
    t3_ui::menu(app, MENU, button.build(app), |menu| {
        menu.items(actions(app, thread).into_iter().map(|action| {
            let item = MenuItem::new(action.label).icon(action.icon);
            match action.opens {
                Ok(surface) => {
                    let thread = thread.clone();
                    item.on_select(move |app, tx| show(app, tx, &thread, surface.clone()))
                }
                Err(reason) => item.disabled_because(reason),
            }
        }))
    })
}

/// The empty panel is the menu already, so it only needs the keyboard.
pub fn open_menu(app: &mut App, tx: &mut Tx) {
    let empty = current(app)
        .and_then(|thread| crate::tabs(app, &thread))
        .is_none_or(|tabs: &Tabs| tabs.active().is_none());
    if empty { tx.focus(LAUNCHER, true) } else { t3_ui::open(app, tx, MENU) }
}

pub fn launcher(app: &App, thread: &ThreadRef) -> El {
    let c = &app.colors;
    let actions = actions(app, thread);
    let highlight = app.get::<Shown>().highlight;
    let rows = actions.iter().enumerate().map(|(index, action)| {
        let can = action.opens.is_ok();
        let line = row()
            .key(format!("panel-open-{}", action.letter))
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(10.0)
            .items_center()
            .radius(6.0)
            .role("button")
            .label(action.label.clone())
            .child(icon(action.icon, 16.0).color(c.text_muted))
            .child(
                text(action.label.clone())
                    .font(font::ROW)
                    .color(c.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            );
        let line = if index == highlight && can {
            line.child(el().w(0.0)).fill(c.row_highlight)
        } else {
            line
        };
        match &action.opens {
            Ok(surface) => {
                let (thread, surface) = (thread.clone(), surface.clone());
                line.child(t3_ui::keycaps(app, &action.letter.to_lowercase().to_string()))
                    .hover_fill(c.row_hover)
                    .on_press(move |app: &mut App, tx: &mut Tx| {
                        show(app, tx, &thread, surface.clone());
                    })
            }
            Err(reason) => line.opacity(0.5).aria_disabled(true).help(reason.clone()),
        }
    });
    let list = col()
        .key(LAUNCHER)
        .w_full()
        .max_w(320.0)
        .gap(2.0)
        .focusable(true)
        .focus_ring(0.0, 0.0, c.focus)
        .role("menu")
        .label(t(app, "Open a surface", &[]))
        .on_key(on_key)
        .children(rows);
    col()
        .w_full()
        .h_full()
        .center()
        .padding(16.0)
        .gap(12.0)
        .child(text(t(app, "Open a surface", &[])).font(font::HEADING).color(c.text))
        .child(list)
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(thread) = current(app) else { return false };
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    let actions = actions(app, &thread);
    let highlight = app.get::<Shown>().highlight.min(actions.len() - 1);
    let step = |by: usize| {
        let mut at = highlight;
        loop {
            at = (at + by) % actions.len();
            if at == highlight || actions[at].opens.is_ok() {
                return at;
            }
        }
    };
    let opens = match &event.key {
        Key::Down | Key::Up => {
            let by = if event.key == Key::Down { 1 } else { actions.len() - 1 };
            app.get_mut::<Shown>().highlight = step(by);
            tx.animated();
            return true;
        }
        Key::Enter => actions.get(highlight),
        Key::Text(typed) => {
            actions.iter().find(|action| typed.eq_ignore_ascii_case(&action.letter.to_string()))
        }
        _ => None,
    };
    let Some(Ok(surface)) = opens.map(|action| &action.opens) else { return false };
    show(app, tx, &thread, surface.clone());
    true
}

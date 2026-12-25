//! What can be opened in the panel: the menu behind the plus, and the list an empty panel shows.

use rune::{El, Key, KeyEvent, Tx, col, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{keys, t};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, MenuItem, font, icon, motion};

use crate::state::{Surface, Tabs};
use crate::{Shown, current, show, subagents, tabs};

pub const LAUNCHER: &str = "right-panel-launcher";
const MENU: &str = "panel-add";

struct Action {
    letter: char,
    icon: Icon,
    label: String,
    opens: Surface,
}

/// What there is to open for this thread right now.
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
    let files = t3_branch::project_folder(app, thread).map(|_| Surface::Files);
    let pull = pull.map(|url| Surface::PullRequest { environment, url });
    let all = [
        ('B', Icon::Globe, "Browser", Some(Surface::Browser)),
        ('T', Icon::SquareTerminal, "Terminal", in_project.then_some(Surface::Terminal)),
        ('F', Icon::Files, "Files", files),
        ('D', Icon::FileDiff, "Diff", in_project.then_some(Surface::Diff)),
        ('P', Icon::GitPullRequestArrow, "Pull request", pull),
        ('L', Icon::Link2, "Linked items", has_links.then_some(Surface::LinkedItems)),
        ('M', Icon::Smartphone, "Device", Some(Surface::Device)),
        ('A', Icon::Bot, "Subagents", has_agents.then_some(Surface::Subagents)),
    ];
    let open = all.into_iter().filter_map(|(letter, icon, label, opens)| {
        Some(Action { letter, icon, label: t(app, label, &[]), opens: opens? })
    });
    open.collect()
}

pub fn menu_button(app: &App, thread: &ThreadRef) -> El {
    let button = Button::icon(Icon::Plus, t(app, "Open in panel", &[]))
        .key("panel-add-button")
        .size(ButtonSize::Xs);
    let button = match keys::label(app, "rightPanel.new") {
        Some(keys) => button.shortcut(keys),
        None => button,
    };
    t3_ui::menu(app, MENU, button.build(app), |menu| {
        menu.items(actions(app, thread).into_iter().map(|action| {
            let (thread, surface) = (thread.clone(), action.opens);
            MenuItem::new(action.label)
                .icon(action.icon)
                .on_select(move |app, tx| show(app, tx, &thread, surface.clone()))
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
    let highlight = app.get::<Shown>().highlight.min(actions.len() - 1);
    let rows = actions.into_iter().enumerate().map(|(index, action)| {
        let (thread, surface) = (thread.clone(), action.opens);
        row()
            .key(format!("panel-open-{}", action.letter))
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(10.0)
            .items_center()
            .radius(8.0)
            .role("button")
            .label(action.label.clone())
            .children((index == highlight).then(|| motion::selection(app, LAUNCHER, 8.0)))
            .child(icon(action.icon, 16.0).color(c.text_muted).key("mark"))
            .hover_fill(c.hover())
            .on_press(move |app: &mut App, tx: &mut Tx| show(app, tx, &thread, surface.clone()))
            .child(
                text(action.label)
                    .key("title")
                    .font(font::ROW)
                    .color(c.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
    });
    let list = col()
        .key(LAUNCHER)
        .w_full()
        .max_w(320.0)
        .gap(2.0)
        .focusable(true)
        .focus_ring(0.0, 0.0, c.focus)
        .role("menu")
        .label(t(app, "Open in panel", &[]))
        .on_key(on_key)
        .children(rows);
    col()
        .w_full()
        .h_full()
        .center()
        .padding(16.0)
        .gap(12.0)
        .child(text(t(app, "Open in panel", &[])).font(font::HEADING).color(c.text))
        .child(list)
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(thread) = current(app) else { return false };
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    let actions = actions(app, &thread);
    let highlight = app.get::<Shown>().highlight.min(actions.len() - 1);
    let opens = match &event.key {
        Key::Down | Key::Up => {
            let by = if event.key == Key::Down { 1 } else { actions.len() - 1 };
            app.get_mut::<Shown>().highlight = (highlight + by) % actions.len();
            tx.animated();
            return true;
        }
        Key::Enter => actions.get(highlight),
        Key::Text(typed) => {
            actions.iter().find(|action| typed.eq_ignore_ascii_case(&action.letter.to_string()))
        }
        _ => None,
    };
    let Some(action) = opens else { return false };
    show(app, tx, &thread, action.opens.clone());
    true
}

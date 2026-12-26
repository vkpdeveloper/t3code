//! What can be opened in the panel: the menu behind the plus, and the list an empty panel shows.

use rune::{El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{client, keys, t};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, MenuItem, Popover, font, icon, keycaps, motion};

use crate::state::{Surface, Tabs};
use crate::{Shown, current, show, subagents, tabs};

pub const LAUNCHER: &str = "right-panel-launcher";
const MENU: &str = "panel-add";

struct Action {
    letter: char,
    icon: Icon,
    label: String,
    opens: Option<Surface>,
    unavailable: &'static str,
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
        ('B', Icon::Globe, "Browser", Some(Surface::Browser), ""),
        (
            'T',
            Icon::SquareTerminal,
            "Terminal",
            in_project.then_some(Surface::Terminal),
            "Available when a project is open.",
        ),
        ('F', Icon::Files, "Files", files, "Available when a project is open."),
        (
            'D',
            Icon::FileDiff,
            "Diff",
            in_project.then_some(Surface::Diff),
            "Available for Git repositories.",
        ),
        (
            'P',
            Icon::GitPullRequestArrow,
            "Pull request",
            pull,
            "No pull request on this branch yet.",
        ),
        (
            'L',
            Icon::Link2,
            "Linked items",
            has_links.then_some(Surface::LinkedItems),
            "No linked items available.",
        ),
        ('M', Icon::Smartphone, "Device", Some(Surface::Device), ""),
        (
            'A',
            Icon::Bot,
            "Subagents",
            has_agents.then_some(Surface::Subagents),
            "No subagents in this thread yet.",
        ),
    ];
    all.into_iter()
        .map(|(letter, icon, label, opens, unavailable)| Action {
            letter,
            icon,
            label: t(app, label, &[]),
            opens,
            unavailable,
        })
        .collect()
}

fn choose(app: &mut App, tx: &mut Tx, thread: &ThreadRef, surface: Surface) {
    t3_ui::close(app, tx, MENU);
    app.get_mut::<Shown>().highlight = None;
    match surface {
        Surface::Terminal => t3_terminal::new_in_panel(app, tx, thread),
        Surface::Browser => t3_preview::start_tab(app, tx, thread, None),
        _ => {}
    }
    show(app, tx, thread, surface);
}

pub fn menu_button(app: &App, thread: &ThreadRef) -> El {
    let button = Button::icon(Icon::Plus, t(app, "Open in panel", &[]))
        .key("panel-add-button")
        .size(ButtonSize::Xs);
    let button = match keys::label(app, "rightPanel.new") {
        Some(keys) => button.shortcut(keys),
        None => button,
    };
    Popover::new(MENU).label(t(app, "Open in panel", &[])).padding(4.0).width(218.0).build(
        app,
        button.build(app),
        || list(app, thread, true),
    )
}

/// The empty panel is the menu already, so it only needs the keyboard.
pub fn open_menu(app: &mut App, tx: &mut Tx) {
    let empty = current(app)
        .and_then(|thread| crate::tabs(app, &thread))
        .is_none_or(|tabs: &Tabs| tabs.active().is_none());
    if empty { tx.focus(LAUNCHER, true) } else { t3_ui::open(app, tx, MENU) }
}

pub fn launcher(app: &App, thread: &ThreadRef) -> El {
    col().w_full().h_full().scroll(ScrollSpec::default()).child(
        col()
            .w_full()
            .grow(1.0)
            .center()
            .padding(16.0)
            .gap(12.0)
            .child(text(t(app, "Open a surface", &[])).font(font::HEADING).color(app.colors.text))
            .child(list(app, thread, false)),
    )
}

fn profiles(app: &App, thread: &ThreadRef) -> El {
    let button = Button::icon(Icon::ChevronRight, t(app, "Open browser in a profile", &[]))
        .key("choose-profile")
        .size(ButtonSize::Xs)
        .build(app);
    t3_ui::menu(app, "panel-profiles", button, |menu| {
        let built_in = [("default", "Default"), ("incognito", "Incognito")];
        let custom = client::settings(app)
            .browser_profiles
            .iter()
            .filter(|profile| !matches!(profile.id.as_str(), "default" | "incognito"))
            .map(|profile| (profile.id.as_str(), profile.name.as_str()));
        menu.items(built_in.into_iter().chain(custom).map(|(id, name)| {
            let id = id.to_owned();
            let thread = thread.clone();
            MenuItem::new(name.to_owned()).on_select(move |app, tx| {
                t3_ui::close(app, tx, MENU);
                app.get_mut::<Shown>().highlight = None;
                t3_preview::start_tab(app, tx, &thread, Some(id.clone()));
                show(app, tx, &thread, Surface::Browser);
            })
        }))
    })
}

fn list(app: &App, thread: &ThreadRef, compact: bool) -> El {
    let c = &app.colors;
    let rows = actions(app, thread).into_iter().map(|action| {
        let letter = action.letter;
        let selected = app.get::<Shown>().highlight == Some(letter) && action.opens.is_some();
        let line = row()
            .key(format!("panel-open-{letter}"))
            .w_full()
            .h(if compact { 28.0 } else { 32.0 })
            .px(8.0)
            .gap(10.0)
            .items_center()
            .radius(8.0)
            .role("menuitem")
            .label(action.label.clone())
            .children(selected.then(|| motion::selection(app, LAUNCHER, 8.0)))
            .child(icon(action.icon, 16.0).color(c.text_muted).key("mark"))
            .child(
                text(action.label)
                    .key("title")
                    .font(font::ROW)
                    .color(c.text)
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0),
            )
            .child(keycaps(app, &letter.to_string()).key("shortcut"))
            .children(if action.opens == Some(Surface::Browser) {
                Some(profiles(app, thread))
            } else {
                None
            });
        let Some(surface) = action.opens else {
            return line.aria_disabled(true).opacity(0.5).help(t(app, action.unavailable, &[]));
        };
        let thread = thread.clone();
        line.on_hover_change(move |app: &mut App, over, tx: &mut Tx| {
            let highlight = &mut app.get_mut::<Shown>().highlight;
            if over || *highlight == Some(letter) {
                *highlight = over.then_some(letter);
                tx.animated();
            }
        })
        .on_press(move |app: &mut App, tx: &mut Tx| choose(app, tx, &thread, surface.clone()))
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
    if compact {
        list.on_mount(|app: &mut App, tx: &mut Tx| {
            app.get_mut::<Shown>().highlight = None;
            tx.focus(LAUNCHER, false);
        })
    } else {
        list
    }
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(thread) = current(app) else { return false };
    if event.mods.cmd || event.mods.ctrl || event.mods.alt {
        return false;
    }
    let available = actions(app, &thread)
        .into_iter()
        .filter(|action| action.opens.is_some())
        .collect::<Vec<_>>();
    let highlight = app.get::<Shown>().highlight;
    let at = available.iter().position(|action| Some(action.letter) == highlight);
    let opens = match &event.key {
        Key::Down | Key::Right | Key::Up | Key::Left => {
            let count = available.len();
            let index = if matches!(event.key, Key::Down | Key::Right) {
                at.map_or(0, |index| (index + 1) % count)
            } else {
                (at.unwrap_or(0) + count - 1) % count
            };
            let letter = available[index].letter;
            app.get_mut::<Shown>().highlight = Some(letter);
            tx.scroll_into_view(format!("panel-open-{letter}"));
            tx.animated();
            return true;
        }
        Key::Enter => at.map(|index| &available[index]),
        Key::Text(typed) => {
            available.iter().find(|action| typed.eq_ignore_ascii_case(&action.letter.to_string()))
        }
        _ => None,
    };
    let Some(surface) = opens.and_then(|action| action.opens.clone()) else { return false };
    choose(app, tx, &thread, surface);
    true
}

//! New threads that were written but not sent, above the list.

use rune::{El, PointerPress, Side, Tx, col, el, row, text};
use t3_composer::Unsent;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{Arg, client, t};
use t3_store::Store;
use t3_ui::{Button, ButtonSize, Icon, font, icon, motion};

use crate::menus;
use crate::state::Sidebar;

/// The thread on the home page and what it held when it came there. Its row stays like that, so it
/// neither appears nor changes under the person writing it.
#[derive(Default)]
pub struct OnHome {
    thread: Option<ThreadRef>,
    held: Option<Unsent>,
}

pub fn section(app: &App) -> Option<El> {
    let scope = t3_sidebar_chrome::scope(app);
    let mut drafts = t3_composer::unsent(app);
    let here = match app.route {
        Route::Home => t3_composer::current(app),
        _ => None,
    };
    {
        let mut on_home = app.get::<Sidebar>().on_home.borrow_mut();
        if on_home.thread != here {
            let held = drafts.iter().find(|it| Some(&it.thread) == here.as_ref()).cloned();
            *on_home = OnHome { thread: here.clone(), held };
        }
        let at = drafts.iter().position(|it| Some(&it.thread) == here.as_ref());
        match (at, &on_home.held) {
            (Some(at), Some(held)) => drafts[at] = held.clone(),
            (Some(at), None) => {
                drafts.remove(at);
            }
            (None, Some(held)) => drafts.insert(0, held.clone()),
            (None, None) => {}
        }
    }
    drafts.retain(|draft| scope.contains(&draft.thread.environment, &draft.project));
    if drafts.is_empty() {
        return None;
    }
    let cards = drafts.iter().enumerate().map(|(index, draft)| {
        motion::list_item(card(app, draft, Some(&draft.thread) == here.as_ref()), index)
            .key(format!("draft-{}", draft.thread.thread))
    });
    Some(col().key("sidebar-drafts").w_full().pb(8.0).children(cards))
}

fn card(app: &App, draft: &Unsent, open: bool) -> El {
    let c = &app.colors;
    let store = app.get::<Store>();
    let project = store.project(&draft.thread.environment, &draft.project);
    let name = project.map(|project| project.title.clone()).unwrap_or_default();
    let words = match draft.attachments {
        _ if !draft.line.is_empty() => draft.line.clone(),
        1 => t(app, "1 attachment", &[]),
        count => t(app, "{count} attachments", &[("count", Arg::from(count as i64))]),
    };
    let gone = draft.thread.clone();
    let key = format!("draft-row-{}", draft.thread.thread);
    let discard = Button::icon(Icon::X, t(app, "Discard draft", &[]))
        .key("discard")
        .size(ButtonSize::Micro)
        .tooltip_side(Side::Right)
        .on_press(move |app, tx| t3_composer::discard_unsent(app, tx, &gone))
        .build(app);
    let ink = if open { c.text } else { c.text_prose };
    let label = format!("{words}, {}, {name}", t(app, "Unsent draft", &[]));
    let title = text(words).font(font::ROW).color(ink).truncate().grow(1.0).w(0.0);
    let top = row().w_full().h(20.0).gap(6.0).items_center().child(title);
    let discard = motion::reveal_on_hover(discard, key.clone());
    let mark =
        project.map(|project| t3_images::project(app, &draft.thread.environment, project, 14.0));
    // One line, like the threads in their folders.
    let slim = client::settings(app).boring_sidebar_enabled;
    if slim {
        let top = top.child(discard).children(mark);
        return shell(app, draft, open, key, label, 4.0, vec![top]);
    }
    let top = top.child(discard);
    let place = text(name).font(font::SMALL).color(c.text_muted).truncate().shrink();
    let place = row().w_full().h(16.0).gap(6.0).items_center().children(mark).child(place);
    shell(app, draft, open, key, label, 6.0, vec![top, place])
}

/// The row a person presses, around its lines.
fn shell(
    app: &App,
    draft: &Unsent,
    open: bool,
    key: String,
    label: String,
    room: f32,
    lines: Vec<El>,
) -> El {
    let c = &app.colors;
    let pen = row().size(16.0, 20.0).center();
    let pen = pen.child(icon(Icon::SquarePen, 14.0).color(c.text_faint).group_color(c.text));
    let ground = open.then(|| motion::selection(app, "sidebar", 8.0));
    let (press, menu) = (draft.clone(), draft.thread.clone());
    let body = row()
        .key(key)
        .w_full()
        .px(8.0)
        .py(room)
        .gap(8.0)
        .items_start()
        .radius(8.0)
        .press_scale(0.985)
        .hover_group()
        .role("button")
        .label(label)
        .a11y_selected(open)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            t3_composer::new_thread(app, tx, &press.thread.environment, &press.project);
        })
        .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
            menus::open_draft(app, tx, &menu, [press.x, press.y]);
        })
        .children(ground)
        .child(pen.key("pen"))
        .child(col().key("lines").grow(1.0).w(0.0).gap(2.0).children(lines));
    let body = if open { body } else { body.hover_fill(c.hover()) };
    let body = crate::drop_files::row(app, body, &draft.thread, Some(draft.project.clone()));
    el().w_full().py(1.0).child(body)
}

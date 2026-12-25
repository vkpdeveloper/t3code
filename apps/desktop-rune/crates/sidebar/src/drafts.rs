//! New threads that were written but not sent, above the list.

use rune::{El, PointerPress, Side, Tx, col, el, row, text};
use t3_composer::Unsent;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::{Arg, t};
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
    let line = el().w_full().h(1.0).fill(app.colors.hairline);
    let line = el().w_full().px(10.0).py(6.0).child(line);
    Some(col().key("sidebar-drafts").w_full().children(cards).child(line))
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
    let top = row()
        .w_full()
        .h(20.0)
        .gap(6.0)
        .items_center()
        .child(icon(Icon::SquarePen, 14.0).color(c.link))
        .children(
            project
                .map(|project| t3_images::project(app, &draft.thread.environment, project, 16.0)),
        )
        .child(
            text(name.clone())
                .font(font::SMALL_MEDIUM)
                .color(c.text_muted)
                .truncate()
                .grow(1.0)
                .w(0.0),
        )
        .child(motion::reveal_on_hover(discard, key.clone()));
    let line = text(words.clone()).font(font::ROW_MEDIUM).color(c.text_strong).truncate();
    let (press, menu) = (draft.clone(), draft.thread.clone());
    let body = col()
        .key(key)
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(4.0)
        .radius(6.0)
        .hover_group()
        .role("button")
        .label(format!("{words}, {}, {name}", t(app, "Unsent draft", &[])))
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
        .child(top)
        .child(line.w_full());
    let body = if open {
        body.fill(c.row_selected).border(1.0, c.row_selected_border)
    } else {
        body.border(1.0, c.row_selected_border.alpha(0.0)).hover_fill(c.row_hover)
    };
    el().w_full().py(2.0).child(body)
}

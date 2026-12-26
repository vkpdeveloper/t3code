//! The timeline's slot: the list, the button back to its end, and what shows without any rows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use rune::{Cx, El, GrowthSpec, ScrollSpec, VisibleRows, col, el, row};
use rune_kit::ScrollBar;
use t3_core::{App, ChatPane, Route, ThreadRef};
use t3_prefs::client::{self, ChatWidth, HtmlPreviewWidth};
use t3_prefs::t;
use t3_settings_appearance::library::themed;
use t3_store::{DetailState, Store};
use t3_ui::{Button, ButtonKind, ButtonSize, Empty, Icon, motion};

use crate::derive::RowKind;
use crate::minimap;
use crate::place;
use crate::rows::{self, list_row};
use crate::select;
use crate::state::{Laid, Timeline, laid, row_key, rows_key, viewport_key};

fn frame(app: &App, thread: &ThreadRef) -> &'static str {
    match ChatPane::of(app, thread) {
        ChatPane::Main => "timeline",
        ChatPane::Side => "side-timeline",
    }
}
/// Space beside the conversation in a narrow window.
const SIDE: f32 = 20.0;
/// The find bar with the space above it.
const FIND_BAR: f32 = 52.0;

pub fn timeline(app: &App, cx: &mut Cx<App>) -> El {
    match &app.route {
        Route::Home if t3_onboarding::shows_home(app) => t3_onboarding::home(app, cx),
        Route::Thread(thread) => themed(app, cx, |cx| conversation(app, cx, thread)),
        _ => el(),
    }
}

pub(crate) fn conversation(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let Some(laid) = laid(app, thread) else {
        let detail = app.get::<Store>().detail(thread);
        return match detail.map(|detail| &detail.state) {
            Some(DetailState::Failed(reason)) => failed(app, thread, reason),
            // It takes a moment at most, and a mark that comes and goes would only flicker.
            _ => el(),
        };
    };
    if laid.rows.is_empty() && laid.lead.is_none() && !t3_guest_share::is_waiting(app, thread) {
        let empty = Empty::new(t(app, "No messages yet", &[]))
            .description(t(app, "Send a message to start the conversation.", &[]))
            .icon(Icon::MessageSquare)
            .build(app);
        return col().w_full().h_full().center().child(empty);
    }
    let lane = lane(app);
    let size = cx.layout_size(frame(app, thread));
    let minimap =
        size.and_then(|size| minimap::minimap(app, cx, thread, &laid, size, lane + 2.0 * SIDE));
    let find_room = col()
        .key("find-room")
        .w_full()
        .animated_height_auto(t3_thread_find::is_open(app, thread), motion::LAYOUT)
        .child(el().w_full().h(FIND_BAR));
    let list = list(app, cx, thread, &laid, lane, size.unwrap_or_default());
    el().key(frame(app, thread))
        .w_full()
        .h_full()
        .child(col().w_full().h_full().child(find_room).child(list))
        .children(minimap)
        .children(jump_button(app, thread))
}

/// The most the chat takes of the window's width.
fn lane(app: &App) -> f32 {
    match client::settings(app).chat_width {
        ChatWidth::Comfortable => 736.0,
        ChatWidth::Wide => 1152.0,
        ChatWidth::Full => f32::INFINITY,
    }
}

/// A page as wide as the setting has it, centred on the chat.
pub fn widened(app: &App, cx: &Cx<App>, thread: &ThreadRef, page: El) -> El {
    let most = match client::settings(app).html_preview_width {
        HtmlPreviewWidth::Chat => 0.0,
        HtmlPreviewWidth::Wide => 1152.0,
        HtmlPreviewWidth::Full => f32::INFINITY,
    };
    let room = cx.layout_size(frame(app, thread)).map_or(0.0, |[width, _]| width - 2.0 * SIDE);
    let (chat, width) = (room.min(lane(app)), room.min(most));
    let page = el().px(4.0).child(page);
    if width <= chat {
        return page.w_full();
    }
    el().w_full().child(page.w(width).ml((chat - width) / 2.0))
}

fn failed(app: &App, thread: &ThreadRef, reason: &str) -> El {
    let thread = thread.clone();
    let title = t(app, "Could not load this thread", &[]);
    let error = t3_ui::error_state(app, title, reason, move |app, tx| {
        t3_store::close_thread(app, &thread);
        t3_store::open_thread(app, &thread);
        place::refresh(app, tx, ChatPane::of(app, &thread));
    });
    col().w_full().h_full().center().child(error)
}

fn list(
    app: &App,
    cx: &mut Cx<App>,
    thread: &ThreadRef,
    laid: &Rc<Laid>,
    lane: f32,
    size: [f32; 2],
) -> El {
    let pane = ChatPane::of(app, thread);
    tick(app, cx, laid, pane);
    let timeline = pane.get::<Timeline>(app);
    // A row that opens a popup hands it to the window while the window is put together, which is
    // before the list draws its rows. So the rows on screen are drawn here, and the list takes them.
    let on_screen = timeline.visible.start.min(laid.len())..timeline.visible.end.min(laid.len());
    let ready: HashMap<usize, El> =
        on_screen.map(|index| (index, list_row(app, cx, thread, laid, index))).collect();
    let ready = RefCell::new(ready);
    let late = RefCell::new(cx.retype::<App>());

    let keys = {
        let laid = Rc::clone(laid);
        move |_: &App, index: usize, emit: &mut dyn FnMut(&str)| match laid.row(index) {
            Some(row) => emit(&row_key(pane, &row.key)),
            None => emit("lead"),
        }
    };
    let build = {
        let (laid, thread) = (Rc::clone(laid), thread.clone());
        move |app: &App, index: usize| {
            let ready = ready.borrow_mut().remove(&index);
            ready.unwrap_or_else(|| list_row(app, &mut late.borrow_mut(), &thread, &laid, index))
        }
    };
    let estimates = {
        let (laid, thread) = (Rc::clone(laid), thread.clone());
        move |app: &App, index: usize| {
            let row = laid.row(index);
            row.map_or(40.0, |row| rows::estimate(app, &thread, row, laid.row(index + 1)))
        }
    };
    let visible = {
        let (laid, thread) = (Rc::clone(laid), thread.clone());
        move |app: &mut App, seen: VisibleRows| {
            let first = seen.overlapping.clone().find_map(|index| {
                let row = laid.row(index)?;
                row.item().or(match &row.kind {
                    RowKind::Group { items, .. } => items.first(),
                    _ => None,
                })
            });
            if let Some(first) = first {
                t3_thread_find::set_viewport(app, &thread, first);
            }
            let rail = |app: &App| minimap::shown(app, pane, &laid, size, lane + 2.0 * SIDE);
            let before = rail(app);
            let timeline = pane.get_mut::<Timeline>(app);
            timeline.visible = seen.overlapping;
            timeline.whole = seen.fully_visible;
            before != rail(app)
        }
    };
    let rows = col()
        .key(rows_key(pane))
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows_key_with(laid.len(), 60.0, keys, build)
        .virtual_rows_version(laid.version)
        .virtual_row_estimates(estimates)
        .virtual_row_estimates_version(laid.version)
        .on_visible_rows_detail(visible)
        .selection_group(true)
        .selection_menu(
            move |app, ctx, menu| select::menu(app, pane, ctx, menu),
            move |app, id, ctx, tx| select::picked(app, pane, id, ctx, tx),
        );
    let lane = if lane.is_finite() { col().w_full().max_w(lane) } else { col().w_full() };
    let page = col()
        .w_full()
        .items_center()
        .px(SIDE)
        .pt(16.0)
        .pb(28.0)
        .child(lane.child(rows).children(t3_guest_share::waiting(app, thread)));
    col()
        .key(viewport_key(thread))
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .scroll(ScrollSpec::stick_bottom())
        .scroll_margin(44.0)
        .on_scroll_tail_gap_if(64.0, move |app: &mut App, far| {
            std::mem::replace(&mut pane.get_mut::<Timeline>(app).far, far) != far
        })
        .on_near_top_if(600.0, move |app: &mut App, near| {
            pane.get_mut::<Timeline>(app).near_top = near;
            place::load_older_if_near(app, pane);
            near
        })
        .child(page)
        .scroll_bar(&app.kit)
}

/// Draws again when the running time reads differently, while it is on screen.
fn tick(app: &App, cx: &Cx<App>, laid: &Laid, pane: ChatPane) {
    let visible = pane.get::<Timeline>(app).visible.clone();
    let since = visible.filter_map(|index| laid.row(index)).find_map(|row| match row.kind {
        RowKind::Working { since, .. } => since,
        _ => None,
    });
    if let Some(since) = since {
        cx.wake_at_unix(rows::next_tick(since));
    }
}

fn jump_button(app: &App, thread: &ThreadRef) -> Option<El> {
    let pane = ChatPane::of(app, thread);
    let finding = t3_thread_find::query(app, thread).is_some();
    let shown = pane.get::<Timeline>(app).far && !finding;
    let button = shown.then(|| {
        let button = Button::icon(Icon::ArrowDown, t(app, "Scroll to end", &[]))
            .key("scroll-to-end")
            .kind(ButtonKind::Secondary)
            .size(ButtonSize::Md)
            .tooltip_side(rune::Side::Top)
            .pill()
            .on_press(move |app, tx| place::jump_to_end(app, tx, pane))
            .build(app);
        row().key("jump").transition(motion::popup(0.5, 1.0)).child(button)
    });
    let line = row().pin(Some(0.0), None, Some(0.0), Some(12.0)).justify_center();
    Some(line.children(button))
}

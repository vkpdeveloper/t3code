//! The page heading, the scroller and the navigation beside it.

use rune::{
    Cx, El, Key, KeyEvent, ScrollPos, ScrollSpec, SpringPair, Transition, Tx, col, el, row, text,
};
use t3_core::intent::Navigate;
use t3_core::{App, Route, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon};

use crate::{Settings, jump, nav, notice, pages, scope_menus, sections};

pub const FRAME: &str = "settings-frame";
pub const CONTENT: &str = "settings-content";
/// Below this the navigation shrinks to icons.
const RAIL_BELOW: f32 = 768.0;
const PAGE_WIDTH: f32 = 896.0;

pub fn scroller_key(section: &str) -> String {
    format!("settings-scroll-{section}")
}

/// Runs on every change of page.
pub fn arrive(app: &mut App, tx: &mut Tx, route: &Route) {
    let settings = app.get_mut::<Settings>();
    let Route::Settings(section) = route else {
        settings.back = Some(route.clone());
        settings.jump = None;
        settings.mark = None;
        settings.search_open = false;
        return;
    };
    let section = sections::find(section).map_or(*section, |section| section.id);
    settings.search_open = false;
    settings.mark = None;
    if settings.jump.is_some_and(|jump| jump.entry.section != section) {
        settings.jump = None;
    }
    if settings.jump.is_none() {
        let offset = settings.offsets.get(section).copied().unwrap_or_default();
        tx.scroll_to_instant(scroller_key(section), 0.0, offset);
    }
    if !tx.focus_within(FRAME) {
        tx.focus_when_shown(FRAME, false);
    }
}

pub fn leave(app: &mut App, tx: &mut Tx) {
    let back = app.get::<Settings>().back.clone().unwrap_or(Route::Home);
    app.emit(tx, Navigate(back));
}

/// Navigation and search around a settings page.
pub fn frame(app: &App, cx: &mut Cx<App>, section: &'static str, content: El) -> El {
    let narrow = cx
        .layout_with(FRAME, |[_, _, width, _]: [f32; 4]| width > 0.0 && width < RAIL_BELOW)
        .unwrap_or(cx.window_width() < RAIL_BELOW);
    let section = sections::find(section).map_or(section, |section| section.id);
    let inset = t3_sidebar_chrome::content_inset(app, cx);
    let page = col()
        .key("settings-main")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .child(header(app, cx, section))
        .child(page(app, section, content));
    let body = row()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .child(nav::view(app, section, narrow, inset > 0.0))
        .child(page);
    let frame = col()
        .key(FRAME)
        .w_full()
        .h_full()
        .focusable(true)
        .focus_ring(0.0, 0.0, app.colors.focus)
        .role("group")
        .label(t(app, "Settings", &[]))
        .on_key(on_key)
        .on_escape(leave)
        .child(body);
    if narrow && app.get::<Settings>().search_open {
        return frame.child(nav::overlay(app, section, inset > 0.0));
    }
    frame
}

fn on_key(app: &mut App, event: &KeyEvent, tx: &mut Tx) -> bool {
    let slash = matches!(&event.key, Key::Text(typed) if typed == "/") && !tx.text_focused();
    if !slash && !(event.is_command('f') && !event.mods.shift) {
        return false;
    }
    nav::focus_search(app, tx);
    true
}

fn header(app: &App, cx: &Cx<App>, section: &'static str) -> El {
    let c = &app.colors;
    let here = sections::find(section);
    let title = here.map_or_else(String::new, |section| t(app, section.label, &[]));
    let words = |label: String| text(label).font(font::BODY).color(c.text_muted);
    let crumb = |label: String, to: &'static str| {
        words(label)
            .key(format!("settings-crumb-{to}"))
            .role("button")
            .focusable(true)
            .press_on_return()
            .radius(4.0)
            .hover_group()
            .group_color(c.text)
            .focus_ring(1.5, 1.0, c.focus)
            .cursor(rune::Cursor::Pointer)
            .no_window_drag()
            .on_press(move |app: &mut App, tx: &mut Tx| {
                app.emit(tx, Navigate(Route::Settings(to)));
            })
    };
    let chevron = || icon(Icon::ChevronRight, 14.0).color(c.text_faint);
    let parent = sections::parent(section);
    let path = row()
        .gap(6.0)
        .min_w(0.0)
        .shrink()
        .items_center()
        .child(crumb(t(app, "Settings", &[]), "general"))
        .child(chevron())
        .children(parent.map(|parent| crumb(t(app, parent.label, &[]), parent.id)))
        .children(parent.map(|_| chevron()))
        .child(
            text(title).font(font::BODY_MEDIUM).color(c.text).truncate().shrink().role("heading"),
        );
    let restore = (section == "general").then(|| pages::restore::button(app));
    let close = Button::icon(Icon::X, t(app, "Close settings", &[]))
        .key("settings-close")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .on_press(leave)
        .build(app)
        .no_window_drag();
    let bar = row()
        .w_full()
        .h(t3_sidebar_chrome::TOP_BAR_HEIGHT)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(path)
        .child(el().grow(1.0))
        .children(restore)
        .child(close);
    t3_sidebar_chrome::fit_bar(app, cx, "settings-header", [20.0, 8.0], bar)
}

fn page(app: &App, section: &'static str, content: El) -> El {
    let blocked = notice::view(app, section);
    let sentence =
        (!sections::is_device_only(section)).then(|| scope_menus::sentence(app, section));
    let content = match blocked {
        Some(blocked) => blocked,
        None => col().key(format!("settings-page-{section}")).w_full().child(content),
    };
    let page = col()
        .key(CONTENT)
        .w_full()
        .max_w(PAGE_WIDTH)
        .gap(24.0)
        .children(sentence.flatten())
        .child(content)
        .children(jump::mark(app, CONTENT));
    let scroller = col()
        .key(scroller_key(section))
        .w_full()
        .h_full()
        .items_center()
        .px(20.0)
        .pt(20.0)
        .pb(40.0)
        .scroll(ScrollSpec::default())
        .on_scroll_offset_state(move |app: &mut App, at: ScrollPos, tx: &mut Tx| {
            tx.live_only();
            app.get_mut::<Settings>().offsets.insert(section, at.offset[1]);
        })
        .child(page)
        // The old page goes at once: two pages of rows showing through each other read as noise.
        .transition(
            Transition::opacity().springs(SpringPair::new(motion::CONTROL, SpringPair::NONE.exit)),
        );
    col().w_full().grow(1.0).min_h(0.0).child(scroller)
}

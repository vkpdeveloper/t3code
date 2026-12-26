//! The browser's tabs, address bar and menu.

use rune::{El, Key, KeyEvent, TextEdit, Tx, el, row, text};
use serde_json::json;
use t3_core::App;
use t3_prefs::client::{self, BrowserAppearance};
use t3_prefs::{keys, t, t_in};
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, MenuItem, font, icon, input};

use crate::sessions::Session;
use crate::state::{self, browser, browser_mut};
use crate::{address, annotate, capture, live, toolbar, web_tabs};

pub const ADDRESS: &str = "browser-address";

fn tab_title(app: &App, tab: &Session) -> String {
    let named = tab.title().map(str::to_owned).or_else(|| tab.url().map(address::host));
    named.filter(|name| !name.is_empty()).unwrap_or_else(|| t(app, "New tab", &[]))
}

pub fn tabs(app: &App) -> Option<El> {
    let thread = browser(app).thread()?;
    let active = browser(app).tab().map(|tab| tab.tab_id.clone());
    let mut shown: Vec<El> = thread
        .tabs
        .visible()
        .map(|session| {
            let (open, shut) = (session.tab_id.clone(), session.tab_id.clone());
            let button = tab(
                app,
                &session.tab_id,
                tab_title(app, session),
                active.as_ref() == Some(&session.tab_id),
                move |app, tx| state::select(app, tx, &open),
                move |app, tx| state::close(app, tx, &shut),
            );
            let key = format!("browser-context-{}", session.tab_id);
            t3_ui::context_menu(app, &key, button, |menu| {
                let url = session.url().and_then(|url| address::normalize(url).ok());
                let profile = session.profile_id.clone();
                let id = session.tab_id.clone();
                menu.item(
                    MenuItem::new(t(app, "Duplicate", &[])).disabled(url.is_none()).on_select(
                        move |app, tx| {
                            if let (Some(thread), Some(url)) =
                                (browser(app).shown.clone(), url.as_deref())
                            {
                                state::open(app, tx, &thread, url, profile.clone());
                            }
                        },
                    ),
                )
                .separator()
                .item(
                    MenuItem::new(t(app, "Close", &[]))
                        .on_select(move |app, tx| state::close(app, tx, &id)),
                )
            })
        })
        .collect();
    if shown.is_empty() {
        return None;
    }
    if thread.blank {
        let title = t(app, "New tab", &[]);
        shown.push(tab(app, "blank", title, true, |_, _| {}, state::close_blank));
    }
    let new = Button::icon(Icon::Plus, t(app, "New tab", &[]))
        .key("browser-new-tab")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Xs)
        .disabled(thread.blank)
        .on_press(state::new_tab)
        .build(app);
    let strip = row().key("browser-tabs").min_w(0.0).shrink().gap(2.0).items_center();
    Some(
        row()
            .w_full()
            .h(36.0)
            .px(8.0)
            .gap(4.0)
            .items_center()
            .child(strip.scroll_x().role("tablist").children(shown))
            .child(new),
    )
}

fn tab(
    app: &App,
    id: &str,
    title: String,
    active: bool,
    open: impl Fn(&mut App, &mut Tx) + 'static,
    close: impl Fn(&mut App, &mut Tx) + Clone + 'static,
) -> El {
    let c = &app.colors;
    let label = t3_prefs::t!(app, "Close {title}", title = title.clone());
    let shut = row()
        .key("close")
        .size(16.0, 16.0)
        .center()
        .radius(4.0)
        .group_opacity(0.0, 1.0)
        .hover_fill(c.hover())
        .role("button")
        .label(label)
        .child(icon(Icon::X, 12.0).color(c.text_muted))
        .on_press(close.clone());
    let tab = row()
        .key(format!("browser-tab-{id}"))
        .h(24.0)
        .max_w(168.0)
        .pl(8.0)
        .pr(4.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .hover_group()
        .role("tab")
        .a11y_selected(active)
        .label(title.clone())
        .focusable(true)
        .press_on_return()
        .on_press(open)
        .on_middle_press(close);
    let tab = if active {
        tab.child(t3_ui::motion::selection(app, "browser-tabs", 6.0))
    } else {
        tab.hover_fill(c.hover())
    };
    let ink = if active { c.text } else { c.text_muted };
    let name = text(title.clone())
        .key("title")
        .font(font::SMALL)
        .color(ink)
        .truncate()
        .shrink()
        .min_w(0.0)
        .help_when_truncated(title);
    tab.child(name).child(shut)
}

fn tool(icon: Icon, label: String, key: &str) -> Button {
    Button::icon(icon, label).key(key).kind(ButtonKind::Ghost).size(ButtonSize::Xs)
}

pub fn bar(app: &App) -> El {
    let tab = browser(app).tab();
    let driven = browser(app).driven().is_some();
    let loading = tab.is_some_and(Session::is_loading);
    let back = tool(Icon::ArrowLeft, t_in(app, "browser navigation", "Back", &[]), "browser-back")
        .disabled(!driven || !tab.is_some_and(|tab| tab.can_go_back))
        .on_press(|app, tx| go_through_history(app, tx, -1))
        .build(app);
    let forward =
        tool(Icon::ArrowRight, t_in(app, "browser navigation", "Forward", &[]), "browser-forward")
            .disabled(!driven || !tab.is_some_and(|tab| tab.can_go_forward))
            .on_press(|app, tx| go_through_history(app, tx, 1))
            .build(app);
    let reload = if loading {
        tool(Icon::X, t_in(app, "stop loading the page", "Stop", &[]), "browser-reload").on_press(
            |app, _| match web_tabs::shown(app) {
                Some(page) => page.stop(),
                None => live::send(app, json!({ "type": "stopLoading" })),
            },
        )
    } else {
        tool(Icon::RefreshCw, t(app, "Refresh", &[]), "browser-reload")
            .on_press(|app, _| reload(app, false))
    };
    let reload = reload.disabled(!driven || tab.and_then(Session::url).is_none()).build(app);
    let drawn = driven && capture::can_capture(app);
    let marking = browser(app).annotation.is_some();
    let annotate = tool(
        Icon::SquareDashed,
        t(app, if marking { "Cancel annotation" } else { "Annotate preview" }, &[]),
        "browser-annotate",
    )
    .pressed(marking)
    .disabled(!drawn)
    .on_press(annotate::toggle)
    .build(app);
    row()
        .key("browser-bar")
        .w_full()
        .h(40.0)
        .px(8.0)
        .gap(4.0)
        .items_center()
        .child(back)
        .child(forward)
        .child(reload)
        .child(address_field(app, tab, driven))
        .child(annotate)
        .child(camera(app))
        .child(more(app, tab, driven))
}

pub fn go_through_history(app: &mut App, tx: &mut Tx, delta: i32) {
    if web_tabs::shown(app).is_some() {
        web_tabs::go_through_history(app, tx, delta);
    } else {
        live::send(app, json!({ "type": "history", "delta": delta }));
    }
}

/// `fresh` leaves out what was kept from the last load.
pub fn reload(app: &mut App, fresh: bool) {
    if web_tabs::shown(app).is_some() {
        web_tabs::reload(app, fresh);
    } else {
        live::send(app, json!({ "type": "reload", "ignoreCache": fresh }));
    }
}

fn camera(app: &App) -> El {
    if browser(app).recording.is_some() {
        return tool(Icon::CircleStop, t(app, "Stop recording", &[]), "browser-capture")
            .pressed(true)
            .on_press(capture::toggle_recording)
            .build(app);
    }
    let records = capture::can_record(app);
    let hint = if records { "Screenshot · Shift-click to record" } else { "Screenshot" };
    tool(Icon::Camera, t(app, "Capture screenshot", &[]), "browser-capture")
        .tooltip(t(app, hint, &[]))
        .disabled(!capture::can_capture(app))
        .on_press(move |app, tx| {
            if records && tx.mods().shift {
                capture::toggle_recording(app, tx);
            } else {
                capture::screenshot(app, tx);
            }
        })
        .build(app)
}

fn address_field(app: &App, tab: Option<&Session>, driven: bool) -> El {
    let label = t(app, "Search or enter URL", &[]);
    let outside = tab.and_then(Session::url).map(|url| {
        let url = url.to_owned();
        tool(Icon::ExternalLink, t(app, "Open in system browser", &[]), "browser-outside")
            .on_press(move |app, tx| t3_ui::open_link(app, tx, &url))
            .build(app)
    });
    let field = input(&browser(app).address, label.clone(), FieldSize::Compact)
        .placeholder(label)
        // Typing here would navigate a page someone else is using.
        .disabled(tab.is_some_and(Session::on_server) && !driven)
        .on_edit(|app: &mut App| &mut browser_mut(app).address)
        .on_submit(state::submit)
        .on_blur(|app: &mut App, _: &mut Tx| {
            browser_mut(app).address.focused = false;
            state::reset_address(app);
        })
        .on_key_preview(|app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            let escapes = event.key == Key::Escape;
            if escapes {
                browser_mut(app).address.focused = false;
                state::reset_address(app);
                tx.blur();
            }
            escapes
        });
    let field = match outside {
        Some(button) => field.trailing(button),
        None => field,
    };
    el().key(ADDRESS).grow(1.0).shrink().min_w(0.0).child(field.build(&app.kit).w_full())
}

pub fn focus_address(app: &mut App, tx: &mut Tx) {
    let address: &mut TextEdit = &mut browser_mut(app).address;
    (address.anchor, address.focus) = (0, address.text.len());
    tx.focus_when_shown(ADDRESS, false);
}

fn more(app: &App, tab: Option<&Session>, driven: bool) -> El {
    let trigger = tool(Icon::MoreVertical, t(app, "Preview menu", &[]), "browser-more")
        .tooltip(t(app, "More", &[]))
        .disabled(!tab.is_some_and(|tab| tab.on_server() || tab.is_own()))
        .build(app);
    let Some(tab) = tab else {
        return trigger;
    };
    t3_ui::menu(app, "browser-menu", trigger, |menu| {
        let device =
            if toolbar::is_shown(app) { "Hide device toolbar" } else { "Show device toolbar" };
        let scheme = tab.color_scheme.clone().unwrap_or_else(|| "system".into());
        let appearance = [
            (BrowserAppearance::System, "System"),
            (BrowserAppearance::Light, "Light"),
            (BrowserAppearance::Dark, "Dark"),
        ]
        .map(|(choice, label)| {
            MenuItem::new(t(app, label, &[])).radio(scheme == choice.as_str()).on_select(
                move |app, _| {
                    state::adjust(app, json!({ "colorScheme": choice.as_str() }));
                },
            )
        });
        let zoom = |label: &str, command: &'static str, step: i32| {
            let item = MenuItem::new(t(app, label, &[])).keep_open();
            let item = match keys::label(app, command) {
                Some(shortcut) => item.shortcut(shortcut),
                None => item,
            };
            item.on_select(move |app, _| state::zoom(app, step))
        };
        let percent = (tab.zoom_factor.unwrap_or(1.0) * 100.0).round();
        let menu = menu
            .item(
                MenuItem::new(t(app, "Hard reload", &[]))
                    .disabled(!driven)
                    .on_select(|app, _| reload(app, true)),
            )
            .item(MenuItem::new(t(app, device, &[])).on_select(toolbar::toggle))
            .item(MenuItem::new(t(app, "Appearance", &[])).submenu(|menu| menu.items(appearance)))
            .separator()
            .item(zoom("Zoom in", "preview.zoomIn", 1))
            .item(zoom("Zoom out", "preview.zoomOut", -1))
            .item(zoom("Reset zoom", "preview.resetZoom", 0).detail(format!("{percent}%")))
            .separator();
        let menu = if tab.is_own() { menu.items(page_tools(app)).separator() } else { menu };
        let menu = match profile_name(app, tab) {
            Some(name) => menu.label(t3_prefs::t!(app, "Profile: {name}", name = name)),
            None => menu,
        };
        let clear = |label: &str, what: &'static str| {
            MenuItem::new(t(app, label, &[]))
                .on_select(move |app, _| state::adjust(app, json!({ "clear": what })))
        };
        menu.item(clear("Clear cookies", "cookies")).item(clear("Clear cache", "cache"))
    })
}

fn page_tools(app: &App) -> [MenuItem; 2] {
    let find = MenuItem::new(t(app, "Find on page", &[])).on_select(web_tabs::open_find);
    let find = match keys::label(app, "preview.find") {
        Some(shortcut) => find.shortcut(shortcut),
        None => find,
    };
    let tools = MenuItem::new(t(app, "Toggle DevTools", &[])).on_select(|app, _| {
        if let Some(page) = web_tabs::shown(app) {
            page.toggle_developer_tools();
        }
    });
    [find, tools]
}

fn profile_name(app: &App, tab: &Session) -> Option<String> {
    let id = tab.profile_id.as_deref()?;
    let profiles = &client::settings(app).browser_profiles;
    profiles.iter().find(|profile| profile.id == id).map(|profile| profile.name.clone())
}

//! The account window: profile, phones, registered environments and the T3 Chat link.

use rune::{El, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{parse_time, t, t_in, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Dialog, Empty, Icon, SettingsRow, SettingsSection, Tone,
    avatar, badge, busy, close, error_state, font, icon, motion, notice, open, open_link,
    outline_badge, tabs,
};

use crate::account::{AccountChanged, Query, account, picture, sign_out, work};
use crate::environments::{
    Environments, deregister, link_chat, meter, refresh, tunnel_meter, unlink_chat,
};
use crate::failure::{Failure, PREMIER_TUNNELS, PRO_TUNNELS};
use crate::hosts;
use crate::relay::{ChatAccount, Device, LinkedEnvironment, Plan, ProviderKind};
use crate::sign_in::{load_methods, open_sign_in, profile_url};

pub(crate) const DIALOG: &str = "cloud-account";
const HEIGHT: f32 = 600.0;
/// Below this window width the page list goes on top instead of beside the page.
const NARROW: f32 = 720.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AccountPage {
    #[default]
    Profile,
    Devices,
    Connect,
    Chat,
}

const PAGES: [AccountPage; 4] =
    [AccountPage::Profile, AccountPage::Devices, AccountPage::Connect, AccountPage::Chat];

#[derive(Default)]
struct Pages {
    page: AccountPage,
    devices: Query<Vec<Device>>,
    /// The T3 Chat button whose request is out.
    chat_busy: Option<&'static str>,
    /// The browser was sent to t3.chat, and the answer there is not known here yet.
    chat_opened: bool,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Pages::default());
    app.on::<AccountChanged>(|app, tx, _| {
        *app.get_mut::<Pages>() = Pages::default();
        close(app, tx, DIALOG);
    });
}

fn state(app: &mut App) -> &mut Pages {
    app.get_mut::<Pages>()
}

/// Opens the account window, or the sign-in when nobody is signed in.
pub fn open_account(app: &mut App, tx: &mut Tx, page: AccountPage) {
    if account(app).is_none() {
        return open_sign_in(app, tx);
    }
    load_methods(app);
    crate::setup::finish(app, tx);
    open(app, tx, DIALOG);
    show(app, tx, page);
}

fn show(app: &mut App, tx: &mut Tx, page: AccountPage) {
    state(app).page = page;
    hosts::watch(app, page == AccountPage::Connect);
    reload(app, tx);
    tx.animated();
}

fn reload(app: &mut App, tx: &mut Tx) {
    match app.get::<Pages>().page {
        AccountPage::Profile => {}
        AccountPage::Devices => {
            if state(app).devices.start() {
                work(
                    app,
                    |client| client.devices(),
                    |app, tx, result| {
                        state(app).devices.finish(result);
                        tx.animated();
                    },
                );
            }
        }
        AccountPage::Connect | AccountPage::Chat => refresh(app, tx),
    }
}

fn title(app: &App, page: AccountPage) -> (String, Icon) {
    match page {
        AccountPage::Profile => (t!(app, "Profile"), Icon::User),
        AccountPage::Devices => (t!(app, "Mobile clients"), Icon::Smartphone),
        AccountPage::Connect => ("T3 Connect".into(), Icon::Server),
        AccountPage::Chat => ("T3 Chat".into(), Icon::MessageSquare),
    }
}

pub(crate) fn dialog(app: &App, width: f32) {
    if account(app).is_none() {
        return;
    }
    let page = app.get::<Pages>().page;
    let close = |app: &mut App, _: &mut Tx| hosts::watch(app, false);
    Dialog::new(DIALOG, t!(app, "Account")).width(840.0).height(HEIGHT).on_close(close).build(
        app,
        |dialog| {
            let content = match page {
                AccountPage::Profile => profile(app),
                AccountPage::Devices => devices(app),
                AccountPage::Connect => connect(app),
                AccountPage::Chat => chat(app),
            };
            let content = content.key(format!("page-{page:?}"));
            dialog.child(if width < NARROW {
                let labels = PAGES.map(|page| title(app, page).0);
                let at = PAGES.iter().position(|it| *it == page).unwrap_or_default();
                let change = |app: &mut App, at: usize, tx: &mut Tx| show(app, tx, PAGES[at]);
                let tabs = tabs(app, "account-tabs", &labels, at, change);
                col().w_full().gap(16.0).child(tabs).child(content)
            } else {
                row()
                    .w_full()
                    .gap(24.0)
                    .items_start()
                    .child(nav(app, page))
                    .child(content.grow(1.0).w(0.0))
            })
        },
    );
}

fn nav(app: &App, current: AccountPage) -> El {
    let c = &app.colors;
    let item = |page: AccountPage| {
        let (label, mark) = title(app, page);
        let on = page == current;
        let ink = if on { c.text } else { c.text_muted };
        row()
            .key(format!("nav-{page:?}"))
            .w_full()
            .h(32.0)
            .px(10.0)
            .gap(10.0)
            .items_center()
            .radius(8.0)
            .hover_fill(c.hover())
            .hover_group()
            .role("tab")
            .checked(on)
            .label(label.clone())
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| show(app, tx, page))
            .children(on.then(|| motion::selection(app, "account-nav", 8.0)))
            .child(icon(mark, 16.0).key("icon").color(if on { c.link } else { ink }))
            .child(text(label).key("label").font(font::BODY_MEDIUM).color(ink).group_color(c.text))
    };
    col().key("nav").w(168.0).gap(2.0).children(PAGES.map(item))
}

fn refresh_button(app: &App, pending: bool) -> El {
    Button::icon(Icon::RefreshCw, t!(app, "Refresh"))
        .key("refresh")
        .size(ButtonSize::Sm)
        .ghost()
        .disabled(pending)
        .on_press(reload)
        .build(app)
}

fn profile(app: &App) -> El {
    let c = &app.colors;
    let Some(account) = account(app) else { return el() };
    let mut names = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(account.name.clone()).font(font::HEADING).color(c.text_strong).wrap());
    if let Some(email) = account.email.as_ref().filter(|email| **email != account.name) {
        names = names.child(text(email.clone()).font(font::BODY).color(c.text_muted).wrap());
    }
    let who = row()
        .w_full()
        .gap(16.0)
        .items_center()
        .child(avatar(app, &account.name, picture(app), 56.0))
        .child(names);
    let manage = profile_url(app).map(|url| {
        let url = url.to_owned();
        Button::new(t!(app, "Manage account"))
            .key("manage-account")
            .trail(Icon::ExternalLink)
            .on_press(move |app, tx| open_link(app, tx, &url))
            .build(app)
    });
    let leave = Button::new(t!(app, "Sign out")).key("sign-out").on_press(sign_out).build(app);
    col().w_full().gap(24.0).child(who).child(row().gap(8.0).children(manage).child(leave))
}

/// What a page shows in place of its list: loading, an error, or nothing yet.
fn placeholder<T>(app: &App, query: &Query<T>, loading: String, error: String) -> Option<El> {
    match (&query.data, &query.error) {
        (Some(_), _) => None,
        (None, Some(failure)) => Some(error_state(app, error, failure.text(app), reload)),
        (None, None) => Some(row().w_full().padding(16.0).child(busy(app, loading))),
    }
}

/// The last answer is on screen, but the newest request failed.
fn stale<T>(app: &App, query: &Query<T>) -> Option<El> {
    let failure: &Failure = query.data.as_ref().and(query.error.as_ref())?;
    Some(notice(app, Tone::Error, failure.text(app), None))
}

fn devices(app: &App) -> El {
    let query = &app.get::<Pages>().devices;
    let section = SettingsSection::new(t!(app, "Mobile clients"))
        .description(t!(app, "Mobile devices that get notifications from your environments."))
        .action(refresh_button(app, query.pending));
    let missing = placeholder(
        app,
        query,
        t!(app, "Loading mobile clients"),
        t!(app, "Could not load mobile clients"),
    );
    let list = query.data.as_deref().unwrap_or_default();
    let rows: Vec<El> = match missing {
        Some(missing) => vec![missing],
        None if list.is_empty() => vec![
            Empty::new(t!(app, "No mobile clients"))
                .description(t!(
                    app,
                    "Install T3 Code on your phone and sign in to T3 Connect to get push notifications and Live Activities."
                ))
                .icon(Icon::Smartphone)
                .compact()
                .build(app),
        ],
        None => list.iter().map(|device| device_row(app, device)).collect(),
    };
    col().w_full().gap(12.0).children(stale(app, query)).child(section.rows(rows).build(app))
}

fn device_row(app: &App, device: &Device) -> El {
    let c = &app.colors;
    let platform = match (device.platform.as_str(), device.ios_major_version) {
        ("android", _) => "Android".into(),
        (_, Some(version)) => format!("iOS {version}"),
        (_, None) => "iOS".into(),
    };
    let version = device.app_version.as_ref().map(|version| format!(" · T3 Code {version}"));
    let state = |on: bool, label: String| {
        if on {
            let on = t_in(app, "a setting is on", "{label}: On", &[("label", label.into())]);
            badge(app, on, Tone::Success)
        } else {
            let off = t_in(app, "a setting is off", "{label}: Off", &[("label", label.into())]);
            outline_badge(app, off)
        }
    };
    let badges = row()
        .gap(6.0)
        .flex_wrap()
        .child(state(device.notifications.enabled, t!(app, "Push notifications")))
        .child(state(device.live_activities.enabled, t!(app, "Live Activities")));
    let updated = match parse_time(&device.updated_at) {
        Some(at) => t!(app, "Updated {date}", date = tr(app).date_time(at)),
        None => t!(app, "Update time unavailable"),
    };
    let small = |line: String| text(line).font(font::SMALL).color(c.text_muted).wrap();
    SettingsRow::new(format!("device-{}", device.device_id), device.label.clone())
        .description(format!("{platform}{}", version.unwrap_or_default()))
        .below(
            col()
                .w_full()
                .gap(6.0)
                .child(badges)
                .child(small(alerts(app, device)))
                .child(small(updated)),
        )
        .build(app)
}

fn alerts(app: &App, device: &Device) -> String {
    let on = &device.notifications;
    if !on.enabled {
        return t!(app, "Push notifications are disabled on this device.");
    }
    let kinds = [
        (on.notify_on_approval, t!(app, "approvals")),
        (on.notify_on_input, t!(app, "input requests")),
        (on.notify_on_completion, t!(app, "completions")),
        (on.notify_on_failure, t!(app, "failures")),
    ];
    let kinds: Vec<String> = kinds.into_iter().filter(|(on, _)| *on).map(|(_, it)| it).collect();
    if kinds.is_empty() {
        return t!(app, "Push notifications are enabled, but no alert types are selected.");
    }
    t!(app, "Alerts enabled for {alerts}.", alerts = kinds.join(", "))
}

fn connect(app: &App) -> El {
    let environments = app.get::<Environments>();
    let query = &environments.list;
    let section = SettingsSection::new("T3 Connect")
        .description(t!(
            app,
            "Environments registered to your account. Connections on this device are managed in Settings."
        ))
        .action(refresh_button(app, query.pending));
    let missing = placeholder(
        app,
        query,
        t!(app, "Loading environments…"),
        t!(app, "Could not load T3 Connect environments"),
    );
    let list = query.data.as_deref().unwrap_or_default();
    let rows: Vec<El> = match missing {
        Some(missing) => vec![missing],
        None if list.is_empty() => vec![
            Empty::new(t!(app, "No T3 Connect environments"))
                .description(t!(
                    app,
                    "Link an environment from its local Settings to make it available through T3 Connect."
                ))
                .icon(Icon::Server)
                .compact()
                .build(app),
        ],
        None => list.iter().map(|it| environment_row(app, environments, it)).collect(),
    };
    col()
        .w_full()
        .gap(16.0)
        .children(hosts::section(app))
        .children(stale(app, query))
        .child(section.rows(rows).build(app))
        .children(tunnel_meter(app))
}

fn environment_row(app: &App, state: &Environments, it: &LinkedEnvironment) -> El {
    let kind = match it.endpoint.provider_kind {
        ProviderKind::CloudflareTunnel => t!(app, "Managed tunnel"),
        _ => t!(app, "Activity publishing only"),
    };
    let line = match parse_time(&it.linked_at) {
        Some(at) => {
            let linked = t!(app, "Linked {date}", date = tr(app).date(at));
            format!("{linked} · {kind}")
        }
        None => kind,
    };
    let busy = state.deregistering.contains(&it.environment_id);
    let label = if busy { t!(app, "Deregistering…") } else { t!(app, "Deregister") };
    let id = it.environment_id.clone();
    let remove = Button::new(label)
        .key(format!("deregister-{id}"))
        .kind(ButtonKind::DangerOutline)
        .size(ButtonSize::Sm)
        .busy(busy)
        .on_press(move |app, tx| deregister(app, tx, &id))
        .build(app);
    SettingsRow::new(format!("environment-{}", it.environment_id), it.label.clone())
        .description(line)
        .control(remove)
        .build(app)
}

fn chat(app: &App) -> El {
    let query = &app.get::<Environments>().chat;
    let section = SettingsSection::new("T3 Chat")
        .description(t!(
            app,
            "Link a paid T3 Chat account for more T3 Connect tunnels: up to {pro} with Pro, {premier} with Premier.",
            pro = PRO_TUNNELS,
            premier = PREMIER_TUNNELS
        ))
        .action(refresh_button(app, query.pending));
    let missing =
        placeholder(app, query, t!(app, "Loading…"), t!(app, "Could not load T3 Chat link"));
    let content = match (missing, &query.data) {
        (Some(missing), _) => missing,
        (_, Some(chat)) if chat.available => chat_row(app, chat.link.as_ref()),
        _ => {
            let line = t!(app, "This T3 Connect server does not support T3 Chat linking.");
            let line = text(line).font(font::BODY).color(app.colors.text_muted).wrap();
            row().w_full().padding(16.0).child(line)
        }
    };
    let meter = query.data.as_ref().filter(|chat| chat.available).and_then(|_| meter(app, false));
    col()
        .w_full()
        .gap(16.0)
        .children(stale(app, query))
        .child(section.row(content).build(app))
        .children(meter)
}

fn chat_row(app: &App, link: Option<&ChatAccount>) -> El {
    let pages = app.get::<Pages>();
    let busy = pages.chat_busy;
    let Some(link) = link else {
        let line = if pages.chat_opened {
            t!(app, "Confirm on t3.chat, then select Refresh.")
        } else {
            t!(app, "You confirm the link on t3.chat.")
        };
        let label =
            if busy == Some("link") { t!(app, "Opening…") } else { t!(app, "Link T3 Chat") };
        let start = Button::new(label)
            .key("chat-link")
            .size(ButtonSize::Sm)
            .primary()
            .busy(busy.is_some())
            .on_press(start_chat);
        return SettingsRow::new("chat", t!(app, "Not linked"))
            .description(line)
            .control(start.build(app))
            .build(app);
    };
    let plan = match link.plan {
        Plan::Premier => {
            t!(app, "Premier · up to {premier} tunnels", premier = PREMIER_TUNNELS)
        }
        Plan::Pro => t!(
            app,
            "Pro · up to {pro} tunnels. Upgrade on T3 Chat to Premier for {premier}.",
            pro = PRO_TUNNELS,
            premier = PREMIER_TUNNELS
        ),
        Plan::Free => t!(app, "Upgrade on T3 Chat for more tunnels"),
    };
    let label = if busy == Some("unlink") { t!(app, "Unlinking…") } else { t!(app, "Unlink") };
    let stop = Button::new(label)
        .key("chat-unlink")
        .kind(ButtonKind::DangerOutline)
        .size(ButtonSize::Sm)
        .busy(busy.is_some())
        .on_press(|app, _| {
            state(app).chat_busy = Some("unlink");
            state(app).chat_opened = false;
            unlink_chat(app, |app| state(app).chat_busy = None);
        });
    let name = link.email.clone().unwrap_or_else(|| "T3 Chat".into());
    SettingsRow::new("chat", name).description(plan).control(stop.build(app)).build(app)
}

fn start_chat(app: &mut App, _: &mut Tx) {
    state(app).chat_busy = Some("link");
    link_chat(app, |app, opened| {
        state(app).chat_busy = None;
        state(app).chat_opened = opened;
    });
}

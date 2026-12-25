//! What the account has registered: its environments, whether they answer, and its tunnels.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use rune::{El, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::t;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Confirm, Toast, Tone, after, confirm, copy, font, notice,
    open_link, progress, settings_card, toast,
};

use crate::account::{AccountChanged, Query, account, ended, work};
use crate::clerk::Account;
use crate::failure::{Failure, PREMIER_TUNNELS, PRO_TUNNELS};
use crate::pages::{AccountPage, open_account};
use crate::relay::{ChatLink, LinkedEnvironment, Plan, ProviderKind, Reach};

const SUBSCRIPTION: &str = "https://t3.chat/settings/subscription";
/// Tunnels an account has without a paid T3 Chat plan.
const FREE_TUNNELS: u32 = 3;
/// Reach checks that may be out at once.
const CHECKS: usize = 4;

#[derive(Default)]
pub(crate) struct Environments {
    pub list: Query<Vec<LinkedEnvironment>>,
    pub reach: HashMap<String, Query<Reach>>,
    pub chat: Query<ChatLink>,
    pub deregistering: HashSet<String>,
    /// Someone wants to know which environments answer, once the list is here.
    check: bool,
}

pub(crate) fn register(app: &mut App) {
    app.insert(Environments::default());
    app.on::<AccountChanged>(|app, _, _| {
        *app.get_mut::<Environments>() = Environments::default();
        if account(app).is_some() {
            load(app);
        }
    });
}

fn state(app: &mut App) -> &mut Environments {
    app.get_mut::<Environments>()
}

/// What T3 Connect lists for the account, or nothing before it answered.
pub fn linked_environments(app: &App) -> &[LinkedEnvironment] {
    app.get::<Environments>().list.data.as_deref().unwrap_or_default()
}

/// Reads the account's environments and tunnel plan again.
pub fn refresh(app: &mut App, _: &mut Tx) {
    load(app);
}

fn load(app: &mut App) {
    if account(app).is_none() {
        return;
    }
    if state(app).list.start() {
        work(
            app,
            |client| client.environments(),
            |app, tx, result| {
                if let Err(failure) = &result
                    && ended(app, tx, failure)
                {
                    return;
                }
                let state = state(app);
                state.list.finish(result);
                let known: HashSet<&str> =
                    state.list.data.iter().flatten().map(|it| it.environment_id.as_str()).collect();
                state.reach.retain(|id, _| known.contains(id.as_str()));
                if std::mem::take(&mut state.check) {
                    check_reach(app);
                }
                tx.animated();
            },
        );
    }
    if state(app).chat.start() {
        work(app, |client| client.chat_link(), |app, _, result| state(app).chat.finish(result));
    }
}

/// Reads the list again, then asks whether each environment on it answers.
pub fn check_environments(app: &mut App, _: &mut Tx) {
    state(app).check = true;
    load(app);
}

/// Asks the relay whether each environment that can be connected to answers.
fn check_reach(app: &mut App) {
    let state = state(app);
    let tunnelled = state.list.data.iter().flatten().filter(|it| is_tunnelled(it));
    let ids: Vec<String> = tunnelled
        .filter(|it| state.reach.entry(it.environment_id.clone()).or_default().start())
        .map(|it| it.environment_id.clone())
        .collect();
    let mut lanes = vec![Vec::new(); CHECKS.min(ids.len())];
    for (index, id) in ids.into_iter().enumerate() {
        lanes[index % CHECKS].push(id);
    }
    for lane in lanes {
        check_next(app, lane);
    }
}

fn check_next(app: &App, mut lane: Vec<String>) {
    let Some(id) = lane.pop() else { return };
    let asked = id.clone();
    let check = move |client: &Arc<crate::relay::Client>| client.reach(&asked);
    work(app, check, move |app, _, result| {
        if let Some(reach) = state(app).reach.get_mut(&id) {
            reach.finish(result);
        }
        check_next(app, lane);
    });
}

pub(crate) fn is_tunnelled(environment: &LinkedEnvironment) -> bool {
    environment.endpoint.provider_kind != ProviderKind::Manual
}

/// Takes an environment off the account after asking.
pub fn deregister(app: &mut App, tx: &mut Tx, environment: &str) {
    let found = linked_environments(app).iter().find(|it| it.environment_id == environment);
    let Some(label) = found.map(|it| it.label.clone()) else { return };
    let id = environment.to_owned();
    let what = t!(app, "“{label}” will be removed from this account.", label = &label);
    let then = t!(
        app,
        "T3 Connect access will be revoked, any managed tunnel will be removed, and a host space will become available. Local connections on your devices are not changed."
    );
    let question = Confirm::new(t!(app, "Deregister server"))
        .body(format!("{what} {then}"))
        .action(t!(app, "Deregister"))
        .danger()
        .on_confirm(move |app, _| remove(app, id.clone()));
    confirm(app, tx, question);
}

fn remove(app: &mut App, id: String) {
    if !state(app).deregistering.insert(id.clone()) {
        return;
    }
    let asked = id.clone();
    let send = move |client: &Arc<crate::relay::Client>| client.deregister(&asked);
    work(app, send, move |app, tx, result| {
        state(app).deregistering.remove(&id);
        match result {
            Ok(()) => {
                if let Some(list) = &mut state(app).list.data {
                    list.retain(|it| it.environment_id != id);
                }
                let done = Toast::success(t!(app, "Server deregistered")).description(t!(
                    app,
                    "T3 Connect access was revoked and a host space is now available."
                ));
                toast(app, tx, done);
                app.emit(tx, LinksChanged);
            }
            Err(failure) => failed(app, tx, t!(app, "Could not deregister server"), &failure),
        }
        load(app);
        tx.animated();
    });
}

/// An environment was linked to or removed from the account here.
#[derive(Clone, Copy, Debug)]
pub struct LinksChanged;

/// An error toast. A trace id, when there is one, can be copied for a report.
pub(crate) fn failed(app: &mut App, tx: &mut Tx, title: String, failure: &Failure) {
    if ended(app, tx, failure) {
        return;
    }
    let mut message = Toast::error(title).description(failure.text(app));
    if let Some(trace) = failure.trace_id.clone() {
        let label = t!(app, "Copy trace ID");
        message = message.action(label, move |_, tx| copy(tx, trace.clone()));
    }
    toast(app, tx, message);
}

/// How to get more tunnels, when there is a way.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Upgrade {
    LinkChat,
    ToPro,
    ToPremier,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TunnelUsage {
    pub used: u32,
    pub limit: u32,
    pub upgrade: Option<Upgrade>,
}

fn limit_of(chat: &ChatLink) -> (u32, Option<Upgrade>) {
    if let Some(limit) = chat.max_tunnels_override {
        return (limit, None);
    }
    match &chat.link {
        _ if !chat.available => (FREE_TUNNELS, None),
        None => (FREE_TUNNELS, Some(Upgrade::LinkChat)),
        Some(account) => match account.plan {
            Plan::Premier => (PREMIER_TUNNELS, None),
            Plan::Pro => (PRO_TUNNELS, Some(Upgrade::ToPremier)),
            Plan::Free => (FREE_TUNNELS, Some(Upgrade::ToPro)),
        },
    }
}

/// `None` until both the environments and the plan are known.
pub fn tunnel_usage(app: &App) -> Option<TunnelUsage> {
    let state = app.get::<Environments>();
    let list = state.list.data.as_ref()?;
    let tunnel =
        |it: &&LinkedEnvironment| it.endpoint.provider_kind == ProviderKind::CloudflareTunnel;
    let (limit, upgrade) = limit_of(state.chat.data.as_ref()?);
    Some(TunnelUsage { used: list.iter().filter(tunnel).count() as u32, limit, upgrade })
}

fn upgrade_line(app: &App, upgrade: Upgrade) -> String {
    let (pro, premier) = (PRO_TUNNELS, PREMIER_TUNNELS);
    match upgrade {
        Upgrade::LinkChat => t!(
            app,
            "Link T3 Chat Pro for up to {pro} tunnels, or Premier for up to {premier}.",
            pro = pro,
            premier = premier
        ),
        Upgrade::ToPro => t!(
            app,
            "Upgrade to T3 Chat Pro for up to {pro} tunnels, or Premier for up to {premier}.",
            pro = pro,
            premier = premier
        ),
        Upgrade::ToPremier => {
            t!(app, "Upgrade to T3 Chat Premier for up to {premier} tunnels.", premier = premier)
        }
    }
}

fn upgrade_button(app: &App, upgrade: Upgrade) -> Button {
    let (label, key) = match upgrade {
        Upgrade::LinkChat => (t!(app, "Link T3 Chat"), "link-chat"),
        _ => (t!(app, "Upgrade on T3 Chat"), "upgrade-chat"),
    };
    Button::new(label).key(key).size(ButtonSize::Sm).on_press(move |app, tx| match upgrade {
        Upgrade::LinkChat => open_account(app, tx, AccountPage::Chat),
        _ => open_link(app, tx, SUBSCRIPTION),
    })
}

/// How many tunnels are in use, and how to get more once they run out.
pub fn tunnel_meter(app: &App) -> Option<El> {
    meter(app, true)
}

/// `offer_link` is off on the page that already has the button to link T3 Chat.
pub(crate) fn meter(app: &App, offer_link: bool) -> Option<El> {
    let usage = tunnel_usage_lines(app, offer_link)?;
    Some(settings_card(app).key("tunnels").w_full().padding(14.0).child(usage))
}

/// [`tunnel_meter`] without its card, for a row that is in one.
pub fn tunnel_usage_lines(app: &App, offer_link: bool) -> Option<El> {
    let usage = tunnel_usage(app)?;
    let c = &app.colors;
    let full = usage.used >= usage.limit;
    let color = if full { c.attention } else { c.accent };
    let label = t!(app, "{used} of {limit} tunnels in use", used = usage.used, limit = usage.limit);
    let bar = if usage.limit <= 10 {
        let slot = |index| {
            let fill = if index < usage.used { color } else { c.border };
            el().grow(1.0).h(4.0).radius(2.0).fill(fill)
        };
        row().w_full().gap(4.0).children((0..usage.limit).map(slot))
    } else {
        progress(app, label.clone(), usage.used as f32 / usage.limit as f32)
    };
    let more = usage.upgrade.filter(|it| full && (offer_link || *it != Upgrade::LinkChat));
    let more = more.map(|upgrade| {
        let line = text(upgrade_line(app, upgrade)).font(font::SMALL).color(c.text_muted).wrap();
        row()
            .w_full()
            .gap(12.0)
            .items_center()
            .child(line.grow(1.0).w(0.0))
            .child(upgrade_button(app, upgrade).build(app))
    });
    let title = text(label).font(font::SMALL_MEDIUM).color(c.text);
    Some(col().w_full().gap(10.0).child(title).child(bar).children(more))
}

/// Shown where turning a tunnel on failed because the account has none left.
pub fn tunnel_limit_notice(app: &App) -> El {
    let upgrade = tunnel_usage(app).and_then(|usage| usage.upgrade);
    let advice = match upgrade {
        Some(Upgrade::LinkChat) => {
            t!(app, "Switch to Tailscale or get more tunnels by linking your T3 Chat sub (sorry!)")
        }
        Some(_) => t!(
            app,
            "Switch to Tailscale or get more tunnels by upgrading your T3 Chat sub (sorry!)"
        ),
        None => {
            t!(app, "Switch to Tailscale or deregister an environment you no longer use (sorry!)")
        }
    };
    let title = t!(app, "You're out of tunnels (they cost us money).");
    let manage = Button::new(t!(app, "Manage tunnels"))
        .key("manage-tunnels")
        .kind(ButtonKind::Ghost)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| open_account(app, tx, AccountPage::Connect));
    let buttons = upgrade.map(|upgrade| upgrade_button(app, upgrade)).into_iter().chain([manage]);
    let buttons = row().gap(8.0).children(buttons.map(|button| button.build(app)));
    col()
        .key("tunnel-limit")
        .w_full()
        .gap(8.0)
        .child(notice(app, Tone::Warning, format!("{title} {advice}"), None))
        .child(buttons)
}

/// Opens t3.chat, where the person confirms the link.
pub(crate) fn link_chat(app: &mut App, done: impl FnOnce(&mut App, bool) + Send + 'static) {
    work(
        app,
        |client| client.start_chat_link(),
        move |app, tx, result| {
            done(app, result.is_ok());
            match result {
                Ok(url) => open_link(app, tx, &url),
                Err(failure) => failed(app, tx, t!(app, "Could not start linking"), &failure),
            }
        },
    );
}

pub(crate) fn unlink_chat(app: &mut App, done: impl FnOnce(&mut App) + Send + 'static) {
    work(
        app,
        |client| client.unlink_chat(),
        move |app, tx, result| {
            done(app);
            if let Err(failure) = result {
                failed(app, tx, t!(app, "Could not unlink T3 Chat"), &failure);
            }
            load(app);
        },
    );
}

/// Runs `then` every `every` while `wanted` holds and the same person stays signed in.
pub(crate) fn repeat(app: &App, every: Duration, wanted: fn(&App) -> bool, then: fn(&mut App)) {
    let Some(who) = account(app).map(|Account { id, .. }| id.clone()) else { return };
    after(app, every, move |app, _| {
        if account(app).is_some_and(|account| account.id == who) && wanted(app) {
            then(app);
            repeat(app, every, wanted, then);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relay::ChatAccount;

    #[test]
    fn the_plan_sets_the_tunnel_limit_and_the_way_to_more() {
        let link = |plan| ChatLink {
            available: true,
            link: Some(ChatAccount { email: None, plan }),
            max_tunnels_override: None,
        };
        let none = ChatLink { available: true, ..ChatLink::default() };
        let cases = [
            (ChatLink::default(), (3, None)),
            (none.clone(), (3, Some(Upgrade::LinkChat))),
            (link(Plan::Free), (3, Some(Upgrade::ToPro))),
            (link(Plan::Pro), (10, Some(Upgrade::ToPremier))),
            (link(Plan::Premier), (100, None)),
            (ChatLink { max_tunnels_override: Some(25), ..none }, (25, None)),
        ];
        for (chat, expected) in cases {
            assert_eq!(limit_of(&chat), expected, "{chat:?}");
        }
    }
}

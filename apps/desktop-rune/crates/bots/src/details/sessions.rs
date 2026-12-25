//! The sessions a bot started or watches, and the helpers it handed work to.

use rune::{El, Tx, col, el, row, text};
use serde_json::json;
use t3_core::{App, ThreadRef};
use t3_prefs::{Arg, server, t, t_in, tr};
use t3_store::{ModelSelection, Status, Store, Subagent};
use t3_ui::{Button, ButtonKind, ButtonSize, Icon, font, icon, motion, text_button};

use super::{
    details, details_mut, now, opens, row_actions, row_button, section, set_saving, small,
};
use crate::data::{BotRef, change, thread_of};
use crate::list::{Shown, phrase, sessions_of};
use crate::model::{Bot, BotSession};
use crate::rules::{self, SessionStatus};
use crate::{composer, copy, dialogs, events};

const SHOWN: usize = 3;
const HELPERS: usize = 10;

pub fn view(app: &App, at: &BotRef, bot: &Bot) -> El {
    let c = &app.colors;
    let mut sessions = sessions_of(app, at, bot);
    // Who waits for the user, then who works, then the newest.
    sessions.sort_by_key(|it| match it.status {
        SessionStatus::NeedsYou => 0,
        SessionStatus::Working => 1,
        _ => 2,
    });
    let all = details(app).all_sessions;
    let helpers = helpers(app, at, bot);
    let has_more = !sessions.is_empty() || !helpers.is_empty() || bot.watches_machine();
    let toggle = has_more.then(|| {
        let words = if all { "Show less" } else { "Show all" };
        text_button(app, "all", &t(app, words, &[]), |app: &mut App, tx: &mut Tx| {
            let details = details_mut(app);
            details.all_sessions = !details.all_sessions;
            tx.animated();
        })
    });
    let body = col().w_full();
    let body = if all && has_more {
        let watches = bot.watches_machine().then(|| watches_machine(app, at));
        let rows = sessions.iter().map(|shown| full(app, at, bot, shown));
        let helpers = helpers.into_iter().take(HELPERS).map(|helper| helper_row(app, at, helper));
        body.children(watches).children(rows).children(helpers)
    } else if sessions.is_empty() {
        body.child(none(app))
    } else {
        // Those that wait for the user are right above, so they only fill in for no others.
        let calm = |it: &&Shown| it.status != SessionStatus::NeedsYou;
        let waits = !sessions.iter().any(|it| calm(&it));
        let rows = sessions.iter().filter(|it| waits || calm(it));
        body.children(rows.take(SHOWN).enumerate().map(|(index, shown)| {
            let session = shown.session;
            // What it was for matters while it lasts.
            let lasts = matches!(shown.status, SessionStatus::NeedsYou | SessionStatus::Working);
            let goal = session.goal.clone().filter(|_| lasts);
            let parts = [Some(phrase(app, at, shown)), goal, session.machine.clone()];
            let parts: Vec<_> =
                parts.into_iter().flatten().filter(|part| !part.is_empty()).collect();
            let activity = rules::live_activity(app, at, session).map(|it| &**it);
            let line = now::line(
                app,
                format!("session-{}", session.thread_id),
                events::session_mark(app, shown.status, activity),
                shown.title.clone(),
                Some((parts.join(" · "), c.text_muted)),
                Some(rules::session_ref(at, session)),
            );
            let thread = app.get::<Store>().thread(&rules::session_ref(at, session));
            let ended = thread.and_then(|it| it.latest_run_completed_at).filter(|_| !lasts);
            let ended = ended.map(|ended| tr(app).ago_short(ended.0, t3_prefs::now_ms()));
            let ended = ended.map(|ended| text(ended).font(font::SMALL).color(c.text_faint));
            motion::list_item(line.children(ended), index)
        }))
    };
    section(app, "sessions", t(app, "Sessions", &[]), toggle).child(body)
}

fn none(app: &App) -> El {
    let start = Button::new(t(app, "Start a session", &[]))
        .key("start")
        .kind(ButtonKind::GhostMuted)
        .lead(Icon::Plus)
        .size(ButtonSize::Xs)
        .on_press(|app: &mut App, tx: &mut Tx| {
            let context = "start of a message to a bot; a project's name follows";
            let words = t_in(app, context, "Start a session in ", &[]);
            composer::write(app, tx, &words);
        });
    let words = small(app, t(app, "No sessions yet", &[]));
    col().gap(4.0).child(el().px(8.0).child(words)).child(row().child(start.build(app)))
}

fn watches_machine(app: &App, at: &BotRef) -> El {
    let c = &app.colors;
    let to = at.clone();
    let off = t_in(app, "verb, stops a bot watching every session", "Turn off", &[]);
    let off = Button::new(off)
        .key("turn-off")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .disabled(details(app).saving.contains("watch-all"))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            set_saving(app, tx, "watch-all", true);
            let payload = json!({ "watchAll": "off" });
            change(app, &to, "bots.update", payload, "Could not stop watching", |app, tx, _| {
                set_saving(app, tx, "watch-all", false);
            });
        });
    row()
        .key("watch-all")
        .w_full()
        .min_h(32.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(icon(Icon::Eye, 14.0).color(c.text_muted))
        .child(small(app, t(app, "Follows every session on this machine", &[])).grow(1.0).shrink())
        .child(off.build(app))
}

/// A model as its provider names it.
fn model_label(app: &App, environment: &str, instance: &str, model: &str) -> String {
    let provider = server::provider(app, environment, instance);
    let listed = provider.and_then(|it| it.models.iter().find(|it| it.slug == model));
    listed.map_or(model, |it| it.short_name.as_ref().unwrap_or(&it.name)).to_owned()
}

/// Two lines about a session and what can be done with it.
fn entry(
    app: &App,
    key: String,
    mark: El,
    title: String,
    open: Option<ThreadRef>,
    facts: Vec<String>,
    actions: Vec<Button>,
) -> El {
    let c = &app.colors;
    let name = match open {
        Some(thread) => opens(app, title, font::ROW, c.text, events::open_thread(thread)),
        None => text(title).font(font::ROW).color(c.text).truncate(),
    };
    let facts = facts.join(" · ");
    let actions = actions.into_iter().map(|button| button.build(app)).collect();
    let actions = row_actions(&key, actions);
    row()
        .key(key)
        .hover_group()
        .w_full()
        .min_h(44.0)
        .pl(8.0)
        .pr(4.0)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .child(mark)
        .child(col().min_w(0.0).grow(1.0).child(name).child(
            text(facts.clone()).font(font::SMALL).color(c.text_muted).truncate().help(facts),
        ))
        .child(actions)
}

fn full(app: &App, at: &BotRef, bot: &Bot, shown: &Shown) -> El {
    let session: &BotSession = shown.session;
    let thread = rules::session_ref(at, session);
    let live = app.get::<Store>().thread(&thread);
    // Without that machine here, only the bot's own machine says that the session is at work.
    let out_of_reach = live.is_none() && session.activity.is_some() && session.machine.is_some();
    let model = live.map(|live| {
        let ModelSelection { instance_id, model, .. } = &live.model_selection;
        model_label(app, &thread.environment, instance_id, model)
    });
    let follow_ups = (session.watching && session.follow_ups_today > 0).then(|| {
        let count = [("count", Arg::from(i64::from(session.follow_ups_today)))];
        let words = if session.follow_ups_today == 1 {
            "{count} follow-up today"
        } else {
            "{count} follow-ups today"
        };
        t(app, words, &count)
    });
    let stop_there = session
        .machine
        .clone()
        .filter(|_| out_of_reach)
        .map(|machine| t(app, "Stop it on {machine}", &[("machine", Arg::from(machine))]));
    let goal = session.goal.clone().filter(|_| session.watching);
    let status = Some(copy::session_status(app, shown.status));
    let facts = [status, session.machine.clone(), model, stop_there, goal, follow_ups];
    let facts = facts.into_iter().flatten().filter(|fact| !fact.is_empty()).collect();

    let mut actions = Vec::new();
    if session.watching {
        let (bot_id, edited) = (at.clone(), thread.clone());
        let label = t(app, "Edit goal", &[]);
        actions.push(row_button("goal", Icon::Pencil, label, ButtonKind::GhostMuted).on_press(
            move |app: &mut App, tx: &mut Tx| {
                dialogs::watch::open(app, tx, &edited, Some(&bot_id));
            },
        ));
        let (from, id) = (at.clone(), session.thread_id.clone());
        let key = format!("watch-{id}");
        let label = t(app, "Stop watching", &[]);
        actions.push(
            row_button("unwatch", Icon::EyeOff, label, ButtonKind::GhostMuted)
                .disabled(details(app).saving.contains(&key))
                .on_press(move |app: &mut App, tx: &mut Tx| {
                    set_saving(app, tx, &key, true);
                    let (payload, key) = (json!({ "threadId": id }), key.clone());
                    let failed = "Could not stop watching";
                    change(app, &from, "bots.stopWatching", payload, failed, move |app, tx, _| {
                        set_saving(app, tx, &key, false);
                    });
                }),
        );
    }
    if live.is_some() && shown.status == SessionStatus::Working {
        let stopped = thread.clone();
        actions.push(stop(app).on_press(move |app: &mut App, tx: &mut Tx| {
            t3_store::interrupt(app, tx, &stopped, None, |app: &mut App, tx: &mut Tx, done| {
                if let Err(error) = done {
                    copy::say_failed(app, tx, "Could not stop the session", &error);
                }
            });
        }));
    }
    let _ = bot;
    let activity = rules::live_activity(app, at, session).map(|it| &**it);
    let mark = events::session_mark(app, shown.status, activity);
    let key = format!("full-{}", session.thread_id);
    entry(app, key, mark, shown.title.clone(), Some(thread), facts, actions)
}

fn stop(app: &App) -> Button {
    Button::new(t_in(app, "verb, stops a running session", "Stop", &[]))
        .key("stop")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
}

fn helpers<'a>(app: &'a App, at: &BotRef, bot: &Bot) -> Vec<&'a Subagent> {
    let detail = app.get::<Store>().detail(&thread_of(at, bot));
    let mut helpers: Vec<_> = detail.iter().flat_map(|detail| &detail.subagents).collect();
    helpers.sort_by_key(|helper| std::cmp::Reverse(helper.started_at.map(|at| at.0)));
    helpers
}

fn helper_row(app: &App, at: &BotRef, helper: &Subagent) -> El {
    let c = &app.colors;
    let status = match helper.status {
        status if status.is_active() => Some(SessionStatus::Working),
        Status::Completed => Some(SessionStatus::Done),
        Status::Idle => None,
        Status::Failed => Some(SessionStatus::Failed),
        _ => Some(SessionStatus::Stopped),
    };
    let model = helper
        .executed_model
        .as_ref()
        .or(helper.model.as_ref())
        .map(|model| model_label(app, &at.environment, &helper.provider_instance_id, model));
    let kind = t_in(app, "a child agent a bot handed work to", "Helper", &[]);
    let status_words = status.map(|status| copy::session_status(app, status));
    let facts = [Some(kind), status_words, model].into_iter().flatten().collect();
    let mark = match status {
        Some(status) if status != SessionStatus::Working => events::session_mark(app, status, None),
        _ => el().child(icon(Icon::CornerDownRight, 14.0).color(c.text_muted)),
    };
    let actions = helper.status.is_active().then(|| {
        let (at, id) = (at.clone(), helper.id.clone());
        stop(app).on_press(move |app: &mut App, tx: &mut Tx| {
            let Some(thread) = crate::data::bot(app, &at).map(|bot| thread_of(&at, bot)) else {
                return;
            };
            let detail = app.get::<Store>().detail(&thread);
            let helper = detail.and_then(|it| it.subagents.iter().find(|it| it.id == id)).cloned();
            let Some(helper) = helper else { return };
            t3_store::stop_subagent(
                app,
                tx,
                &thread,
                &helper,
                |app: &mut App, tx: &mut Tx, done| {
                    if let Err(error) = done {
                        copy::say_failed(app, tx, "Could not stop the session", &error);
                    }
                },
            );
        })
    });
    let title = now::helper_title(app, helper);
    let open = now::helper_thread(at, helper);
    let key = format!("helper-{}", helper.id);
    entry(app, key, mark, title, open, facts, actions.into_iter().collect())
}

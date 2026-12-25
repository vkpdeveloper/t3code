//! Shows a thread's news: sound, toast in the window, system notification, badge.

use rune::{AppHandle, Taskbar, Tx};
use rune_notify::{Click, Identity, Notification};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_prefs::client::{self, NotificationMode};
use t3_prefs::t;
use t3_store::{Id, ThreadStatus, Timestamp};
use t3_ui::{Toast, dismiss_toast, toast};

use super::answer::{self, Answer, Ask, Waiting};
use super::gate::Kind;
use super::{Notices, Pending};
use crate::sound::{self, Sound};
use crate::window::Window;

const TOAST: &str = "thread-notice";

pub(crate) fn configure(app: rune::App<App>) -> rune::App<App> {
    if rune::is_headless() {
        return app;
    }
    let identity = Identity::new(crate::links::app_id(), crate::window::NAME)
        .icon_name(crate::links::app_id());
    // On Windows the installer registers the identity; elsewhere this only names the sender.
    let known = if cfg!(windows) {
        rune_notify::adopt(&identity)
    } else {
        rune_notify::register(&identity)
    };
    if known.is_ok() {
        let handle: AppHandle<App> = app.handle();
        rune_notify::on_click(move |click: Click| {
            let (Some(environment), Some(thread)) = (click.get("environment"), click.get("thread"))
            else {
                return;
            };
            let thread = ThreadRef { environment: environment.into(), thread: thread.into() };
            if let Some(answer) = Answer::of(&click) {
                return handle.update(move |app: &mut App, tx: &mut Tx| {
                    withdraw(app, &thread);
                    answer.send(app, tx, &thread);
                });
            }
            match click.activation_token() {
                Some(token) => handle.activate(token),
                None => handle.focus(),
            }
            handle.update(move |app: &mut App, tx: &mut Tx| {
                withdraw(app, &thread);
                crate::links::show_thread(app, tx, thread);
            });
        });
    }
    app
}

fn is_on_screen(app: &App, thread: &ThreadRef) -> bool {
    matches!(app.front_route(), Route::Thread(open) if open == thread)
}

fn title(kind: Kind, status: ThreadStatus) -> &'static str {
    match (kind, status) {
        (Kind::Completion, _) => "Thread completed",
        (_, ThreadStatus::Approval) => "Approval needed",
        (_, ThreadStatus::Limited) => "Usage limit reached",
        (_, ThreadStatus::Failed) => "Thread failed",
        (_, ThreadStatus::Request) => "Guest request",
        _ => "Input needed",
    }
}

#[expect(clippy::too_many_arguments, reason = "all of it is about one notice")]
pub(super) fn present(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    kind: Kind,
    status: ThreadStatus,
    body: String,
    visited: Option<Timestamp>,
    request: Option<Id>,
) {
    let settings = client::settings(app);
    // Only toasts have their own setting. This one quiets finished turns everywhere else.
    let quiet = kind == Kind::Completion && settings.notifications_only_when_needed;
    let mode = if quiet { NotificationMode::Off } else { settings.notification_mode };
    let toasts = settings.in_app_notifications_enabled;
    if matches!(mode, NotificationMode::Sound | NotificationMode::NotificationsAndSound) {
        let sound = if kind == Kind::Completion { Sound::Completion } else { Sound::Input };
        sound::play(app, sound);
    }
    let title = t(app, title(kind, status), &[]);
    if app.get::<Window>().focused {
        if toasts && !is_on_screen(app, thread) {
            show_toast(app, tx, thread, kind, status, title, body);
        }
        return;
    }
    let system =
        matches!(mode, NotificationMode::Notifications | NotificationMode::NotificationsAndSound);
    if system && !rune::is_headless() {
        match (kind, status, request) {
            (Kind::Completion, ..) => post(app, thread, &title, body, visited, &Ask::Message),
            (_, ThreadStatus::Approval | ThreadStatus::Input, Some(request)) => {
                let thread = thread.clone();
                let waiting = Waiting { thread, request, title, body, visited, ticket: 0 };
                answer::post_when_known(app, waiting);
            }
            _ => post(app, thread, &title, body, visited, &Ask::Nothing),
        }
    }
}

fn show_toast(
    app: &mut App,
    tx: &mut Tx,
    thread: &ThreadRef,
    kind: Kind,
    status: ThreadStatus,
    title: String,
    body: String,
) {
    let notice = match (kind, status) {
        (Kind::Completion, _) => Toast::success(title),
        (_, ThreadStatus::Failed) => Toast::error(title),
        _ => Toast::warning(title),
    };
    let target = thread.clone();
    let notice = notice.key(TOAST).description(body).action(
        t(app, "Open thread", &[]),
        move |app: &mut App, tx: &mut Tx| {
            app.emit(tx, Navigate(Route::Thread(target.clone())));
        },
    );
    app.get_mut::<Notices>().toast = Some(thread.clone());
    toast(app, tx, notice);
}

pub(super) fn close_toast(app: &mut App, tx: &mut Tx) {
    if app.get_mut::<Notices>().toast.take().is_some() {
        dismiss_toast(app, tx, TOAST);
    }
}

/// Windows drops a notification whose tag is as long as an environment and thread id.
fn tag(thread: &ThreadRef) -> String {
    let key = format!("{}:{}", thread.environment, thread.thread);
    let hash = key.encode_utf16().fold(0xcbf2_9ce4_8422_2325_u64, |hash, unit| {
        (hash ^ u64::from(unit)).wrapping_mul(0x100_0000_01b3)
    });
    format!("{hash:016x}")
}

pub(super) fn post(
    app: &mut App,
    thread: &ThreadRef,
    title: &str,
    body: String,
    visited: Option<Timestamp>,
    ask: &Ask,
) {
    let body = ask.body(app, body);
    let notices = app.get_mut::<Notices>();
    notices.posted += 1;
    // Withdrawing the earlier banner must not take its replacement with it.
    let id = format!("{}-{}", tag(thread), notices.posted);
    let notification = Notification::new(&id, title)
        .body(body)
        .info("environment", &*thread.environment)
        .info("thread", &*thread.thread)
        .sound(false);
    let notification = ask.add_to(app, notification);
    let notices = app.get_mut::<Notices>();
    if !rune_notify::post(&notification) {
        return;
    }
    if let Some(earlier) = notices.pending.insert(thread.clone(), Pending { id, visited }) {
        rune_notify::remove(&[&earlier.id]);
    }
    notices.badged.insert(thread.clone());
    show_badge(app);
}

fn show_badge(app: &App) {
    if rune::is_headless() {
        return;
    }
    let count = app.get::<Notices>().badged.len() as u32;
    if let Some(window) = &app.get::<Window>().handle {
        let badge = match count {
            0 => Taskbar::new(),
            _ => Taskbar::new().badge(count, title_of_badge(app, count)),
        };
        window.set_taskbar(badge);
    }
}

fn title_of_badge(app: &App, count: u32) -> String {
    t(app, "{count} notifications", &[("count", count.into())])
}

fn withdraw(app: &mut App, thread: &ThreadRef) {
    let notices = app.get_mut::<Notices>();
    if let Some(pending) = notices.pending.remove(thread) {
        rune_notify::remove(&[&pending.id]);
    }
    if notices.badged.remove(thread) {
        show_badge(app);
    }
}

pub(super) fn opened(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if app.get::<Notices>().toast.as_ref() == Some(thread) {
        close_toast(app, tx);
    }
    withdraw(app, thread);
}

/// The thread was read somewhere, perhaps on a phone, so its notification is old.
pub(super) fn visited(app: &mut App, thread: &ThreadRef, at: Option<Timestamp>) {
    let stale =
        app.get::<Notices>().pending.get(thread).is_some_and(|pending| at > pending.visited);
    if stale {
        withdraw(app, thread);
    }
}

pub(crate) fn forget_all(app: &mut App) {
    let notices = app.get_mut::<Notices>();
    let pending = std::mem::take(&mut notices.pending);
    let ids: Vec<&str> = pending.values().map(|pending| pending.id.as_str()).collect();
    if !ids.is_empty() {
        rune_notify::remove(&ids);
    }
    clear_badge(app);
}

fn clear_badge(app: &mut App) {
    let badged = &mut app.get_mut::<Notices>().badged;
    if !badged.is_empty() {
        badged.clear();
        show_badge(app);
    }
}

pub(crate) fn window_focused(app: &mut App) {
    // macOS may focus the app before a banner is fully delivered, and withdrawing it then leaves
    // an empty one behind.
    if cfg!(target_os = "macos") {
        clear_badge(app);
    } else {
        forget_all(app);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_short_and_tells_threads_apart() {
        let thread = |id: &str| ThreadRef { environment: "env".into(), thread: id.into() };
        assert_eq!(tag(&thread("a")).len(), 16);
        assert_ne!(tag(&thread("a")), tag(&thread("b")));
    }
}

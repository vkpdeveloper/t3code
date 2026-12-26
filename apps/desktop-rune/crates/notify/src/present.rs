//! Shows a thread's news: sound, toast in the window, system notification, badge.

use rune::{AppHandle, Taskbar, Tx};
use rune_notify::{Click, Identity, Notification, NotificationImage};
use t3_bots::notices::{self, Ask as BotAsk, Need, News};
use t3_core::intent::Navigate;
use t3_core::{App, Route, ThreadRef};
use t3_desktop::{Sound, app_id, is_focused, play_sound, set_taskbar, show_thread};
use t3_prefs::client::{self, NotificationMode};
use t3_prefs::t;
use t3_store::{ThreadStatus, Timestamp};
use t3_ui::{Toast, dismiss_toast, toast};

use super::answer::{self, Answer, Ask, Banner, Waiting};
use super::gate::Kind;
use super::{From, Notice, Notices, Pending};

const TOAST: &str = "thread-notice";

pub fn configure(app: rune::App<App>) -> rune::App<App> {
    if rune::is_headless() {
        return app;
    }
    let identity = Identity::new(app_id(), t3_desktop::NAME).icon_name(app_id());
    // On Windows the installer registers the identity; elsewhere this only names the sender.
    let known = if cfg!(windows) {
        rune_notify::adopt(&identity)
    } else {
        rune_notify::register(&identity)
    };
    if known.is_ok() {
        // Linux loses what is posted before this has reached the desktop's notifier.
        rune_notify::prepare();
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
                show_thread(app, tx, thread);
            });
        });
    }
    app
}

fn is_on_screen(app: &App, thread: &ThreadRef) -> bool {
    match app.front_route() {
        Route::Thread(open) => open == thread,
        Route::Page("bots") => notices::chat_on_screen(app) == Some(thread),
        _ => false,
    }
}

/// Whether a bot has told of this request, in the window or in a notification.
pub(super) fn is_told(app: &App, thread: &ThreadRef, request: &str) -> bool {
    let all = app.get::<Notices>();
    let pending = all.pending.get(thread).and_then(|pending| pending.request.as_deref());
    let waits = |waiting: &Waiting| &*waiting.request == request && waiting.banner.pet.is_some();
    pending == Some(request) || all.waiting.iter().any(waits) || notices::is_asking(app, request)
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

pub(super) fn present(app: &mut App, tx: &mut Tx, notice: Notice) {
    let Notice { thread, kind, visited, request, from } = notice;
    let settings = client::settings(app);
    // Only toasts have their own setting. This one quiets finished turns everywhere else.
    let quiet = kind == Kind::Completion && settings.notifications_only_when_needed;
    let mode = if quiet { NotificationMode::Off } else { settings.notification_mode };
    let toasts = settings.in_app_notifications_enabled;
    if matches!(mode, NotificationMode::Sound | NotificationMode::NotificationsAndSound) {
        let sound = if kind == Kind::Completion { Sound::Completion } else { Sound::Input };
        play_sound(app, sound);
    }
    let system =
        matches!(mode, NotificationMode::Notifications | NotificationMode::NotificationsAndSound)
            && !rune::is_headless();
    let focused = is_focused(app);
    let (status, body) = match from {
        From::Bot(news) if !focused => {
            if system {
                post_from_bot(app, thread, visited, &news);
            }
            return;
        }
        From::Bot(news) => {
            let read = is_on_screen(app, &news.chat) || is_on_screen(app, &thread);
            if toasts && !read {
                close_toast(app, tx);
                notices::show(app, tx, *news);
            }
            return;
        }
        From::Thread { status, title } => (status, title),
    };
    let title = t(app, title(kind, status), &[]);
    if focused {
        if toasts && !is_on_screen(app, &thread) {
            show_toast(app, tx, &thread, kind, status, title, body);
        }
        return;
    }
    if system {
        let banner = Banner { thread, title, body, visited, pet: None };
        match (kind, status, request) {
            (Kind::Completion, ..) => post(app, banner, &Ask::Message),
            (_, ThreadStatus::Approval | ThreadStatus::Input, Some(request)) => {
                answer::post_when_known(app, Waiting { banner, request, detail: None, ticket: 0 });
            }
            _ => post(app, banner, &Ask::Nothing),
        }
    }
}

/// Under the bot's name and pet. What it asks is answered by the same rules as in any thread: a
/// notification says no, and yes needs the app, where all of the request shows.
fn post_from_bot(app: &mut App, thread: ThreadRef, visited: Option<Timestamp>, news: &News) {
    let detail = news.detail(app);
    let body = news.summary(app);
    let pet = Some(news.pet.clone());
    let mut banner = Banner { thread, title: news.name.clone(), body, visited, pet };
    if matches!(news.need, Some(Need::Approval | Need::Question))
        && let Some(request) = news.request.clone()
        && news.asked_in.as_ref() == Some(&banner.thread)
    {
        return answer::post_when_known(app, Waiting { banner, request, detail, ticket: 0 });
    }
    if let Some(detail) = detail {
        banner.body = format!("{}\n{detail}", banner.body);
    }
    let bot = news.bot().clone();
    let ask = match news.ask(app) {
        Some(BotAsk::Card(card)) => Ask::Card { bot, card },
        Some(BotAsk::Retry(run)) => Ask::Retry { bot, run },
        _ if news.need.is_some() => Ask::Nothing,
        _ => Ask::Message,
    };
    post(app, banner, &ask);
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
    notices::make_room(app, tx);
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

pub(super) fn post(app: &mut App, banner: Banner, ask: &Ask) {
    let Banner { thread, title, body, visited, pet } = banner;
    let body = ask.body(app, body);
    let notices = app.get_mut::<Notices>();
    notices.posted += 1;
    // Withdrawing the earlier banner must not take its replacement with it.
    let id = format!("{}-{}", tag(&thread), notices.posted);
    let mut notification = Notification::new(&id, title)
        .body(body)
        .info("environment", &*thread.environment)
        .info("thread", &*thread.thread)
        .sound(false);
    if let Some((side, pixels)) = pet.as_deref().and_then(t3_bots::portrait) {
        notification = notification.avatar(NotificationImage::rgba(side, side, pixels));
    }
    let notification = ask.add_to(app, notification);
    if !rune_notify::post(&notification) {
        return;
    }
    let request = ask.request().filter(|_| pet.is_some()).cloned();
    let notices = app.get_mut::<Notices>();
    if let Some(earlier) = notices.pending.insert(thread.clone(), Pending { id, visited, request })
    {
        rune_notify::remove(&[&earlier.id]);
    }
    notices.badged.insert(thread);
    show_badge(app);
}

fn show_badge(app: &App) {
    if rune::is_headless() {
        return;
    }
    let count = app.get::<Notices>().badged.len() as u32;
    let badge = match count {
        0 => Taskbar::new(),
        _ => Taskbar::new().badge(count, title_of_badge(app, count)),
    };
    set_taskbar(app, badge);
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

pub(super) fn forget_all(app: &mut App) {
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

pub(super) fn window_focused(app: &mut App) {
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

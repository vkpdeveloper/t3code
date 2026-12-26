use std::rc::Rc;
use std::time::{Duration, Instant};

use rune::{Cx, Drag, El, LiveRegion, Phase, Transition, Tx, col, el, row, text};
use t3_core::{App, Route, ThreadRef};

use crate::actions::{after, copy_marked, is_copied};
use crate::badge::Tone;
use crate::button::{Button, ButtonKind, ButtonSize, Handler};
use crate::icons::{Icon, icon};
use crate::menu::surface;
use crate::state::Ui;
use crate::{font, motion};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Warning,
    Error,
    Loading,
}

type Content = Rc<dyn Fn(&App) -> El>;

/// A message in the corner. Pass it to [`toast`].
///
/// ```ignore
/// toast(app, tx, Toast::loading("Creating worktree").key("worktree"));
/// // later, in place of the first
/// toast(app, tx, Toast::success("Worktree ready").key("worktree").action("Open", open));
/// ```
#[derive(Clone)]
#[must_use]
pub struct Toast {
    key: Option<String>,
    kind: ToastKind,
    title: String,
    description: Option<String>,
    details: Option<String>,
    actions: Vec<(String, Handler)>,
    duration: Option<Duration>,
    persistent: bool,
    thread: Option<ThreadRef>,
    content: Option<Content>,
}

impl Toast {
    pub fn new(kind: ToastKind, title: impl Into<String>) -> Self {
        Self {
            key: None,
            kind,
            title: title.into(),
            description: None,
            details: None,
            actions: Vec::new(),
            duration: None,
            persistent: false,
            thread: None,
            content: None,
        }
    }

    pub fn info(title: impl Into<String>) -> Self {
        Self::new(ToastKind::Info, title)
    }

    pub fn success(title: impl Into<String>) -> Self {
        Self::new(ToastKind::Success, title)
    }

    pub fn warning(title: impl Into<String>) -> Self {
        Self::new(ToastKind::Warning, title)
    }

    pub fn error(title: impl Into<String>) -> Self {
        Self::new(ToastKind::Error, title)
    }

    /// Stays until it is replaced or dismissed. Give it a key.
    pub fn loading(title: impl Into<String>) -> Self {
        Self::new(ToastKind::Loading, title)
    }

    /// A toast with the same key is updated in place.
    pub fn key(mut self, key: impl Into<String>) -> Self {
        self.key = Some(key.into());
        self
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// Long text behind "Show details".
    pub fn details(mut self, text: impl Into<String>) -> Self {
        self.details = Some(text.into());
        self
    }

    /// Adds a button. Pressing it also dismisses the toast.
    pub fn action(
        mut self,
        label: impl Into<String>,
        run: impl Fn(&mut App, &mut Tx) + 'static,
    ) -> Self {
        self.actions.push((label.into(), Rc::new(run)));
        self
    }

    pub fn duration(mut self, duration: Duration) -> Self {
        self.duration = Some(duration);
        self
    }

    /// Stays until dismissed.
    pub fn persistent(mut self) -> Self {
        self.persistent = true;
        self
    }

    /// Shows it only while this thread is on screen.
    pub fn thread(mut self, thread: ThreadRef) -> Self {
        self.thread = Some(thread);
        self
    }

    /// Draws this in place of the icon, words and buttons. The title is still read out.
    pub fn content(mut self, draw: impl Fn(&App) -> El + 'static) -> Self {
        self.content = Some(Rc::new(draw));
        self
    }

    fn lifetime(&self) -> Option<Duration> {
        let asks = self.kind == ToastKind::Error && !self.actions.is_empty();
        if self.persistent || self.kind == ToastKind::Loading || (asks && self.duration.is_none()) {
            return None;
        }
        let usual = if self.kind == ToastKind::Error { 10 } else { 5 };
        Some(self.duration.unwrap_or(Duration::from_secs(usual)))
    }

    fn visible(&self, app: &App) -> bool {
        self.thread.as_ref().is_none_or(|own| matches!(&app.route, Route::Thread(at) if at == own))
    }
}

struct Item {
    key: String,
    toast: Toast,
    /// Time left when its clock last started; `None` stays.
    left: Option<Duration>,
    since: Instant,
    /// Goes up whenever the clock stops or restarts, so an older timer finds itself out of date.
    turn: u64,
    /// Ran out while the window was in the background.
    waiting: bool,
    more: bool,
    /// How far a swipe has pulled it, to the right and up.
    pulled: [f32; 2],
}

#[derive(Default)]
pub(crate) struct Toasts {
    items: Vec<Item>,
    shown: u64,
    held: bool,
}

/// Shows a toast. Callable from any handler and from `AppHandle::update`.
pub fn toast(app: &mut App, tx: &mut Tx, toast: Toast) {
    let toasts = &mut app.get_mut::<Ui>().toasts;
    toasts.shown += 1;
    let key = toast.key.clone().unwrap_or_else(|| format!("toast-{}", toasts.shown));
    // One that only counts on is not read out again.
    if toasts.item(&key).is_none_or(|item| item.toast.title != toast.title) {
        tx.announce(&toast.title, LiveRegion::Polite);
    }
    toasts.put(&key, toast);
    let held = toasts.held;
    if !held {
        run_clock(app, &key);
    }
    tx.animated();
}

pub fn is_toast_shown(app: &App, key: &str) -> bool {
    app.get::<Ui>().toasts.items.iter().any(|item| item.key == key)
}

/// Stops a toast's clock, for one the user is writing in.
pub fn toast_stays(app: &mut App, key: &str) {
    if let Some(item) = app.get_mut::<Ui>().toasts.item(key) {
        item.left = None;
        item.turn += 1;
        item.waiting = false;
    }
}

pub fn dismiss_toast(app: &mut App, tx: &mut Tx, key: &str) {
    let toasts = &mut app.get_mut::<Ui>().toasts;
    toasts.items.retain(|item| item.key != key);
    // The pointer cannot leave a stack that is gone.
    toasts.held &= !toasts.items.is_empty();
    tx.animated();
}

impl Toasts {
    fn put(&mut self, key: &str, toast: Toast) {
        let left = toast.lifetime();
        if let Some(item) = self.items.iter_mut().find(|item| item.key == key) {
            item.toast = toast;
            item.left = left;
            item.turn += 1;
            item.waiting = false;
            item.since = Instant::now();
            return;
        }
        self.items.push(Item {
            key: key.to_owned(),
            toast,
            left,
            since: Instant::now(),
            turn: 0,
            waiting: false,
            more: false,
            pulled: [0.0; 2],
        });
    }

    fn item(&mut self, key: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.key == key)
    }
}

fn run_clock(app: &mut App, key: &str) {
    let Some(item) = app.get_mut::<Ui>().toasts.item(key) else { return };
    let Some(left) = item.left else { return };
    item.turn += 1;
    item.since = Instant::now();
    let (key, turn) = (key.to_owned(), item.turn);
    after(app, left, move |app, tx| {
        let ui = app.get_mut::<Ui>();
        let focused = ui.window_focused.get();
        let Some(item) = ui.toasts.item(&key).filter(|item| item.turn == turn) else { return };
        if focused {
            dismiss_toast(app, tx, &key);
        } else {
            item.waiting = true;
        }
    });
}

/// Holds every clock while the pointer or the keyboard is on the stack.
fn hold(app: &mut App, held: bool, tx: &mut Tx) {
    let toasts = &mut app.get_mut::<Ui>().toasts;
    if toasts.held == held {
        return;
    }
    toasts.held = held;
    tx.animated();
    if held {
        for item in &mut toasts.items {
            item.left = item.left.map(|left| left.saturating_sub(item.since.elapsed()));
            item.turn += 1;
        }
        return;
    }
    let keys: Vec<String> = toasts.items.iter().map(|item| item.key.clone()).collect();
    for key in keys {
        run_clock(app, &key);
    }
}

/// Gives toasts that ran out in the background a moment to be read.
pub(crate) fn window_returned(app: &App) {
    if app.get::<Ui>().toasts.items.iter().any(|item| item.waiting) {
        after(app, Duration::from_secs(2), |app, tx| {
            let toasts = &mut app.get_mut::<Ui>().toasts;
            toasts.items.retain(|item| !item.waiting);
            toasts.held &= !toasts.items.is_empty();
            tx.animated();
        });
    }
}

const WIDTH: f32 = 360.0;
const INSET: f32 = 32.0;
const TOP_BAR: f32 = 52.0;
const GAP: f32 = 12.0;
const PEEK: f32 = 12.0;
const MOST: usize = 3;

pub(crate) fn draw(app: &App, cx: &mut Cx<App>) {
    let toasts = &app.get::<Ui>().toasts;
    let mut items: Vec<&Item> =
        toasts.items.iter().rev().filter(|item| item.toast.visible(app)).take(MOST).collect();
    if items.is_empty() {
        return;
    }
    let window = cx.window_width();
    let inset = if window < 640.0 { 16.0 } else { INSET };
    let width = WIDTH.min(window - inset * 2.0);
    let height = |item: &Item| cx.layout(&content_key(&item.key)).map_or(64.0, |rect| rect[3]);
    let front = height(items[0]);
    let mut top = 0.0;
    let mut cards = Vec::new();
    for (index, item) in items.drain(..).enumerate() {
        let own = height(item);
        let place = if toasts.held {
            Place { top, height: own, scale: 1.0, covered: false }
        } else {
            let step = index as f32;
            Place { top: step * PEEK, height: front, scale: 1.0 - step * 0.05, covered: index > 0 }
        };
        top += own + GAP;
        cards.push(card(app, item, width, place));
    }
    let count = cards.len() as f32;
    let stack = if toasts.held { top - GAP } else { front + (count - 1.0) * PEEK };
    // Newest last, so it is drawn over the ones it covers.
    cards.reverse();
    let stack = el()
        .key("ui-toasts")
        .pin(None, Some(TOP_BAR + inset), Some(inset), None)
        .size(width, stack)
        .role("region")
        .label("Notifications")
        .hit()
        .on_hover_change(|app: &mut App, over, tx: &mut Tx| hold(app, over, tx))
        .children(cards);
    app.popups(|layer| layer.push(stack));
}

struct Place {
    top: f32,
    height: f32,
    scale: f32,
    covered: bool,
}

fn content_key(key: &str) -> String {
    format!("ui-toast-content-{key}")
}

fn card(app: &App, item: &Item, width: f32, place: Place) -> El {
    let slide =
        Transition::opacity().combined(Transition::offset(48.0, 0.0)).springs(motion::PANEL);
    // Out of flow, so it keeps its own height while the card's height is still moving to it.
    let content = content(app, item)
        .absolute(0.0, 0.0)
        .w(width)
        .opacity(if place.covered { 0.0 } else { 1.0 })
        .disabled(place.covered);
    let key = item.key.clone();
    surface(app, el(), 12.0)
        .key(format!("ui-toast-{}", item.key))
        .absolute(item.pulled[0], place.top - item.pulled[1])
        .size(width, place.height)
        .clip_rounded(12.0)
        .origin(0.5, 1.0)
        .scale(place.scale)
        .role(if item.toast.kind == ToastKind::Error { "alert" } else { "status" })
        .label(item.toast.title.clone())
        .animate_layout()
        .transition(slide)
        .on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| swipe(app, &key, drag, tx))
        .child(content)
}

fn swipe(app: &mut App, key: &str, drag: &mut Drag, tx: &mut Tx) {
    const FAR: f32 = 60.0;
    // It follows to the right and up, and only gives a little the other way.
    let give = |travel: f32| if travel < 0.0 { travel * 0.1 } else { travel };
    let pulled = [give(drag.dx), give(-drag.dy)];
    let Some(item) = app.get_mut::<Ui>().toasts.item(key) else { return };
    match drag.phase {
        Phase::Down => {}
        Phase::Move => {
            // One direction at a time, whichever it has gone furthest in.
            item.pulled = if pulled[0] >= pulled[1] { [pulled[0], 0.0] } else { [0.0, pulled[1]] };
            tx.instant();
        }
        Phase::Up if !drag.escaped && item.pulled.iter().any(|far| *far > FAR) => {
            dismiss_toast(app, tx, key);
        }
        Phase::Up => {
            item.pulled = [0.0; 2];
            tx.animated();
        }
    }
}

fn ink(app: &App, kind: ToastKind) -> rune::Color {
    let tone = match kind {
        ToastKind::Info => Tone::Info,
        ToastKind::Success => Tone::Success,
        ToastKind::Warning => Tone::Warning,
        ToastKind::Error => Tone::Error,
        ToastKind::Loading => return app.colors.text_faint,
    };
    tone.color(app)
}

fn content(app: &App, item: &Item) -> El {
    let c = &app.colors;
    let toast = &item.toast;
    let glyph = match toast.kind {
        ToastKind::Info => Icon::Info,
        ToastKind::Success => Icon::CircleCheck,
        ToastKind::Warning => Icon::TriangleAlert,
        ToastKind::Error => Icon::CircleAlert,
        ToastKind::Loading => Icon::LoaderCircle,
    };
    let mark = el().size(16.0, 20.0).child(
        icon(glyph, 16.0)
            .key(format!("{:?}", toast.kind))
            .absolute(0.0, 2.0)
            .color(ink(app, toast.kind))
            .transition(motion::pop()),
    );
    let key = item.key.clone();
    let dismiss = Button::icon(Icon::X, "Dismiss notification")
        .key("dismiss")
        .size(ButtonSize::Micro)
        .kind(ButtonKind::GhostMuted)
        .on_press(move |app, tx| dismiss_toast(app, tx, &key))
        .build(app);
    if let Some(draw) = &toast.content {
        let own = col().grow(1.0).shrink().min_w(0.0).child(draw(app));
        let line = row().w_full().gap(8.0).items_start().child(own).child(dismiss);
        return col().key(content_key(&item.key)).pl(12.0).pr(10.0).py(12.0).child(line);
    }
    let title = text(toast.title.clone()).font(font::BODY_MEDIUM).color(c.text_strong).wrap();
    let long = toast.kind == ToastKind::Error
        && toast.description.as_ref().is_some_and(|line| line.chars().count() >= 180);
    let description = toast.description.as_ref().map(|line| {
        let line = text(line.clone()).font(font::ROW).color(c.text_muted).wrap().selectable(true);
        if long && !item.more { line.max_lines(4) } else { line }
    });
    let details = toast.details.as_ref().filter(|_| item.more).map(|details| {
        text(details.clone()).font(font::MONO).color(c.text_muted).wrap().selectable(true)
    });
    let words = col()
        .gap(2.0)
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .child(title)
        .children(description)
        .children(details);
    let buttons = buttons(app, item, long);
    let line = row().w_full().gap(8.0).items_start().child(mark).child(words).child(dismiss);
    col()
        .key(content_key(&item.key))
        .pl(14.0)
        .pr(10.0)
        .py(12.0)
        .gap(10.0)
        .child(line)
        .children((!buttons.is_empty()).then(|| row().pl(24.0).gap(6.0).children(buttons)))
}

fn buttons(app: &App, item: &Item, long: bool) -> Vec<El> {
    let toast = &item.toast;
    let small = |label: &str, key: String| Button::new(label).key(key).size(ButtonSize::Xs);
    let mut buttons = Vec::new();
    for (index, (label, run)) in toast.actions.iter().enumerate() {
        let (key, run) = (item.key.clone(), run.clone());
        let button = small(label, format!("action-{index}")).on_press(move |app, tx| {
            dismiss_toast(app, tx, &key);
            run(app, tx);
        });
        buttons.push(button.build(app));
    }
    if long || toast.details.is_some() {
        let label = match (toast.details.is_some(), item.more) {
            (true, false) => "Show details",
            (true, true) => "Hide details",
            (false, false) => "Show more",
            (false, true) => "Show less",
        };
        let key = item.key.clone();
        let more = small(label, "more".into()).ghost().on_press(move |app, tx| {
            if let Some(item) = app.get_mut::<Ui>().toasts.item(&key) {
                item.more = !item.more;
            }
            tx.animated();
        });
        buttons.push(more.build(app));
    }
    if toast.kind == ToastKind::Error {
        let mark = format!("ui-toast-copy-{}", item.key);
        let label = if is_copied(app, &mark) { "Copied error" } else { "Copy error" };
        let parts = [Some(&toast.title), toast.description.as_ref(), toast.details.as_ref()];
        let value = parts.into_iter().flatten().cloned().collect::<Vec<_>>().join("\n");
        let copy = small(label, "copy".into())
            .ghost()
            .on_press(move |app, tx| copy_marked(app, tx, &mark, value.clone()));
        buttons.push(copy.build(app));
    }
    buttons
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_key_updates_in_place() {
        let mut toasts = Toasts::default();
        toasts.put("a", Toast::loading("Saving"));
        toasts.put("b", Toast::info("Hello"));
        toasts.put("a", Toast::success("Saved"));
        let seen: Vec<_> = toasts.items.iter().map(|item| item.toast.title.as_str()).collect();
        assert_eq!(seen, ["Saved", "Hello"]);
        assert!(toasts.items[0].left.is_some());
    }
}

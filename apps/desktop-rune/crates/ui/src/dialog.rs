use std::rc::Rc;

use rune::{Cx, El, ScrollSpec, Side, Transition, Tx, col, el, row, text};
use rune_kit::headless;
use t3_core::App;

use crate::button::{Button, ButtonKind, ButtonSize, Handler};
use crate::icons::Icon;
use crate::menu::surface;
use crate::state::{Ui, close, gather, is_open, show};
use crate::{font, motion};

/// A dialog over the window. Call [`Dialog::build`] every frame from the view that owns it; it draws
/// only while its key is open.
///
/// ```ignore
/// // from a handler
/// open(app, tx, "rename");
/// // from the view
/// Dialog::new("rename", "Rename thread").build(app, |dialog| {
///     dialog.child(input(&state.name, "Name", FieldSize::Md).autofocus().build(&app.kit))
///         .cancel("Cancel")
///         .action(Button::new("Rename").primary().on_press(rename))
/// });
/// ```
#[must_use]
pub struct Dialog {
    key: String,
    title: String,
    description: Option<String>,
    body: Vec<El>,
    footer: Vec<Button>,
    footer_lead: Option<El>,
    width: f32,
    height: Option<f32>,
    flush: bool,
    alert: bool,
    locked: bool,
    on_close: Option<Handler>,
}

impl Dialog {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            description: None,
            body: Vec::new(),
            footer: Vec::new(),
            footer_lead: None,
            width: 512.0,
            height: None,
            flush: false,
            alert: false,
            locked: false,
            on_close: None,
        }
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// Adds to the body, which scrolls when the window is too short for it.
    pub fn child(mut self, content: El) -> Self {
        self.body.push(content);
        self
    }

    /// 512 unless set.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Keeps one height whatever it holds, for lists that filter.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// Lets the body run to the edges: lists, images, diffs.
    pub fn flush(mut self) -> Self {
        self.flush = true;
        self
    }

    /// A question that needs an answer: no close button, and pressing outside does nothing.
    pub fn alert(mut self) -> Self {
        self.alert = true;
        self
    }

    /// Holds it open while its action runs.
    pub fn locked(mut self, locked: bool) -> Self {
        self.locked = locked;
        self
    }

    /// Adds a footer button, main action last. It does not close the dialog by itself.
    pub fn action(mut self, button: Button) -> Self {
        self.footer.push(button);
        self
    }

    /// Adds a footer button that only closes.
    pub fn cancel(self, label: impl Into<String>) -> Self {
        let (key, locked) = (self.key.clone(), self.locked);
        let cancel = Button::new(label)
            .key(format!("{key}-cancel"))
            .disabled(locked)
            .on_press(move |app, tx| close(app, tx, &key));
        self.action(cancel)
    }

    /// Sits at the start of the footer, opposite the buttons.
    pub fn footer_lead(mut self, content: El) -> Self {
        self.footer_lead = Some(content);
        self
    }

    /// Runs when it is dismissed with Escape, the close button or a press outside.
    pub fn on_close(mut self, run: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.on_close = Some(Rc::new(run));
        self
    }

    /// `fill` runs only while the dialog is open.
    pub fn build(self, app: &App, fill: impl FnOnce(Dialog) -> Dialog) {
        if is_open(app, &self.key) {
            let (dialog, inner) = gather(app, || fill(self));
            dialog.draw(app, inner);
        }
    }

    fn dismiss(&self) -> Handler {
        let (key, on_close) = (self.key.clone(), self.on_close.clone());
        Rc::new(move |app, tx| {
            close(app, tx, &key);
            if let Some(run) = &on_close {
                run(app, tx);
            }
        })
    }

    fn draw(self, app: &App, inner: Vec<El>) {
        let dismiss = self.dismiss();
        let closable = !self.alert && !self.locked;
        let mut panel = surface(app, col(), 16.0)
            .w_full()
            .max_w(self.width)
            .shrink()
            .min_h(0.0)
            .child(header(app, &self.title, self.description.as_deref()));
        if let Some(height) = self.height {
            panel = panel.h(height);
        }
        if !self.body.is_empty() {
            let mut body = col().w_full().gap(16.0).children(self.body);
            if !self.flush {
                body = body.px(24.0).pt(4.0).pb(18.0);
            }
            let mut body = col()
                .key("body")
                .w_full()
                .min_h(0.0)
                .shrink()
                .scroll(ScrollSpec::default())
                .scroll_edge_fade(16.0)
                .child(body);
            if self.height.is_some() {
                body = body.grow(1.0);
            }
            panel = panel.child(body);
        }
        if !self.footer.is_empty() || self.footer_lead.is_some() {
            let footer = row()
                .key("footer")
                .w_full()
                .px(24.0)
                .pt(10.0)
                .pb(20.0)
                .gap(8.0)
                .items_center()
                .children(self.footer_lead)
                .child(el().grow(1.0))
                .children(self.footer.into_iter().map(|button| button.build(app)));
            panel = panel.child(footer);
        }
        if closable {
            panel = panel.child(close_button(app, dismiss.clone()));
        }
        let dialog = Window { key: &self.key, title: &self.title, alert: self.alert, panel };
        let layer_box = col().padding(16.0).center().transition(motion::popup(0.5, 0.5));
        dialog.mount(app, layer_box, (!self.locked).then_some(dismiss), inner);
    }
}

fn header(app: &App, title: &str, description: Option<&str>) -> El {
    let c = &app.colors;
    col()
        .key("header")
        .w_full()
        .gap(6.0)
        .pl(24.0)
        .pr(48.0)
        .pt(20.0)
        .pb(14.0)
        .child(text(title).font(font::TITLE).color(c.text_strong).wrap())
        .children(description.map(|line| text(line).font(font::BODY).color(c.text_muted).wrap()))
}

fn close_button(app: &App, dismiss: Handler) -> El {
    Button::icon(Icon::X, "Close")
        .key("close")
        .size(ButtonSize::Md)
        .on_press_shared(dismiss)
        .build(app)
        .pin(None, Some(8.0), Some(8.0), None)
}

/// What a dialog and a sheet have in common: the dimmed window, the focus trap and the ways out.
struct Window<'a> {
    key: &'a str,
    title: &'a str,
    alert: bool,
    panel: El,
}

impl Window<'_> {
    fn mount(self, app: &App, layer_box: El, dismiss: Option<Handler>, inner: Vec<El>) {
        let fade = Transition::opacity().springs(motion::OVERLAY);
        let mut dialog = headless::Dialog::new(self.key)
            .open(true)
            .label(self.title)
            .role(if self.alert { "alertdialog" } else { "dialog" })
            .click_outside(!self.alert && dismiss.is_some())
            .scrim(el().fill(app.kit.c.scrim).transition(fade))
            .layer_box(layer_box)
            // Runs the view once more, so a field focused by opening shows its ring.
            .content(self.panel.on_mount(|_: &mut App, _: &mut Tx| {}));
        if let Some(dismiss) = dismiss {
            dialog = dialog.on_close_tx(move |app: &mut App, tx: &mut Tx| dismiss(app, tx));
        }
        show(app, inner, |layer| dialog.build(layer));
    }
}

/// The largest a page opened over another gets.
const PAGE_SIZE: [f32; 2] = [1280.0, 960.0];

/// A whole page over the one the person is on, for `Slot::Overlay("modal")`. Dialogs and menus
/// that `content` opens draw above it.
pub fn page_modal(app: &App, cx: &Cx<App>, key: &str, label: &str, content: El) -> El {
    let gap: f32 = if cx.window_width() >= 1024.0 { 40.0 } else { 24.0 };
    // The window's own buttons are drawn over everything, so the panel starts below them.
    let chrome = cx.chrome_insets();
    let top = gap.max(chrome.top).max(chrome.height);
    let enter = Transition::opacity()
        .combined(Transition::scale_anchor(0.96, rune::Vec2::new(0.5, 0.5)))
        .springs(motion::OVERLAY);
    let panel = surface(app, col(), 16.0)
        .w_full()
        .h_full()
        .max_w(PAGE_SIZE[0])
        .max_h(PAGE_SIZE[1])
        .clip_rounded(16.0)
        .child(content);
    let mut layer = Vec::new();
    headless::Dialog::new(key)
        .open(true)
        .label(label)
        .scrim(
            el().fill(app.kit.c.scrim).transition(Transition::opacity().springs(motion::OVERLAY)),
        )
        .layer_box(col().padding(gap).pt(top).center().transition(enter))
        .content(panel)
        .on_close_tx(App::close_modal)
        .build(&mut layer);
    el().absolute(0.0, 0.0).w_full().h_full().children(layer)
}

/// A panel as tall as the window that slides in from one side. Open it with [`crate::open`].
#[must_use]
pub struct Sheet {
    key: String,
    title: String,
    description: Option<String>,
    side: Side,
    width: f32,
    footer: Option<El>,
}

impl Sheet {
    pub fn new(key: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            description: None,
            side: Side::Right,
            width: 448.0,
            footer: None,
        }
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// `Side::Right` unless set to `Side::Left`.
    pub fn side(mut self, side: Side) -> Self {
        self.side = side;
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn footer(mut self, footer: El) -> Self {
        self.footer = Some(footer);
        self
    }

    /// `body` runs only while it is open, and scrolls under the title.
    pub fn build(self, app: &App, body: impl FnOnce() -> El) {
        if !is_open(app, &self.key) {
            return;
        }
        let c = &app.colors;
        let key = self.key.clone();
        let dismiss: Handler = Rc::new(move |app, tx| close(app, tx, &key));
        let left = self.side == Side::Left;
        let edge = if left { [0.0, 1.0, 0.0, 0.0] } else { [0.0, 0.0, 0.0, 1.0] };
        let (body, inner) = gather(app, body);
        let content = col().w_full().px(24.0).pb(24.0).child(body);
        let panel = col()
            .w(self.width)
            .h_full()
            .fill(c.overlay)
            .border_sides(edge, c.overlay_border)
            .child(header(app, &self.title, self.description.as_deref()))
            .child(
                col().key("body").grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(content),
            )
            .children(self.footer.map(|footer| {
                row()
                    .w_full()
                    .px(24.0)
                    .py(14.0)
                    .border_sides([1.0, 0.0, 0.0, 0.0], c.hairline)
                    .child(footer)
            }))
            .child(close_button(app, dismiss.clone()));
        let layer = if left { row().justify_start() } else { row().justify_end() };
        let enter = if left {
            Transition::opacity().combined(Transition::offset(-24.0, 0.0)).springs(motion::PANEL)
        } else {
            motion::panel()
        };
        let sheet = Window { key: &self.key, title: &self.title, alert: false, panel };
        sheet.mount(app, layer.transition(enter), Some(dismiss), inner);
    }
}

/// A yes or no question for [`confirm`].
#[derive(Clone)]
#[must_use]
pub struct Confirm {
    title: String,
    body: Option<String>,
    action: String,
    cancel: String,
    danger: bool,
    unasked: bool,
    run: Option<Handler>,
    declined: Option<Handler>,
}

impl Confirm {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            body: None,
            action: "Confirm".into(),
            cancel: "Cancel".into(),
            danger: false,
            unasked: false,
            run: None,
            declined: None,
        }
    }

    /// What will happen, in a sentence.
    pub fn body(mut self, text: impl Into<String>) -> Self {
        self.body = Some(text.into());
        self
    }

    /// The word on the button that goes ahead: "Delete".
    pub fn action(mut self, label: impl Into<String>) -> Self {
        self.action = label.into();
        self
    }

    pub fn cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel = label.into();
        self
    }

    /// Red, for what cannot be undone.
    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// For a question the person did not bring about. It starts on the cancel button, so a key they
    /// were already pressing does not agree to it.
    pub fn unasked(mut self) -> Self {
        self.unasked = true;
        self
    }

    pub fn on_confirm(mut self, run: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.run = Some(Rc::new(run));
        self
    }

    pub fn on_cancel(mut self, run: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.declined = Some(Rc::new(run));
        self
    }
}

const CONFIRM: &str = "ui-confirm";

/// Asks a question over everything else. Callable from any handler, including one inside a dialog.
pub fn confirm(app: &mut App, tx: &mut Tx, question: Confirm) {
    app.get_mut::<Ui>().confirm = Some(question);
    crate::state::open(app, tx, CONFIRM);
}

/// Whether a question from [`confirm`] is open. Another would take its place.
pub fn is_confirming(app: &App) -> bool {
    crate::state::is_open(app, CONFIRM)
}

pub(crate) fn draw_confirm(app: &App) {
    let Some(question) = app.get::<Ui>().confirm.clone() else { return };
    let kind = if question.danger { ButtonKind::Danger } else { ButtonKind::Primary };
    let (run, declined) = (question.run, question.declined);
    let answer = move |run: Option<Handler>| {
        move |app: &mut App, tx: &mut Tx| {
            close(app, tx, CONFIRM);
            if let Some(run) = &run {
                run(app, tx);
            }
        }
    };
    let mut dialog = Dialog::new(CONFIRM, question.title).alert().width(420.0);
    // What a page or a tool wrote can be longer than the window, and all of it has to be readable.
    let long = question.body.clone().filter(|_| question.unasked);
    dialog.description = question.body.filter(|_| !question.unasked);
    if let Some(declined) = declined.clone() {
        dialog = dialog.on_close(move |app, tx| declined(app, tx));
    }
    dialog.build(app, |mut dialog| {
        let cancel = Button::new(question.cancel).key("confirm-cancel").on_press(answer(declined));
        let action =
            Button::new(question.action).key("confirm-action").kind(kind).on_press(answer(run));
        if let Some(long) = long {
            let words = text(long).font(font::BODY).color(app.colors.text_muted);
            dialog = dialog.child(words.selectable(true).wrap());
        }
        if question.unasked {
            dialog.action(cancel.autofocus()).action(action)
        } else {
            dialog.action(cancel).action(action.autofocus())
        }
    });
}

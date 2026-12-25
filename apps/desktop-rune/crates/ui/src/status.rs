use rune::{Align, El, Tx, col, el, row, text};
use rune_kit::{Progress, ProgressCircle};
use t3_core::App;

use crate::badge::Tone;
use crate::button::{Button, ButtonSize};
use crate::font;
use crate::icons::{Icon, icon};

/// What a list or page says when it has nothing to show.
///
/// ```ignore
/// Empty::new("No threads yet").icon(Icon::MessageSquare).action(new_thread_button).build(app)
/// ```
#[must_use]
pub struct Empty {
    title: String,
    description: Option<String>,
    icon: Option<Icon>,
    tone: Tone,
    compact: bool,
    actions: Vec<Button>,
}

impl Empty {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            description: None,
            icon: None,
            tone: Tone::Neutral,
            compact: false,
            actions: Vec::new(),
        }
    }

    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tone(mut self, tone: Tone) -> Self {
        self.tone = tone;
        self
    }

    /// For side panels and cards.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    pub fn action(mut self, button: Button) -> Self {
        self.actions.push(button);
        self
    }

    /// Centres itself in the room its parent gives it.
    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let mark = self.icon.map(|mark| {
            let ink = if self.tone == Tone::Neutral { c.text } else { self.tone.color(app) };
            let card = |turn: f32, x: f32| {
                el().absolute(x, 0.0)
                    .size(36.0, 36.0)
                    .radius(6.0)
                    .fill(c.surface)
                    .border(1.0, c.hairline)
                    .rotate(turn)
            };
            el().size(56.0, 38.0)
                .a11y_hidden()
                .child(card(-0.17, 5.0))
                .child(card(0.17, 15.0))
                .child(
                    row()
                        .absolute(10.0, 0.0)
                        .size(36.0, 36.0)
                        .center()
                        .radius(6.0)
                        .fill(c.raised)
                        .border(1.0, c.border)
                        .child(icon(mark, 18.0).color(ink)),
                )
        });
        let title = if self.compact { font::HEADING } else { font::TITLE };
        let words = col()
            .gap(6.0)
            .center_y()
            .child(text(self.title).font(title).color(c.text_strong).wrap().align(Align::Center))
            .children(self.description.map(|line| {
                text(line).font(font::BODY).color(c.text_muted).wrap().align(Align::Center)
            }));
        let actions = (!self.actions.is_empty()).then(|| {
            row().gap(8.0).children(self.actions.into_iter().map(|button| button.build(app)))
        });
        let content = col()
            .max_w(384.0)
            .shrink()
            .gap(if self.compact { 14.0 } else { 20.0 })
            .center_y()
            .children(mark)
            .child(words)
            .children(actions);
        col().w_full().grow(1.0).center().padding(24.0).child(content)
    }
}

/// What failed, why, and a button to try again.
pub fn error_state(
    app: &App,
    title: impl Into<String>,
    reason: impl Into<String>,
    retry: impl Fn(&mut App, &mut Tx) + 'static,
) -> El {
    let retry = Button::new("Try again").key("retry").lead(Icon::RefreshCw).on_press(retry);
    Empty::new(title)
        .description(reason)
        .icon(Icon::TriangleAlert)
        .tone(Tone::Error)
        .compact()
        .action(retry)
        .build(app)
}

/// A one-line message in a tinted box, with an optional button at its end.
pub fn notice(app: &App, tone: Tone, message: impl Into<String>, action: Option<Button>) -> El {
    let c = &app.colors;
    let ink = tone.color(app);
    let mark = match tone {
        Tone::Success => Icon::CircleCheck,
        Tone::Warning => Icon::TriangleAlert,
        Tone::Error => Icon::CircleAlert,
        _ => Icon::Info,
    };
    row()
        .w_full()
        .gap(10.0)
        .px(12.0)
        .py(8.0)
        .items_center()
        .radius(8.0)
        .fill(ink.alpha(0.06))
        .border(1.0, ink.alpha(0.24))
        .child(icon(mark, 16.0).color(ink))
        .child(text(message.into()).font(font::ROW).color(c.text).wrap().shrink().grow(1.0))
        .children(action.map(|button| button.size(ButtonSize::Xs).build(app)))
}

/// The mark of work in progress. It holds still.
pub fn busy_mark(app: &App, size: f32) -> El {
    icon(Icon::LoaderCircle, size).color(app.colors.text_muted).role("progressbar").label("Loading")
}

/// [`busy_mark`] with what is being waited for.
pub fn busy(app: &App, label: impl Into<String>) -> El {
    row()
        .gap(8.0)
        .items_center()
        .role("status")
        .child(busy_mark(app, 14.0))
        .child(text(label.into()).font(font::BODY).color(app.colors.text_muted).truncate().shrink())
}

/// A bar as wide as its parent, filled to `value` from 0 to 1.
pub fn progress(app: &App, label: impl Into<String>, value: f32) -> El {
    Progress::new(Some(value.clamp(0.0, 1.0))).label(label).build(&app.kit).w_full()
}

/// A ring filled to `value` from 0 to 1, for a context meter or an upload.
pub fn progress_ring(app: &App, label: impl Into<String>, value: f32, size: f32) -> El {
    ProgressCircle::new(value.clamp(0.0, 1.0))
        .label(label)
        .size(size)
        .thickness(2.0)
        .build(&app.kit)
}

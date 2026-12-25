use std::rc::Rc;

use rune::{El, Key, KeyEvent, TextEdit, Tx, el, row, text};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, font, input, text_button};

type Handler = Rc<dyn Fn(&mut App, &mut Tx)>;
type Step = Rc<dyn Fn(&mut App, &mut Tx, isize)>;

/// The longest query a server takes.
pub const MAX_QUERY: usize = 200;

/// What the bar says about its query.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Count {
    /// Nothing asked yet.
    #[default]
    Idle,
    Searching,
    /// There is a match, and the rest are still being counted.
    Counting,
    /// `active` counts from 0.
    Matches {
        active: usize,
        total: usize,
    },
    /// There is a match, and nothing says how many.
    Found,
    Failed,
}

/// Starts a find bar over any text. It fills its parent, and the caller places it.
///
/// ```ignore
/// find_bar("diff-find", t(app, "Find in changes", &[]), &state.query)
///     .on_edit(|app| &mut app.get_mut::<Mine>().query)
///     .on_change(|app, tx| search(app, tx))
///     .on_step(|app, tx, delta| step(app, tx, delta))
///     .on_close(|app, tx| close(app, tx))
///     .count(Count::Matches { active: 0, total: 12 })
///     .build(app)
/// ```
///
/// Enter and Shift+Enter step, and Escape closes. Its field is keyed `"{key}-field"`: focus that
/// with `tx.focus_when_shown` when the bar opens.
pub fn find_bar(key: impl Into<String>, label: impl Into<String>, edit: &TextEdit) -> FindBar<'_> {
    FindBar {
        key: key.into(),
        label: label.into(),
        edit,
        lens: None,
        change: None,
        step: None,
        close: None,
        retry: None,
        count: Count::Idle,
    }
}

#[must_use]
pub struct FindBar<'a> {
    key: String,
    label: String,
    edit: &'a TextEdit,
    lens: Option<fn(&mut App) -> &mut TextEdit>,
    change: Option<Handler>,
    step: Option<Step>,
    close: Option<Handler>,
    retry: Option<Handler>,
    count: Count,
}

impl FindBar<'_> {
    /// Where the query lives in the app's state.
    pub fn on_edit(mut self, lens: fn(&mut App) -> &mut TextEdit) -> Self {
        self.lens = Some(lens);
        self
    }

    pub fn on_change(mut self, run: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.change = Some(Rc::new(run));
        self
    }

    /// Moves by 1 or -1.
    pub fn on_step(mut self, run: impl Fn(&mut App, &mut Tx, isize) + 'static) -> Self {
        self.step = Some(Rc::new(run));
        self
    }

    pub fn on_close(mut self, run: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.close = Some(Rc::new(run));
        self
    }

    /// Offers to try again after [`Count::Failed`].
    pub fn on_retry(mut self, run: impl Fn(&mut App, &mut Tx) + 'static) -> Self {
        self.retry = Some(Rc::new(run));
        self
    }

    pub fn count(mut self, count: Count) -> Self {
        self.count = count;
        self
    }

    pub fn build(self, app: &App) -> El {
        let c = &app.colors;
        let mut field = input(self.edit, self.label.clone(), FieldSize::Md)
            .placeholder(self.label.clone())
            .max_len(MAX_QUERY)
            .select_all_on_focus(true)
            .plain();
        if let Some(lens) = self.lens {
            field = field.on_edit(lens);
        }
        if let Some(change) = self.change.clone() {
            field = field.on_change(move |app: &mut App, tx: &mut Tx| change(app, tx));
        }
        let (step, close) = (self.step.clone(), self.close.clone());
        let field = field.on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            match (&event.key, &step, &close) {
                (Key::Enter, Some(step), _) => step(app, tx, if event.mods.shift { -1 } else { 1 }),
                (Key::Escape, _, Some(close)) => close(app, tx),
                _ => return false,
            }
            true
        });
        let still = !matches!(self.count, Count::Found | Count::Matches { total: 1.., .. });
        let button = |name: &str, icon, label: String, disabled, run: Option<Handler>| {
            let button = Button::icon(icon, label)
                .key(format!("{}-{name}", self.key))
                .kind(ButtonKind::GhostMuted)
                .size(ButtonSize::Xs)
                .disabled(disabled || run.is_none());
            match run {
                Some(run) => button.on_press(move |app, tx| run(app, tx)),
                None => button,
            }
            .build(app)
        };
        let stepper = |delta: isize| {
            let step = self.step.clone()?;
            Some(Rc::new(move |app: &mut App, tx: &mut Tx| step(app, tx, delta)) as Handler)
        };
        row()
            .key(self.key.clone())
            .w_full()
            .h(40.0)
            .px(6.0)
            .gap(2.0)
            .items_center()
            .radius(10.0)
            .fill(c.overlay)
            .border(1.0, c.overlay_border)
            .child(
                el().grow(1.0)
                    .min_w(0.0)
                    .child(field.build(&app.kit).key(format!("{}-field", self.key))),
            )
            .child(self.status(app))
            .child(button(
                "previous",
                Icon::ChevronUp,
                t!(app, "Previous match"),
                still,
                stepper(-1),
            ))
            .child(button("next", Icon::ChevronDown, t!(app, "Next match"), still, stepper(1)))
            .child(button("close", Icon::X, t!(app, "Close find"), false, self.close.clone()))
            .transition(motion::popup(1.0, 0.0))
    }

    fn status(&self, app: &App) -> El {
        let c = &app.colors;
        let (label, ink) = match self.count {
            Count::Idle | Count::Found => (String::new(), c.text_muted),
            Count::Searching => (t!(app, "Searching…"), c.text_muted),
            Count::Counting => ("1/…".into(), c.text_muted),
            Count::Matches { total: 0, .. } => ("0/0".into(), c.error),
            Count::Matches { active, total } => (format!("{}/{total}", active + 1), c.text_muted),
            Count::Failed => (t!(app, "Search failed"), c.error),
        };
        let label = text(label)
            .key(format!("{}-count", self.key))
            .font(font::SMALL)
            .font_features([(*b"tnum", 1)])
            .color(ink);
        let retry = self.retry.clone().filter(|_| self.count == Count::Failed).map(|retry| {
            let press = move |app: &mut App, tx: &mut Tx| retry(app, tx);
            text_button(app, format!("{}-retry", self.key), t!(app, "Retry"), press)
        });
        row()
            .min_w(40.0)
            .px(4.0)
            .gap(6.0)
            .items_center()
            .justify_center()
            .child(label)
            .children(retry)
    }
}

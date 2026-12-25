//! The levels and other options of the chosen model, beside the list and under it.

use rune::{El, KeyEvent, ScrollSpec, Side, Tx, col, el, row, text};
use rune_kit::Placement;
use t3_core::App;
use t3_prefs::server::{ModelOptionDescriptor as Control, SelectChoice};
use t3_prefs::types::OptionValue;
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, Icon, Popover, Segmented, font, icon, motion, switch};

use crate::choice::shown_controls;
use crate::options::{self, Speed, Ultrathink, choices, groups, is_on, speed};
use crate::picker::{self, Change, HEAD, Subject};

const IN_PROMPT: &str =
    "Your prompt contains \"ultrathink\" in the text. Remove it to change this option.";

/// A row of the column that takes focus.
#[derive(Clone)]
pub struct Level {
    pub key: String,
    pub label: String,
    is_current: bool,
}

/// Where the arrows land: the level in use, else the first.
pub fn first(levels: &[Level]) -> Option<&Level> {
    levels.iter().find(|level| level.is_current).or(levels.first())
}

struct Options<'s, 'a> {
    subject: &'s Subject<'a>,
    /// None for a model its agent does not list now.
    controls: Option<Vec<Control>>,
}

impl<'s, 'a> Options<'s, 'a> {
    fn of(subject: &'s Subject<'a>) -> Self {
        let shown = subject.shown;
        let instance = shown.instance.as_deref();
        let controls = instance.map_or_else(
            || Some(Vec::new()),
            |instance| shown_controls(subject.catalog, instance, &shown.model, &shown.options),
        );
        Self { subject, controls }
    }

    fn known(&self) -> &[Control] {
        self.controls.as_deref().unwrap_or_default()
    }

    /// The word in the prompt decides this control, or none does.
    fn typed(&self, control: &Control) -> Ultrathink {
        let selects = |it: &&Control| matches!(it, Control::Select { .. });
        let first = self.known().iter().find(selects).map(options::id);
        let applies = self.subject.ultrathink.applies(self.known());
        if applies && first == Some(options::id(control)) {
            self.subject.ultrathink
        } else {
            Ultrathink::None
        }
    }

    fn change(
        &self,
        control: &Control,
    ) -> impl Fn(&mut App, &mut Tx, OptionValue) + Clone + 'static {
        let controls = self.known().to_vec();
        let id = options::id(control).to_owned();
        let is_effort = options::is_effort(control);
        let change = self.subject.change.clone();
        move |app, tx, to| {
            let options = options::changed(&controls, &id, to);
            change(app, tx, Change::Options { options, is_effort });
            tx.animated();
        }
    }
}

fn on_off(app: &App, on: bool) -> String {
    t_in(app, "option state", if on { "On" } else { "Off" }, &[])
}

fn level_key(control: &Control, choice: &str) -> String {
    format!("model-level:{}:{choice}", options::id(control))
}

fn option_key(control: &Control) -> String {
    format!("model-option:{}", options::id(control))
}

pub fn levels(app: &App, subject: &Subject) -> Vec<Level> {
    let options = Options::of(subject);
    let groups = groups(options.known());
    let mut levels = Vec::new();
    match groups.effort {
        Some(control @ Control::Boolean { .. }) => {
            levels.extend([true, false].map(|on| Level {
                key: level_key(control, if on { "on" } else { "off" }),
                label: on_off(app, on),
                is_current: is_on(control) == on,
            }));
        }
        Some(control) if options.typed(control) != Ultrathink::Body => {
            let current = options::chosen(control).map(|it| &it.id);
            levels.extend(choices(control).map(|choice| Level {
                key: level_key(control, &choice.id),
                label: choice.label.clone(),
                is_current: current == Some(&choice.id),
            }));
        }
        _ => {}
    }
    levels.extend(groups.others.iter().map(|control| Level {
        key: match control {
            Control::Select { .. } => format!("{}-trigger", option_key(control)),
            Control::Boolean { .. } => option_key(control),
        },
        label: options::label(control).to_owned(),
        is_current: false,
    }));
    levels
}

pub fn column(app: &App, subject: &Subject) -> El {
    let c = &app.colors;
    let options = Options::of(subject);
    let groups = groups(options.known());
    let heading = match (groups.effort, groups.others.is_empty()) {
        (Some(effort), _) => options::label(effort).to_owned(),
        (None, false) => t_in(app, "heading for model options", "Options", &[]),
        (None, true) => t_in(app, "heading for reasoning effort levels", "Effort", &[]),
    };
    let model = subject.entry().and_then(|entry| {
        let model = subject.catalog.model(entry, &subject.shown.model)?;
        Some(model.short_name(entry.driver()))
    });
    let head = row()
        .w_full()
        .h(HEAD)
        .px(14.0)
        .gap(8.0)
        .items_center()
        .justify_between()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(text(heading).font(font::BODY).color(c.text_muted).truncate())
        .children(
            model.map(|name| text(name).font(font::BODY).color(c.text_faint).truncate().shrink()),
        );

    let mut body = col().w_full().gap(2.0).padding(6.0);
    if options.controls.is_none() {
        body = body.children(subject.shown.options.iter().map(|option| kept(app, option)));
    } else if groups.effort.is_none() && groups.others.is_empty() {
        let none = text(t(app, "No effort levels", &[])).font(font::BODY).color(c.text_muted);
        body = body.child(row().h(32.0).px(8.0).items_center().child(none));
    }
    if let Some(effort) = groups.effort {
        let key = options::id(effort);
        body = body.child(
            col()
                .w_full()
                .gap(2.0)
                .role("radiogroup")
                .label(options::label(effort))
                .key(format!("model-levels:{key}"))
                .children(effort_rows(app, &options, effort)),
        );
        if !groups.others.is_empty() {
            body = body.child(el().w_full().py(3.0).child(t3_ui::separator(app)));
        }
    }
    let others = groups.others.iter().map(|control| match control {
        Control::Select { .. } => select_row(app, &options, control),
        Control::Boolean { .. } => switch_row(app, &options, control),
    });
    let body = body.children(others);
    col().w_full().h_full().child(head).child(
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .on_key_preview(picker::level_key)
            .child(body),
    )
}

/// An option of a model that is missing now, which nobody can change.
fn kept(app: &App, option: &t3_prefs::types::ModelOption) -> El {
    let c = &app.colors;
    let value = match &option.value {
        OptionValue::Text(text) => text.clone(),
        OptionValue::Bool(on) => on_off(app, *on),
    };
    col()
        .px(8.0)
        .py(4.0)
        .child(text(option.id.clone()).font(font::SMALL_MEDIUM).color(c.text_muted).truncate())
        .child(text(value).font(font::SMALL).color(c.text_faint).truncate())
}

fn effort_rows(app: &App, options: &Options, control: &Control) -> Vec<El> {
    let change = options.change(control);
    if let Control::Boolean { .. } = control {
        return [true, false]
            .map(|on| {
                let change = change.clone();
                let key = level_key(control, if on { "on" } else { "off" });
                level(app, key, on_off(app, on), is_on(control) == on, false).on_press(
                    move |app: &mut App, tx: &mut Tx| change(app, tx, OptionValue::Bool(on)),
                )
            })
            .into();
    }
    let typed = options.typed(control);
    let note = (typed == Ultrathink::Body).then(|| {
        let note = text(t(app, IN_PROMPT, &[])).font(font::SMALL).color(app.colors.text_muted);
        el().px(8.0).py(4.0).child(note.wrap())
    });
    let current = options::chosen(control).filter(|_| typed == Ultrathink::None);
    let rows = choices(control).map(|choice| {
        let is_current = current.is_some_and(|it| it.id == choice.id);
        let row = level(
            app,
            level_key(control, &choice.id),
            choice.label.clone(),
            is_current,
            choice.is_default,
        );
        let row = match &choice.description {
            Some(help) => row.help(help.clone()).help_side(Side::Right),
            None => row,
        };
        if typed == Ultrathink::Body {
            return row.disabled(true).opacity(0.64);
        }
        let (change, id) = (change.clone(), choice.id.clone());
        row.on_press(move |app: &mut App, tx: &mut Tx| {
            change(app, tx, OptionValue::Text(id.clone()))
        })
    });
    note.into_iter().chain(rows).collect()
}

fn plain_row(app: &App, key: String) -> El {
    let c = &app.colors;
    row()
        .key(key)
        .w_full()
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(8.0)
        .hover_fill(c.hover())
        .focus_ring(1.5, -1.5, c.focus)
        .focusable(true)
        .press_on_return()
}

fn level(app: &App, key: String, label: String, is_current: bool, is_default: bool) -> El {
    let c = &app.colors;
    let end = if is_current {
        Some(icon(Icon::Check, 14.0).color(c.link))
    } else {
        is_default.then(|| default_word(app))
    };
    plain_row(app, key)
        .h(32.0)
        .role("radio")
        .label(label.clone())
        .checked(is_current)
        .children(is_current.then(|| motion::selection(app, "model-level", 8.0)))
        .child(
            text(label).key("label").font(font::BODY).color(c.text).truncate().shrink().grow(1.0),
        )
        .children(end)
}

fn default_word(app: &App) -> El {
    text(t_in(app, "marks the default option", "Default", &[]))
        .font(font::SMALL)
        .color(app.colors.text_faint)
}

/// An option's name over its value.
fn option_text(app: &App, label: &str, value: String) -> El {
    let c = &app.colors;
    col()
        .grow(1.0)
        .w(0.0)
        .child(text(label).font(font::SMALL).color(c.text_muted).truncate())
        .child(text(value).font(font::BODY).color(c.text).truncate())
}

fn select_row(app: &App, options: &Options, control: &Control) -> El {
    let c = &app.colors;
    let label = options::label(control);
    let current = options::chosen(control);
    let value = current.map(|it| it.label.clone()).unwrap_or_default();
    let key = option_key(control);
    let trigger = plain_row(app, format!("{key}-trigger"))
        .py(4.0)
        .label(format!("{label}: {value}"))
        .child(option_text(app, label, value))
        .child(icon(Icon::ChevronRight, 14.0).color(c.text_muted));
    let change = options.change(control);
    Popover::new(key.clone())
        .label(label)
        .placement(Placement::RightStart)
        .padding(4.0)
        .width(264.0)
        .build(app, trigger, || {
            let rows = choices(control).map(|choice| {
                let is_current = current.is_some_and(|it| it.id == choice.id);
                let (change, id, menu) = (change.clone(), choice.id.clone(), key.clone());
                choice_row(app, control, choice, is_current).on_press(
                    move |app: &mut App, tx: &mut Tx| {
                        t3_ui::close(app, tx, &menu);
                        change(app, tx, OptionValue::Text(id.clone()));
                    },
                )
            });
            let keys: Vec<String> =
                choices(control).map(|choice| level_key(control, &choice.id)).collect();
            let menu = key.clone();
            col()
                .w_full()
                .max_h(360.0)
                .gap(2.0)
                .role("radiogroup")
                .label(label)
                .scroll(ScrollSpec::default())
                .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
                    choice_key(app, event, tx, &keys, &menu)
                })
                .children(rows)
        })
}

fn choice_row(app: &App, control: &Control, choice: &SelectChoice, is_current: bool) -> El {
    let c = &app.colors;
    let words = col()
        .grow(1.0)
        .w(0.0)
        .child(text(choice.label.clone()).font(font::BODY).color(c.text).truncate())
        .children(choice.description.as_ref().map(|line| {
            text(line.clone()).font(font::SMALL).color(c.text_muted).wrap().max_lines(2)
        }));
    let row = plain_row(app, level_key(control, &choice.id))
        .py(6.0)
        .role("radio")
        .label(choice.label.clone())
        .checked(is_current)
        .child(words)
        .children(choice.is_default.then(|| default_word(app)))
        .children(is_current.then(|| icon(Icon::Check, 14.0).color(c.text)));
    if is_current { row.autofocus() } else { row }
}

fn choice_key(app: &mut App, event: &KeyEvent, tx: &mut Tx, keys: &[String], menu: &str) -> bool {
    use rune::Key;
    let at = keys.iter().position(|key| tx.focused() == Some(key));
    let next = match event.key {
        Key::Left => {
            t3_ui::close(app, tx, menu);
            return true;
        }
        Key::Down => at.map_or(Some(0), |at| (at + 1 < keys.len()).then_some(at + 1)),
        Key::Up => at.and_then(|at| at.checked_sub(1)),
        _ => return false,
    };
    if let Some(next) = next {
        tx.focus(keys[next].clone(), true);
        tx.scroll_into_view(keys[next].clone());
    }
    true
}

fn switch_row(app: &App, options: &Options, control: &Control) -> El {
    let on = is_on(control);
    let label = options::label(control);
    let change = options.change(control);
    let press = change.clone();
    let toggle = switch(app, option_key(control), label, on, move |app, on, tx| {
        change(app, tx, OptionValue::Bool(on));
    });
    plain_row(app, format!("{}-row", option_key(control)))
        .py(4.0)
        .focusable(false)
        .child(option_text(app, label, on_off(app, on)))
        .child(toggle)
        .on_press(move |app: &mut App, tx: &mut Tx| press(app, tx, OptionValue::Bool(!on)))
}

/// Speed, Ultracode and, for a conversation, its permissions. None when the model has neither.
pub fn footer(app: &App, subject: &Subject, extra: Option<El>) -> Option<El> {
    let options = Options::of(subject);
    let groups = groups(options.known());
    let speed = groups.tiers.map(|it| tiers(app, it, options.change(it)));
    let speed = speed.or_else(|| groups.fast.map(|it| fast(app, it, options.change(it))));
    let ultracode = groups.ultracode.map(|control| {
        let change = options.change(control);
        let on = is_on(control);
        Button::new(options::label(control))
            .key("model-ultracode")
            .ghost()
            .size(ButtonSize::Sm)
            .lead(Icon::Workflow)
            .pressed(on)
            .on_press(move |app, tx| change(app, tx, OptionValue::Bool(!on)))
            .build(app)
    });
    if speed.is_none() && ultracode.is_none() && extra.is_none() {
        return None;
    }
    let line = row()
        .w_full()
        .h(44.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .border_sides([1.0, 0.0, 0.0, 0.0], app.colors.hairline)
        .children(speed)
        .children(ultracode)
        .child(el().grow(1.0))
        .children(extra);
    Some(line)
}

fn tiers(
    app: &App,
    control: &Control,
    change: impl Fn(&mut App, &mut Tx, OptionValue) + Clone + 'static,
) -> El {
    let tiers: Vec<&SelectChoice> = choices(control).collect();
    let labels: Vec<&str> = tiers.iter().map(|it| it.label.as_str()).collect();
    let current = options::chosen(control).map(|it| &it.id);
    let at = tiers.iter().position(|it| Some(&it.id) == current).unwrap_or(0);
    let mut segments = Segmented::new("model-speed", &labels, at);
    for (index, tier) in tiers.iter().enumerate() {
        if speed(tier).is_some() {
            segments = segments.icon(index, Icon::Zap);
        }
        if let Some(help) = &tier.description {
            segments = segments.tooltip(index, help.clone());
        }
    }
    let ids: Vec<String> = tiers.iter().map(|it| it.id.clone()).collect();
    segments
        .on_change(move |app, at, tx| change(app, tx, OptionValue::Text(ids[at].clone())))
        .build(app)
}

fn fast(
    app: &App,
    control: &Control,
    change: impl Fn(&mut App, &mut Tx, OptionValue) + Clone + 'static,
) -> El {
    let labels = ["Standard", "Fast"].map(|it| t_in(app, "response speed", it, &[]));
    Segmented::new("model-speed", &labels, usize::from(is_on(control)))
        .icon(1, Icon::Zap)
        .on_change(move |app, at, tx| change(app, tx, OptionValue::Bool(at == 1)))
        .build(app)
}

/// The marks after the model's name on its button: level, speed and context size.
pub struct Summary {
    pub word: Option<String>,
    pub bars: Option<options::Bars>,
    pub speed: Option<Speed>,
    pub ultracode: bool,
    pub context: Option<String>,
}

pub fn summary(app: &App, subject: &Subject) -> Summary {
    let options = Options::of(subject);
    let groups = groups(options.known());
    let typed = groups.effort.map_or(Ultrathink::None, |it| options.typed(it));
    // The type is not exported by t3-prefs. Its default is the word, the other choice is bars.
    let shows_word = t3_prefs::client::settings(app).effort_display == Default::default();
    let mut bars = None;
    let word = match groups.effort {
        None => None,
        Some(_) if typed != Ultrathink::None => Some("Ultrathink".to_owned()),
        Some(control @ Control::Boolean { label, .. }) => {
            let text = if is_on(control) { "{option} On" } else { "{option} Off" };
            Some(t(app, text, &[("option", label.as_str().into())]))
        }
        Some(control) => {
            let level = options::bars(control).filter(|it| !it.is_special && !shows_word);
            bars = level;
            let word = options::chosen(control).map(|it| it.label.clone());
            word.filter(|_| bars.is_none())
        }
    };
    let tier = groups.tiers.and_then(options::chosen).and_then(speed);
    let fast = groups.fast.filter(|it| is_on(it)).map(|_| Speed::Fast);
    let context = options.known().iter().find(|it| options::id(it) == "contextWindow");
    Summary {
        word,
        bars,
        speed: tier.or(fast),
        ultracode: groups.ultracode.is_some_and(is_on),
        context: context.and_then(options::chosen).map(|it| it.label.clone()),
    }
}

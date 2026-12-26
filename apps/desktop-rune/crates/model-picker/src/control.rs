//! The controls in the composer's footer: the model button, permissions and the context meter.

use std::rc::Rc;

use rune::{Color, El, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{keys, t, t_in};
use t3_ui::{Icon, font, icon, outline_badge};

use crate::choice::{Situation, State, ask_mode_limits, pick_model, pick_options};
use crate::effort::{self, Summary};
use crate::mark::Mark;
use crate::options::{Bars, Speed};
use crate::picker::{self, Change, OnChange, Subject};
use crate::provider::Entry;
use crate::rows::open_provider_settings;
use crate::{context, permissions};

fn key(thread: &ThreadRef) -> String {
    format!("model-picker:{}:{}", thread.environment, thread.thread)
}

fn with_subject<R>(thread: &ThreadRef, now: &Situation, then: impl FnOnce(&Subject) -> R) -> R {
    let of = thread.clone();
    let change: OnChange = Rc::new(move |app: &mut App, tx: &mut Tx, change| match change {
        Change::Model { instance, model, more } => {
            pick_model(app, tx, &of, &instance, &model, more);
            ask_mode_limits(app, &of);
        }
        Change::Options { options, is_effort } => pick_options(app, tx, &of, options, is_effort),
    });
    then(&Subject {
        key: &key(thread),
        environment: &thread.environment,
        catalog: &now.catalog,
        shown: &now.shown,
        lock: now.lock.as_ref(),
        several: now.several(),
        ultrathink: now.ultrathink,
        keep_hidden: now.has_started,
        change,
    })
}

pub fn view(app: &App, thread: &ThreadRef) -> El {
    if app.route == t3_core::Route::Home && t3_core::ChatPane::Side.thread(app) != Some(thread) {
        app.get::<State>().picker.thread.replace(Some(thread.clone()));
    }
    let now = Situation::of(app, thread);
    let key = key(thread);
    let anchor = format!("{key}-trigger");
    let trigger = with_subject(thread, &now, |subject| {
        picker::popup(app, subject, &anchor, || Some(permissions::menu(app, thread, &now)));
        model_button(app, thread, subject, &now)
    });
    row()
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .items_center()
        .child(trigger.key(anchor))
        .children(permissions::chip(app, thread, &now))
        .children(context::meter(app, thread))
}

/// A quiet button of the composer: dim until pointed at.
pub fn button(app: &App) -> El {
    let c = &app.colors;
    row()
        .h(28.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(8.0)
        .hover_group()
        .hover_fill(c.hover())
        .focus_ring(1.5, -1.5, c.focus)
        .focusable(true)
        .press_on_return()
}

/// `ink` is the colour at rest.
pub fn dim(app: &App, ink: Color, content: El) -> El {
    content.color(ink).group_color(app.colors.text)
}

fn model_button(app: &App, thread: &ThreadRef, subject: &Subject, now: &Situation) -> El {
    let environment = subject.environment.to_owned();
    let is_open = t3_ui::is_open(app, subject.key);
    let ink = if is_open { app.colors.text } else { app.colors.text_muted };
    let base = button(app).shrink().min_w(52.0).expanded(is_open);
    let base = if is_open { base.fill(app.colors.hover()) } else { base };
    let Some(entry) = subject.entry() else {
        return without_provider(app, subject, now, base);
    };
    let key = subject.key.to_owned();
    let thread = thread.clone();
    let press = move |app: &mut App, tx: &mut Tx| {
        ask_mode_limits(app, &thread);
        picker::toggle(app, tx, &key, &environment);
    };
    if let [_, _, ..] = subject.several {
        return several(app, subject, base, ink).on_press(press);
    }
    let summary = effort::summary(app, subject);
    let label = Label::of(app, subject, entry);
    let mut help = vec![label.full.clone()];
    help.extend(summary.words(app));
    let description = help.join(" \u{b7} ");
    base.label(description.clone())
        .help(description)
        .help_keys(keys::keycaps(app, "modelPicker.toggle"))
        .child(Mark::of(&subject.catalog.entries, entry).view(app, 16.0))
        .child(dim(
            app,
            ink,
            text(label.short).font(font::BODY_MEDIUM).truncate().shrink().max_w(224.0),
        ))
        .children(suffix(app, &summary, ink))
        .children(label.is_unavailable.then(|| unavailable(app)))
        .on_press(press)
}

/// How the chosen model is written on its button.
pub struct Label {
    pub short: String,
    full: String,
    pub is_unavailable: bool,
}

impl Label {
    pub fn of(app: &App, subject: &Subject, entry: &Entry) -> Self {
        let slug = &subject.shown.model;
        if slug.is_empty() || slug == "antigravity-default" && entry.driver() == "antigravity" {
            let choose = t(app, "Choose model", &[]);
            return Self { short: choose.clone(), full: choose, is_unavailable: false };
        }
        match subject.catalog.model(entry, slug) {
            Some(model) => Self {
                short: model.short_name(entry.driver()),
                full: model.it.name.clone(),
                is_unavailable: false,
            },
            None => Self {
                short: slug.clone(),
                full: slug.clone(),
                is_unavailable: entry.lists_at_runtime(),
            },
        }
    }
}

impl Summary {
    fn words(&self, app: &App) -> Vec<String> {
        let speed = self.speed.map(|speed| match speed {
            Speed::Fast => t_in(app, "response speed", "Fast", &[]),
            Speed::Ultrafast => "Ultrafast".to_owned(),
        });
        let level = self.word.clone().or_else(|| self.bars.as_ref().map(|it| it.label.clone()));
        let ultracode = self.ultracode.then(|| "Ultracode".to_owned());
        [level, speed, ultracode, self.context.clone()].into_iter().flatten().collect()
    }
}

pub fn suffix(app: &App, summary: &Summary, ink: Color) -> Option<El> {
    let word = summary
        .word
        .as_ref()
        .map(|word| dim(app, ink, text(word.clone()).font(font::BODY).truncate().max_w(96.0)));
    let level = summary.bars.as_ref().map(|it| bars(app, it, ink));
    let speed = summary.speed.map(|speed| {
        let bolt = || dim(app, ink, icon(Icon::Zap, 13.0));
        // Two bolts overlap by half for the faster of the two.
        let second = (speed == Speed::Ultrafast).then(|| el().w(6.0).h(13.0).child(bolt()));
        row().children(second).child(bolt())
    });
    let ultracode = summary.ultracode.then(|| dim(app, ink, icon(Icon::Workflow, 13.0)));
    let context = summary.context.as_ref().map(|context| {
        dim(app, ink, text(context.clone()).font(font::SMALL).truncate().max_w(96.0))
    });
    let parts: Vec<El> = [word, level, speed, ultracode, context].into_iter().flatten().collect();
    (!parts.is_empty()).then(|| row().gap(6.0).items_center().children(parts))
}

fn bars(app: &App, level: &Bars, ink: Color) -> El {
    const TALLEST: f32 = 12.0;
    let count = level.count.max(1);
    let step = (TALLEST / 2.0 / (count.max(2) - 1) as f32).round().max(1.0);
    let bars = (0..count).map(|at| {
        let height = TALLEST - (count - 1 - at) as f32 * step;
        let bar = el().size(2.0, height).radius(1.0).fill(ink).group_fill(app.colors.text);
        if at < level.filled { bar } else { bar.opacity(0.4) }
    });
    row().h(14.0).gap(2.0).items_end().label(level.label.clone()).children(bars)
}

fn unavailable(app: &App) -> El {
    let context = "badge on a model that cannot be selected";
    outline_badge(app, t_in(app, context, "Unavailable", &[]))
}

fn several(app: &App, subject: &Subject, base: El, ink: Color) -> El {
    let entries = &subject.catalog.entries;
    let mut names = Vec::new();
    let mut marks: Vec<El> = Vec::new();
    for picked in subject.several {
        let Some(entry) = subject.catalog.entry(&picked.instance_id) else { continue };
        let model = subject.catalog.model(entry, &picked.model);
        names.push(model.map_or_else(
            || t3_prefs::server::readable_slug(&picked.model),
            |it| it.short_name(entry.driver()),
        ));
        marks.push(Mark::of(entries, entry).view(app, 16.0));
    }
    let more = |hidden: usize| t3_prefs::t!(app, "{n} more", n = hidden as i64);
    let mut label = names[..names.len().min(2)].join(", ");
    if names.len() > 2 {
        label = format!("{label}, {}", more(names.len() - 2));
    }
    let hidden = marks.len().saturating_sub(3);
    marks.truncate(3);
    let count = (hidden > 0)
        .then(|| text(format!("+{hidden}")).font(font::TINY).color(app.colors.text_muted));
    base.label(names.join(", "))
        .help(names.join(", "))
        .child(row().gap(3.0).items_center().children(marks).children(count))
        .child(dim(app, ink, text(label).font(font::BODY_MEDIUM).truncate().shrink().max_w(224.0)))
}

/// Nothing can run: a way to the settings when that helps, else the thread's own model, still.
fn without_provider(app: &App, subject: &Subject, now: &Situation, base: El) -> El {
    let c = &app.colors;
    if !t3_prefs::server::is_loaded(app, subject.environment) {
        let Some(own) = &now.own else { return el() };
        let name = text(t3_prefs::server::readable_slug(&own.model))
            .font(font::BODY_MEDIUM)
            .color(c.text_muted);
        return base.disabled(true).child(name.truncate().shrink().max_w(224.0));
    }
    let mut entries = subject.catalog.entries.iter();
    let can_help = entries.any(|entry| subject.allows(entry) && subject.needs_setup(entry));
    let mark = icon(Icon::TriangleAlert, 16.0).color(c.attention);
    if can_help {
        let label = t(app, "Open provider settings", &[]);
        return base
            .min_w(28.0)
            .label(label.clone())
            .help(label)
            .child(mark)
            .on_press(open_provider_settings);
    }
    let none = t(app, "No provider available", &[]);
    base.aria_disabled(true).child(mark).child(
        col().shrink().child(text(none).font(font::BODY_MEDIUM).color(c.text_muted).truncate()),
    )
}

pub fn toggle(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if Situation::of(app, thread).shown.instance.is_none() {
        return;
    }
    ask_mode_limits(app, thread);
    picker::toggle(app, tx, &key(thread), &thread.environment);
}

/// Opens the picker with the focus on the level in use.
pub fn open_levels(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    toggle(app, tx, thread);
    let now = Situation::of(app, thread);
    let level = with_subject(thread, &now, |subject| {
        effort::first(&effort::levels(app, subject)).map(|level| level.key.clone())
    });
    if let Some(level) = level {
        tx.focus_when_shown(level, true);
    }
}

pub fn open_permissions(app: &mut App, tx: &mut Tx, thread: &ThreadRef) {
    if !t3_ui::is_open(app, &key(thread)) {
        toggle(app, tx, thread);
    }
    if t3_ui::is_open(app, &key(thread)) {
        t3_ui::toggle(app, tx, permissions::MENU);
    }
}

//! How full the agent's context window is, and what the thread cost so far.

use rune::{Color, El, col, el, row, text};
use rune_kit::Placement;
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t, tr};
use t3_store::{ContextUsage, Store};
use t3_ui::{Tone, font, hover_card, motion, progress_ring};

use crate::cost::Breakdown;
use crate::spending;

/// None until the agent has said how much it used.
pub fn meter(app: &App, thread: &ThreadRef) -> Option<El> {
    let usage = app.get::<Store>().detail(thread)?.context_usage()?;
    let c = &app.colors;
    let limit = usage.max_tokens.filter(|max| *max > 0);
    let used = tokens(usage.used_tokens);
    let share = limit.map(|max| (usage.used_tokens as f32 / max as f32).min(1.0));
    let percent = share.map(|share| format!("{}%", percent(share)));
    let title = match &percent {
        Some(percent) => t(app, "Context: {used} used", &[("used", percent.as_str().into())]),
        None => t(app, "Context: {tokens} tokens used", &[("tokens", used.as_str().into())]),
    };
    let ink = match share {
        Some(share) if share >= 0.9 => Tone::Error.color(app),
        Some(share) if share >= 0.8 => Tone::Warning.color(app),
        _ => c.text_muted,
    };
    let ink_strong = if ink == c.text_muted { c.text } else { ink };
    let shown = percent.clone().unwrap_or_else(|| used.clone());
    let ring = share.map(|share| progress_ring(app, title.clone(), share, 14.0));
    let (open, close) = (thread.clone(), thread.clone());
    let trigger = row()
        .h(28.0)
        .px(6.0)
        .gap(6.0)
        .items_center()
        .role("status")
        .label(title.clone())
        .on_mount(move |app: &mut App, _| spending::show(app, open.clone()))
        .on_unmount(move |app: &mut App, _| spending::hide(app, &close))
        .children(ring)
        .child(text(shown).font(font::SMALL).font_features([(*b"tnum", 1)]).color(ink));
    let parts = parts(usage);
    let card = || {
        let head = row()
            .w_full()
            .items_center()
            .child(text(t(app, "Context", &[])).font(font::SMALL_MEDIUM).color(c.text).grow(1.0))
            .children(percent.as_ref().map(|percent| number(app, "percent", percent, ink_strong)));
        let bar = limit.map(|max| bar(app, usage, &parts, max));
        let of_limit = match limit {
            Some(max) => {
                let max = tokens(max);
                let args = [("used", used.as_str().into()), ("max", max.as_str().into())];
                t(app, "{used} of {max} tokens", &args)
            }
            None => title.clone(),
        };
        let line = |mark: El, name: String, count: u64| {
            row()
                .w_full()
                .h(20.0)
                .gap(8.0)
                .items_center()
                .child(row().size(8.0, 8.0).center().items_center().child(mark))
                .child(text(name.clone()).font(font::SMALL).color(c.text_muted).grow(1.0))
                .child(number(app, &name, &tokens(count), c.text_prose))
        };
        let dot = |color: Color| el().size(8.0, 8.0).radius(2.5).fill(color);
        let lines = parts
            .iter()
            .map(|(part, count)| line(dot(part.color(app)), t(app, part.name(), &[]), *count));
        let free = limit.map(|max| {
            let mark = dot(c.text.alpha(TRACK));
            line(mark, t(app, "Available", &[]), max.saturating_sub(usage.used_tokens))
        });
        let compacts = usage.auto_compact_threshold.filter(|at| *at > 0).map(|at| {
            let mark = el().size(2.0, 10.0).radius(1.0).fill(c.text_prose);
            line(mark, t(app, "Compacts at", &[]), at)
        });
        col()
            .w(224.0)
            .gap(8.0)
            .child(head)
            .children(bar)
            .child(text(of_limit).font(font::SMALL).color(c.text_faint))
            .child(col().w_full().children(lines).children(free).children(compacts))
            .children(spending::get(app, thread).and_then(|it| cost(app, thread, it)))
    };
    let key = format!("composer-context:{}:{}", thread.environment, thread.thread);
    Some(hover_card(app, &key, trigger, Placement::Top, card))
}

/// None for an agent whose turns say neither what they used nor how long they took.
fn cost(app: &App, thread: &ThreadRef, spent: &Breakdown) -> Option<El> {
    let c = &app.colors;
    let several = spent.models.len() > 1;
    let speed = |speed: u64| t(app, "{speed} tok/s", &[("speed", (speed as i64).into())]);
    let line = |name: String| {
        let name = text(name).font(font::SMALL).color(c.text_muted).grow(1.0).min_w(0.0).truncate();
        row().w_full().h(20.0).gap(8.0).items_center().child(name)
    };
    let head = spent.total.map(|total| {
        row()
            .w_full()
            .items_center()
            .child(text(t(app, "Cost", &[])).font(font::SMALL_MEDIUM).color(c.text).grow(1.0))
            .child(number(app, "cost", &usd(app, total.input + total.output), c.text))
    });
    let sides = spent.total.into_iter().flat_map(|total| {
        [("In", total.input), ("Out", total.output)].map(|(name, value)| {
            line(t(app, name, &[])).child(number(app, name, &usd(app, value), c.text_prose))
        })
    });
    let models = spent.models.iter().filter_map(|model| {
        let of_model = model.speed.map(speed);
        if of_model.is_none() && model.cost.is_none() {
            return None;
        }
        if !several {
            let shown = number(app, "speed", &of_model?, c.text_prose);
            return Some(line(t(app, "Speed", &[])).child(shown));
        }
        let shown = of_model.map(|it| text(it).font(font::SMALL).color(c.text_faint));
        let price = model.cost.map(|cost| {
            number(app, &model.name, &usd(app, cost.input + cost.output), c.text_prose)
        });
        Some(line(model_name(app, thread, &model.name)).children(shown).children(price))
    });
    let mut sides: Vec<El> = sides.collect();
    let mut models: Vec<El> = models.collect();
    if !several {
        sides.append(&mut models);
    }
    let groups = [sides, models].into_iter().filter(|lines| !lines.is_empty());
    let groups: Vec<El> = groups.map(|lines| col().w_full().children(lines)).collect();
    if groups.is_empty() {
        return None;
    }
    let rule = el().w_full().h(1.0).fill(c.hairline);
    Some(col().w_full().gap(8.0).child(rule).children(head).children(groups))
}

fn model_name(app: &App, thread: &ThreadRef, slug: &str) -> String {
    let store = app.get::<Store>();
    let instance = store.thread(thread).map(|it| &*it.model_selection.instance_id);
    server::model_name(app, &thread.environment, instance.unwrap_or_default(), slug)
}

fn usd(app: &App, value: f64) -> String {
    let least = value > 0.0 && value < 0.01;
    if least { format!("<{}", tr(app).usd(0.01)) } else { tr(app).usd(value) }
}

/// How strong the empty part of the bar is, over the card.
const TRACK: f32 = 0.12;

/// What fills the context.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Part {
    Cached,
    New,
    Output,
    /// Not told apart by the agent.
    Used,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Part::Cached => "Cached",
            Part::New => "New",
            Part::Output => "Output",
            Part::Used => "Used",
        }
    }

    fn color(self, app: &App) -> Color {
        let c = &app.colors;
        match self {
            Part::Cached | Part::Used => c.accent,
            Part::New => c.accent.alpha(0.5),
            Part::Output => c.text_muted,
        }
    }
}

/// The parts add up to what is used. Some agents count a whole turn's tokens instead of what the
/// context holds now; those say nothing about its parts.
pub(crate) fn parts(usage: &ContextUsage) -> Vec<(Part, u64)> {
    let used = usage.used_tokens;
    let whole = vec![(Part::Used, used)];
    let Some(cached) = usage.cached_input_tokens else { return whole };
    let output = usage.output_tokens.unwrap_or(0);
    match used.checked_sub(output).and_then(|input| input.checked_sub(cached)) {
        Some(new) if usage.input_tokens.is_none_or(|input| input <= used) => {
            vec![(Part::Cached, cached), (Part::New, new), (Part::Output, output)]
        }
        _ => whole,
    }
}

/// The whole context from left to right, with a line where it compacts.
fn bar(app: &App, usage: &ContextUsage, parts: &[(Part, u64)], max: u64) -> El {
    let share = |count: u64| (count as f32 / max as f32).min(1.0);
    let fills = parts.iter().filter(|(_, count)| *count > 0).map(|(part, count)| {
        el().key(part.name()).w_frac(share(*count)).min_w(2.0).h_full().fill(part.color(app))
    });
    let track = row()
        .absolute(0.0, 2.0)
        .w_full()
        .h(8.0)
        .radius(4.0)
        .clip_rounded(4.0)
        .fill(app.colors.text.alpha(TRACK))
        .children(fills);
    let at = usage.auto_compact_threshold.filter(|at| *at > 0 && *at < max).map(|at| {
        el().pin_frac(Some(share(at)), Some(0.0), None, None)
            .w(2.0)
            .h(12.0)
            .radius(1.0)
            .fill(app.colors.text_prose)
    });
    el().w_full().h(12.0).a11y_hidden().child(track).children(at)
}

fn number(app: &App, key: &str, value: &str, color: Color) -> El {
    motion::number(app, format!("context-{key}"), value, font::SMALL_MEDIUM, color)
}

fn percent(share: f32) -> String {
    let percent = share * 100.0;
    if percent < 10.0 {
        let text = format!("{percent:.1}");
        text.strip_suffix(".0").map(str::to_owned).unwrap_or(text)
    } else {
        format!("{percent:.0}")
    }
}

/// 940, 9.9k, 120k, 1.2m.
pub fn tokens(count: u64) -> String {
    let short = |value: f64, unit: &str| {
        let text = format!("{value:.1}");
        format!("{}{unit}", text.strip_suffix(".0").unwrap_or(&text))
    };
    match count {
        0..1_000 => count.to_string(),
        1_000..10_000 => short(count as f64 / 1e3, "k"),
        10_000..999_500 => format!("{:.0}k", count as f64 / 1e3),
        _ => short(count as f64 / 1e6, "m"),
    }
}

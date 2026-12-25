//! The small summary after the title and its per-model breakdown.
use rune::{Cx, El, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{server, t, tr};
use t3_store::Thread;
use t3_ui::{Placement, Popover, agent_icon, font, hover_card, is_open, motion};

use crate::cost::{Breakdown, Cost};
use crate::spending;

pub fn summary(app: &App, cx: &Cx<App>, target: &ThreadRef, thread: &Thread) -> El {
    // Measure the span between fixed edges, independent of which numbers are currently shown.
    let left = cx.window_layout_with("crumbs", |[x, ..]| x);
    let right = cx.window_layout_with("tools", |[x, ..]| x);
    let room = right.zip(left).map_or(0.0, |(right, left)| right - left);
    let instance = if thread.provider_instance_id.is_empty() {
        &thread.model_selection.instance_id
    } else {
        &thread.provider_instance_id
    };
    let provider = server::provider(app, &target.environment, instance);
    let driver = provider.map_or(instance.as_ref(), |p| p.driver.as_ref());
    let model = &thread.model_selection.model;
    let name = provider
        .and_then(|p| p.models.iter().find(|it| it.slug == model.as_ref()))
        .map_or(model.as_ref(), |it| it.name.as_ref());
    let data = spending::get(app, target);
    let total = data.and_then(|it| it.total);
    let speed = data.and_then(|it| it.models.iter().find(|it| it.name == model.as_ref())?.speed);
    let c = &app.colors;
    let mark = || match driver {
        "grok" | "xai" => t3_ui::brand(app, t3_ui::Brand::Xai, 14.0),
        _ => agent_icon(app, driver, 14.0),
    };
    let key = format!("header-usage-{}-{}", target.environment, target.thread);
    let show = target.clone();
    let hide = target.clone();
    let mut trigger = row()
        .h(28.0)
        .px(5.0)
        .items_center()
        .gap(7.0)
        .radius(6.0)
        .no_window_drag()
        .hover_fill(c.hover())
        .focus_ring(1.5, -1.5, c.focus)
        .role("button")
        .focusable(true)
        .press_on_return()
        .on_mount(move |app: &mut App, _| spending::show(app, show.clone()))
        .on_unmount(move |app: &mut App, _| spending::hide(app, &hide))
        .child(mark());
    if room >= 265.0 {
        trigger =
            trigger.child(text(name).font(font::SMALL).color(c.text_muted).max_w(120.0).truncate());
    }
    let amount = |id, value, source| {
        let words = t(app, source, &[("cost", short_usd(value).into())]);
        motion::number(app, id, words, font::SMALL, c.text_muted)
    };
    if let Some(cost) = total
        && room >= 495.0
    {
        trigger = trigger
            .child(amount("thread-in", cost.input, "{cost} in").w(60.0))
            .child(amount("thread-out", cost.output, "{cost} out").w(67.0));
    }
    if let Some(speed) = speed
        && room >= 585.0
    {
        trigger = trigger.child(
            motion::number(app, "thread-speed", speed_text(app, speed), font::SMALL, c.text_muted)
                .w(66.0)
                .help(speed_help(app)),
        );
    }
    let label =
        total.map_or_else(|| name.to_string(), |cost| format!("{name}, {}", cost.label(app)));
    let trigger = trigger.label(label.clone());
    let card = || breakdown(app, mark(), name, model, data);
    let trigger = if is_open(app, &key) {
        trigger
    } else {
        hover_card(app, &key, trigger, Placement::BottomStart, card)
    };
    Popover::new(key).label(label).padding(12.0).build(app, trigger, card)
}

fn speed_text(app: &App, value: u64) -> String {
    t(app, "{speed} tok/s", &[("speed", (value as i64).into())])
}

fn speed_help(app: &App) -> String {
    t(
        app,
        "Estimated average output speed for this model in this thread, excluding tool time and waits.",
        &[],
    )
}

fn breakdown(app: &App, mark: El, name: &str, model: &str, data: Option<&Breakdown>) -> El {
    let c = &app.colors;
    let models = data.map_or(&[][..], |it| it.models.as_slice());
    let total = data.and_then(|it| it.total);
    let line = |title: &str, speed: Option<u64>| {
        row()
            .grow(1.0)
            .min_w(0.0)
            .items_center()
            .gap(8.0)
            .child(
                text(title)
                    .font(font::SMALL)
                    .color(c.text)
                    .grow(1.0)
                    .min_w(0.0)
                    .truncate()
                    .help(title),
            )
            .children(speed.map(|value| {
                text(speed_text(app, value))
                    .font(font::SMALL.features("'tnum' 1"))
                    .color(c.text_muted)
                    .help(speed_help(app))
            }))
    };
    let single = matches!(models, [one] if model == one.name);
    let speed = single.then(|| models[0].speed).flatten();
    let heading = if models.len() > 1 { t(app, "API equivalent", &[]) } else { name.to_owned() };
    let mut panel = col()
        .w(274.0)
        .gap(8.0)
        .child(row().w_full().gap(8.0).items_center().child(mark).child(line(&heading, speed)));
    if let Some(cost) = total {
        let label = if models.len() > 1 { cost.split(app) } else { cost.label(app) };
        panel = panel
            .child(text(label).font(font::SMALL.features("'tnum' 1")).color(c.text_prose).wrap());
    }
    if single || models.is_empty() {
        return panel;
    }
    let entries = models.iter().map(|model| {
        let price = model.cost.map(|cost| {
            text(cost.split(app))
                .font(font::TINY.features("'tnum' 1"))
                .color(c.text_muted)
                .help(cost.label(app))
        });
        col()
            .key(model.name.clone())
            .w_full()
            .child(line(&model.name, model.speed).w_full())
            .children(price)
    });
    let list = col().w_full().gap(6.0).children(entries);
    let list =
        if models.len() > 4 { list.max_h(168.0).scroll(rune::ScrollSpec::default()) } else { list };
    panel.child(el().w_full().h(1.0).fill(c.hairline)).child(list)
}

fn short_usd(value: f64) -> String {
    match value {
        0.0 => "$0".into(),
        ..0.01 => "<$0.01".into(),
        ..100.0 => format!("${value:.2}"),
        ..999.5 => format!("${value:.0}"),
        ..9999.5 => {
            let rounded = value.round() as u64;
            format!("${},{:03}", rounded / 1000, rounded % 1000)
        }
        ..999_500.0 => format!("${:.0}k", value / 1000.0),
        _ => format!("${:.1}m", value / 1e6),
    }
}

impl Cost {
    fn split(self, app: &App) -> String {
        self.words(app, "{input} in, {output} out")
    }

    fn label(self, app: &App) -> String {
        self.words(app, "{input} in, {output} out at API prices")
    }

    fn words(self, app: &App, source: &str) -> String {
        let amount = |value| {
            let price = tr(app).usd(value);
            if value > 0.0 && value < 0.01 { format!("<{}", tr(app).usd(0.01)) } else { price }
        };
        t(
            app,
            source,
            &[("input", amount(self.input).into()), ("output", amount(self.output).into())],
        )
    }
}

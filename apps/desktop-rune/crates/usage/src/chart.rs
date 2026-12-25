//! Usage over time, one line per provider. The lines settle once when figures first arrive and
//! glide to new ones after that.

use std::rc::Rc;

use rune::{Color, Cx, El, LineCap, PointerEvent, Shape, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::{t, tr};
use t3_ui::{font, motion};

use crate::look::{self, tabular};
use crate::merge::{Amount, Merged, Period};
use crate::state::{Metric, Usage, Waiting};
use crate::window::Window;
use crate::wire::Provider;

pub const HEIGHT: f32 = 224.0;
/// Room above the highest gridline, for half of a line's width and its label.
const TOP: f32 = 7.0;
const TICKS: usize = 4;
/// Points along each line, however many periods it covers, so one range can turn into another.
const SAMPLES: usize = 240;
const LINES: usize = Provider::ALL.len();

/// Where the pointer is over a chart.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hover {
    pub chart: &'static str,
    pub at: [f32; 2],
    pub size: [f32; 2],
}

pub struct Chart<'a> {
    pub key: &'static str,
    pub window: &'a Window,
    pub periods: &'a Rc<Vec<String>>,
    pub merged: &'a Merged,
    pub metric: Metric,
    pub providers: &'a [Provider],
    pub waiting: &'a Waiting,
    pub height: f32,
}

pub fn measure(amount: &Amount, metric: Metric) -> f64 {
    if metric == Metric::Tokens { amount.tokens } else { amount.cost }
}

pub fn write(app: &App, value: f64, metric: Metric) -> String {
    if metric == Metric::Tokens { look::tokens(app, value) } else { tr(app).usd(value) }
}

/// The lines at one moment: heights from 0 to 1, and how strongly each is drawn.
#[derive(Clone, PartialEq)]
struct Pose {
    heights: Vec<f32>,
    ink: [f32; LINES],
}

impl Pose {
    fn mix(from: &Self, to: &Self, share: f32) -> Self {
        let mix = |(from, to): (&f32, &f32)| from + (to - from) * share;
        Self {
            heights: from.heights.iter().zip(&to.heights).map(mix).collect(),
            ink: std::array::from_fn(|line| mix((&from.ink[line], &to.ink[line]))),
        }
    }

    fn draw(&self, [width, height]: [f32; 2], colors: &[(usize, Color)], shape: Shape) -> Shape {
        let step = width / (SAMPLES - 1) as f32;
        let points = |line: usize| -> Vec<[f32; 2]> {
            let heights = &self.heights[line * SAMPLES..(line + 1) * SAMPLES];
            let y = |share: &f32| height - share * (height - TOP);
            heights.iter().enumerate().map(|(at, share)| [at as f32 * step, y(share)]).collect()
        };
        let visible = colors.iter().filter(|(line, _)| self.ink[*line] > 0.01);
        let shape = visible.clone().fold(shape, |shape, &(line, color)| {
            let mut area = points(line);
            area.extend([[width, height], [0.0, height]]);
            shape.fill(area, color.alpha(0.12 * self.ink[line]))
        });
        visible.fold(shape, |shape, &(line, color)| {
            shape.stroke(points(line), 2.0, color.alpha(self.ink[line]))
        })
    }
}

/// A curve through `values` that never rises above or falls below its neighbours.
pub fn curve(values: &[f64], samples: usize) -> Vec<f32> {
    let Some(last) = values.len().checked_sub(1).filter(|last| *last > 0) else {
        return vec![values.first().copied().unwrap_or(0.0) as f32; samples];
    };
    let slopes: Vec<f64> = values.windows(2).map(|pair| pair[1] - pair[0]).collect();
    let mut tangents: Vec<f64> = (0..=last)
        .map(|at| match (at.checked_sub(1).map(|at| slopes[at]), slopes.get(at)) {
            (Some(before), Some(&after)) if before * after <= 0.0 => 0.0,
            (Some(before), Some(&after)) => (before + after) / 2.0,
            (before, after) => before.or(after.copied()).unwrap_or(0.0),
        })
        .collect();
    for (at, &slope) in slopes.iter().enumerate() {
        if slope == 0.0 {
            (tangents[at], tangents[at + 1]) = (0.0, 0.0);
            continue;
        }
        let steepness = (tangents[at] / slope).hypot(tangents[at + 1] / slope);
        if steepness > 3.0 {
            tangents[at] *= 3.0 / steepness;
            tangents[at + 1] *= 3.0 / steepness;
        }
    }
    let sample = |index: usize| {
        let x = index as f64 / (samples - 1) as f64 * last as f64;
        let at = (x as usize).min(last - 1);
        let t = x - at as f64;
        let (t2, t3) = (t * t, t * t * t);
        let value = (2.0 * t3 - 3.0 * t2 + 1.0) * values[at]
            + (t3 - 2.0 * t2 + t) * tangents[at]
            + (3.0 * t2 - 2.0 * t3) * values[at + 1]
            + (t3 - t2) * tangents[at + 1];
        value as f32
    };
    (0..samples).map(sample).collect()
}

/// Round gridlines up to at least `peak`. Steps under `smallest` would repeat a label.
pub fn scale(peak: f64, smallest: f64) -> Vec<f64> {
    if peak <= 0.0 {
        return vec![0.0];
    }
    let raw = peak / TICKS as f64;
    let magnitude = 10f64.powf(raw.log10().floor());
    let step = match raw / magnitude {
        over if over > 5.0 => 10.0,
        over if over > 2.0 => 5.0,
        over if over > 1.0 => 2.0,
        _ => 1.0,
    };
    let step = (step * magnitude).max(smallest);
    (0..=(peak / step).ceil() as usize).map(|tick| tick as f64 * step).collect()
}

impl Chart<'_> {
    fn totals(&self, period: &str) -> Option<&Period> {
        let totals = if self.window.hourly() { &self.merged.hourly } else { &self.merged.daily };
        totals.get(period)
    }

    fn values(&self, provider: Provider) -> Vec<f64> {
        let value = |period: &String| {
            let amount = self.totals(period)?.by_provider.get(&provider)?;
            Some(measure(amount, self.metric))
        };
        self.periods.iter().map(|period| value(period).unwrap_or(0.0)).collect()
    }

    pub fn build(&self, app: &App, cx: &mut Cx<App>) -> El {
        let c = &app.colors;
        let usage = app.get::<Usage>();
        let translator = tr(app);
        let mut lines: Vec<(Provider, Vec<f64>)> =
            self.providers.iter().map(|&provider| (provider, self.values(provider))).collect();
        let total = |values: &Vec<f64>| values.iter().sum::<f64>();
        lines.sort_by(|a, b| total(&b.1).total_cmp(&total(&a.1)));
        // Every line starts at zero, so the highest one decides, not their sum.
        let peak = lines.iter().flat_map(|(_, values)| values).copied().fold(0.0, f64::max);
        let empty = peak == 0.0 && self.waiting.any();
        let ticks = match empty {
            true => (0..=TICKS).map(|tick| tick as f64).collect(),
            false => scale(peak, if self.metric == Metric::Tokens { 1.0 } else { 0.01 }),
        };
        let top = ticks.last().copied().unwrap_or(0.0);
        let height_of = |value: f64| if top > 0.0 { (value / top) as f32 } else { 0.0 };
        let y = |value: f64| self.height - height_of(value) * (self.height - TOP);

        let labels = ticks.iter().enumerate().filter(|_| !empty).map(|(index, &tick)| {
            let label = if tick == 0.0 { "0".into() } else { write(app, tick, self.metric) };
            text(label)
                .key(format!("tick-{index}"))
                .font(tabular(font::MICRO))
                .color(c.text_muted)
                .pin(None, Some(y(tick) - 6.0), Some(0.0), None)
        });
        let axis = el().w(56.0).h(self.height).a11y_hidden().children(labels);

        let mut grid = Vec::new();
        for (index, &tick) in ticks.iter().enumerate() {
            let line = el().key(format!("grid-{index}")).h(1.0).fill(c.border);
            grid.push(line.pin(Some(0.0), Some(y(tick) - 0.5), Some(0.0), None));
        }
        let mut goal = Pose { heights: vec![0.0; LINES * SAMPLES], ink: [0.0; LINES] };
        // The first time, the lines rise from the floor.
        let settled = usage.drawn.contains(self.key);
        for (provider, values) in &lines {
            let line = *provider as usize;
            goal.ink[line] = if self.waiting.on(*provider) { 0.4 } else { 1.0 };
            if settled {
                let shares: Vec<f64> = values.iter().map(|v| height_of(*v).into()).collect();
                goal.heights[line * SAMPLES..(line + 1) * SAMPLES]
                    .copy_from_slice(&curve(&shares, SAMPLES));
            }
        }
        // Lines on their way out keep their colour while they fade.
        let colors: Vec<(usize, Color)> = Provider::ALL
            .iter()
            .filter(|provider| !self.providers.contains(provider))
            .chain(lines.iter().map(|(provider, _)| provider))
            .map(|&provider| (provider as usize, provider.color(app)))
            .collect();
        let area = format!("{}-area", self.key);
        let rest = goal.clone();
        let drawn = el()
            .key(format!("{}-lines", self.key))
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .shape_between_morph(
                [area.clone()],
                goal,
                motion::LAYOUT,
                Pose::mix,
                move |sizes: Option<[[f32; 4]; 1]>, pose, shape| match sizes {
                    Some([[_, _, width, height]]) => {
                        pose.unwrap_or(&rest).draw([width, height], &colors, shape)
                    }
                    None => shape,
                },
            );

        let chart = self.key;
        let mut plot = el()
            .key(format!("{chart}-plot"))
            .grow(1.0)
            .min_w(0.0)
            .h(self.height)
            .label(self.spoken(app))
            .role("img")
            .on_mount(move |app: &mut App, tx: &mut Tx| {
                app.get_mut::<Usage>().drawn.insert(chart);
                tx.animated();
            })
            .on_unmount(move |app: &mut App, _: &mut Tx| {
                app.get_mut::<Usage>().drawn.remove(chart);
            })
            .on_pointer_move_local(move |app: &mut App, at: PointerEvent, _: &mut Tx| {
                let at = Hover {
                    chart,
                    at: [at.x.clamp(0.0, at.w), at.y.clamp(0.0, at.h)],
                    size: [at.w, at.h],
                };
                app.get_mut::<Usage>().hover = Some(at);
            })
            .on_hover_change(move |app: &mut App, over, _: &mut Tx| {
                let hover = &mut app.get_mut::<Usage>().hover;
                if !over && hover.is_some_and(|hover| hover.chart == chart) {
                    *hover = None;
                }
            })
            .children(grid)
            .child(el().key(area).pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)))
            .child(drawn);
        if let Some(hover) = usage.hover.filter(|hover| hover.chart == chart && hover.size[0] > 0.0)
            && let Some(last) = self.periods.len().checked_sub(1)
        {
            let index = (hover.at[0] / hover.size[0] * last as f32).round() as usize;
            let x = index as f32 / last.max(1) as f32 * hover.size[0];
            let line =
                Shape::new().line([0.5, TOP], [0.5, self.height], 1.0, LineCap::Butt, c.text_muted);
            plot = plot
                .child(el().key("cursor").w(1.0).h(self.height).absolute(x - 0.5, 0.0).shape(line))
                .child(self.tip(app, cx, hover, index.min(last)));
        }

        let label_at = |index: usize| {
            let label =
                self.periods.get(index).map(|period| self.window.label(&translator, period));
            text(label.unwrap_or_default().to_uppercase())
                .font(font::MICRO)
                .color(c.text_muted)
                .a11y_hidden()
        };
        let count = self.periods.len();
        col().w_full().gap(4.0).child(row().w_full().gap(8.0).child(axis).child(plot)).child(
            row()
                .w_full()
                .pl(64.0)
                .justify_between()
                .child(label_at(0))
                .child(label_at(count / 2))
                .child(label_at(count.saturating_sub(1))),
        )
    }

    /// The plot in words: each provider's total over the window.
    fn spoken(&self, app: &App) -> String {
        let title = match (self.window.hourly(), self.metric) {
            (true, Metric::Tokens) => t!(app, "Hourly processed tokens by provider"),
            (true, _) => t!(app, "Hourly cost by provider"),
            (false, Metric::Tokens) => t!(app, "Daily processed tokens by provider"),
            (false, _) => t!(app, "Daily cost by provider"),
        };
        let total = |&provider: &Provider| {
            let total = self.values(provider).iter().sum();
            format!("{} {}", provider.label(), write(app, total, self.metric))
        };
        let totals: Vec<String> = self.providers.iter().map(total).collect();
        format!("{title}. {}", totals.join(", "))
    }

    fn tip(&self, app: &App, cx: &mut Cx<App>, hover: Hover, index: usize) -> El {
        const GAP: f32 = 12.0;
        let c = &app.colors;
        let period = &self.periods[index];
        let totals = self.totals(period);
        let figure = |value: f64, waiting: bool| {
            text(write(app, value, self.metric)).font(tabular(font::SMALL)).color(if waiting {
                c.text_muted
            } else {
                c.text
            })
        };
        let line = || row().w_full().items_center().justify_between().gap(12.0);
        let rows = self.providers.iter().map(|&provider| {
            let amount = totals.and_then(|totals| totals.by_provider.get(&provider));
            let value = amount.map_or(0.0, |amount| measure(amount, self.metric));
            let name = row()
                .items_center()
                .gap(6.0)
                .child(provider.mark(app, 12.0))
                .child(look::muted(app, provider.label()));
            line().child(name).child(figure(value, self.waiting.on(provider)))
        });
        let total = totals.map_or(0.0, |totals| measure(&totals.total, self.metric));
        let key = format!("{}-tip", self.key);
        let [width, height] = cx.layout_size(&key).unwrap_or([190.0, 100.0]);
        let place = |at: f32, own: f32, whole: f32| {
            let after = at + GAP + own <= whole;
            let at = if after { at + GAP } else { at - GAP - own };
            at.clamp(0.0, (whole - own).max(0.0))
        };
        col()
            .key(key)
            .absolute(
                place(hover.at[0], width, hover.size[0]),
                place(hover.at[1], height, hover.size[1]),
            )
            .min_w(144.0)
            .px(10.0)
            .py(8.0)
            .radius(10.0)
            .fill(c.overlay)
            .border(1.0, c.overlay_border)
            .child(look::muted(app, self.window.full_label(&tr(app), period)).pb(4.0))
            .children(rows)
            .child(el().w_full().h(1.0).my(4.0).fill(c.hairline))
            .child(
                line()
                    .child(look::muted(app, t!(app, "Total")))
                    .child(figure(total, self.waiting.any())),
            )
    }
}

//! The part of a chart inside its axes.

use std::f32::consts::{FRAC_PI_2, TAU};

use rune::{Align, Color, Path};

use super::read::written;
use super::{Canvas, Chart, Kind, Plot, Range, Series, Stack};

impl Chart {
    pub(super) fn plot(&self, canvas: &mut Canvas, room: [f32; 4], scale: f32) {
        let has = |test: fn(&Kind) -> bool| self.plots.iter().any(|plot| test(&plot.kind));
        if has(|kind| matches!(kind, Kind::Pie { .. })) {
            return self.pies(canvas, room, scale);
        }
        if has(|kind| *kind == Kind::Radar) {
            return self.webs(canvas, room, scale);
        }
        let flat = has(|kind| matches!(kind, Kind::Scatter | Kind::Bubble));
        let across = has(|kind| *kind == Kind::Bar { across: true });
        let ranges = [false, true].map(|second| {
            let mut plots = self.plots.iter().filter(|plot| plot.second == second).peekable();
            plots.peek()?;
            Some(self.range(plots, usize::from(second)))
        });
        let Some(first) = ranges[0].or(ranges[1]) else { return };
        let ranges = [first, ranges[1].unwrap_or(first)];
        let has_second = !flat && !across && self.plots.iter().any(|plot| plot.second);
        let has_second = has_second && self.plots.iter().any(|plot| !plot.second);
        let names = self.plots.iter().map(|plot| &plot.names).max_by_key(|names| names.len());
        let longest = |plot: &Plot| plot.series.iter().map(|it| it.points.len()).max();
        let count = self.plots.iter().filter_map(longest).max().unwrap_or(0).max(1);
        let count = count.max(names.map_or(0, Vec::len));
        let name = |at: usize| {
            let own = names.and_then(|names| names.get(at)).cloned();
            own.unwrap_or_else(|| (at + 1).to_string())
        };
        // Points on a flat chart lie between two scales.
        let spread = flat.then(|| {
            let points = self.plots.iter().flat_map(|plot| &plot.series).flat_map(|it| &it.points);
            let (low, high) = bounds(points.map(|point| point.across));
            Range::around(low, high, &self.names)
        });

        // An area reaches both edges of the plot, unless it shares the names with bars or lines.
        let edges = self.plots.iter().all(|plot| plot.kind == Kind::Area);
        let marks = |scale: usize| -> Vec<(f32, String)> {
            let (range, axis) = (ranges[scale], &self.values[scale]);
            let own = |plot: &&Plot| plot.second == (scale == 1) && plot.stack != Stack::Share;
            let series = self.plots.iter().find(own).and_then(|plot| plot.series.first());
            let format = axis.format.as_ref();
            let format = format.or_else(|| series.and_then(|series| series.format.as_ref()));
            let shared = self.plots.iter().any(|plot| plot.stack == Stack::Share);
            let written = |value: f64| {
                if shared && format.is_none() {
                    format!("{:.0}%", value * 100.0)
                } else {
                    written(format, value)
                }
            };
            range.marks().map(|value| (range.share(value), written(value))).collect()
        };
        let along: Vec<(f32, String)> = match &spread {
            Some(range) => {
                let format = self.names.format.as_ref();
                range.marks().map(|at| (range.share(at), written(format, at))).collect()
            }
            None => (0..count).map(|at| (along(at, count, edges), name(at))).collect(),
        };
        let up = marks(0);
        let size = canvas.size;
        let line = size * 1.5;
        let widest = |list: &[(f32, String)], canvas: &Canvas| {
            list.iter().map(|(_, words)| canvas.wide(words)).fold(0.0, f32::max) + size * 0.8
        };
        let [mut x, mut y, mut width, mut height] = room;
        // Bars that run across have their names up the side.
        let (side, foot) = if across { (&along, &up) } else { (&up, &along) };
        let (side_axis, foot_axis) =
            if across { (&self.names, &self.values[0]) } else { (&self.values[0], &self.names) };
        for (axis, is_side) in [(side_axis, true), (foot_axis, false)] {
            let Some((title, size)) = &axis.title else { continue };
            let size = size.min(self.size * 1.2) * scale;
            let tall = size * 1.5;
            if is_side {
                // Set upright above the scale, where it stays readable.
                canvas.write(title, [x, y, width, tall], size, Align::Start, self.text);
                y += tall;
            } else {
                let place = [x, y + height - tall, width, tall];
                canvas.write(title, place, size, Align::Center, self.text);
            }
            height -= tall;
        }
        if !foot_axis.hidden {
            height -= line;
        }
        let side_width = if side_axis.hidden { 0.0 } else { widest(side, canvas).min(width * 0.4) };
        let is_right = side_axis.far && !has_second;
        let second = if has_second && !self.values[1].hidden { marks(1) } else { Vec::new() };
        let second_width = if second.is_empty() { 0.0 } else { widest(&second, canvas) };
        width -= side_width + second_width;
        x += if is_right { 0.0 } else { side_width };
        if !across {
            // Half of the topmost number stands above the plot.
            y += size * 0.5;
            height -= size * 0.5;
        }
        if width < 8.0 || height < 8.0 {
            return;
        }

        let frame = Frame {
            place: [x, y, width, height],
            across,
            backwards: [self.names.backwards, self.values[0].backwards],
        };
        let hair = scale.clamp(0.5, 2.0);
        for (at, _) in &up {
            if let Some(color) = self.values[0].lines {
                canvas.line(frame.at(0.0, *at), frame.at(1.0, *at), hair, color);
            }
        }
        if let (Some(range), Some(color)) = (&spread, self.names.lines) {
            for at in range.marks().map(|at| range.share(at)) {
                canvas.line(frame.at(at, 0.0), frame.at(at, 1.0), hair, color);
            }
        }
        // Areas lie behind bars, and lines in front of both.
        let layer = |plot: &Plot| match plot.kind {
            Kind::Area => 0,
            Kind::Bar { .. } => 1,
            _ => 2,
        };
        let mut plots: Vec<&Plot> = self.plots.iter().collect();
        plots.sort_by_key(|plot| layer(plot));
        for plot in plots {
            let range = ranges[usize::from(plot.second)];
            match plot.kind {
                Kind::Bar { .. } => bars(canvas, plot, frame, range, count),
                Kind::Line | Kind::Area => lines(canvas, plot, frame, range, (count, edges), scale),
                _ => {
                    if let Some(across) = spread {
                        dots(canvas, plot, frame, [across, range], scale);
                    }
                }
            }
        }
        let zero = first.share(0.0);
        let rule = t3_ui::rgb(0xbfbfbf);
        canvas.line(frame.at(0.0, zero), frame.at(1.0, zero), hair, rule);

        if !side_axis.hidden {
            let left = if is_right { x + width + size * 0.4 } else { x - side_width };
            let align = if is_right { Align::Start } else { Align::End };
            let every = every(side.len(), height, size * 1.3);
            for (at, words) in side.iter().step_by(every) {
                let [_, middle] = if across { frame.at(*at, 0.0) } else { frame.at(0.0, *at) };
                let place = [left, middle - line / 2.0, side_width - size * 0.4, line];
                canvas.label(words, place, align);
            }
        }
        for (at, words) in &second {
            let [_, middle] = frame.at(0.0, *at);
            let place = [x + width + size * 0.4, middle - line / 2.0, second_width, line];
            canvas.label(words, place, Align::Start);
        }
        if !foot_axis.hidden {
            let share = width / foot.len().max(1) as f32;
            // Names too long for their place are cut, down to a few letters, then skipped.
            let wanted = widest(foot, canvas).min(size * 5.0);
            let every = every(foot.len(), width, wanted);
            let room = share * every as f32;
            for (at, words) in foot.iter().step_by(every) {
                let [middle, _] = if across { frame.at(0.0, *at) } else { frame.at(*at, 0.0) };
                let place = [middle - room / 2.0, y + height + size * 0.2, room, line];
                canvas.label(words, place, Align::Center);
            }
        }
    }

    fn range<'a>(&self, plots: impl Iterator<Item = &'a Plot>, scale: usize) -> Range {
        let mut values = Vec::new();
        for plot in plots {
            match plot.stack {
                Stack::Share => values.extend([0.0, 1.0]),
                Stack::Sum => values.extend(stacked(plot).into_iter().flatten().flatten()),
                Stack::None => values.extend(plot.values()),
            }
            if matches!(plot.kind, Kind::Bar { .. } | Kind::Area) {
                values.push(0.0);
            }
        }
        let (low, high) = bounds(values.into_iter());
        Range::around(low, high, &self.values[scale])
    }

    fn pies(&self, canvas: &mut Canvas, [x, y, width, height]: [f32; 4], scale: f32) {
        let Some(plot) = self.plots.first() else { return };
        let Kind::Pie { hole } = plot.kind else { return };
        let radius = width.min(height) / 2.0;
        let center = [x + width / 2.0, y + height / 2.0];
        let ring = radius * (1.0 - hole) / plot.series.len().max(1) as f32;
        for (level, series) in plot.series.iter().enumerate() {
            let inner = radius * hole + ring * level as f32;
            let outer = inner + ring;
            let size = |at: usize| series.points[at].value.unwrap_or(0.0).abs();
            let total: f64 = (0..series.points.len()).map(size).sum();
            if total <= 0.0 {
                continue;
            }
            let mut from = -FRAC_PI_2;
            let mut notes = Vec::new();
            for (at, point) in series.points.iter().enumerate() {
                let share = (size(at) / total) as f32;
                if share <= 0.0 {
                    continue;
                }
                let to = from + share * TAU;
                let slice = slice(center, [inner, outer], [from, to]);
                let color = point.color.unwrap_or(series.color);
                canvas.fill(&slice, color);
                if share < 1.0 {
                    canvas.stroke(&slice, 1.5 * scale, self.ground.alpha(1.0));
                }
                let words = label(series, at, plot, share);
                if !words.is_empty() {
                    let middle = (from + to) / 2.0;
                    let far = if inner > 0.0 { (inner + outer) / 2.0 } else { outer * 0.68 };
                    let reach = canvas.wide(&words) / 2.0 + 4.0;
                    let at = center[0] + middle.cos() * far;
                    let at = at.min(x + width - reach).max(x + reach);
                    notes.push((words, [at, center[1] + middle.sin() * far], color));
                }
                from = to;
            }
            // Words wider than their slice stay readable on a plate of its colour.
            for (words, [x, y], color) in notes {
                let (width, height) = (canvas.wide(&words) + 6.0, canvas.size * 1.3);
                let (left, top) = (x - width / 2.0, y - height / 2.0);
                let corners = [
                    [left, top],
                    [left + width, top],
                    [left + width, top + height],
                    [left, top + height],
                ];
                canvas.fill(&through(corners.into_iter()).close(), color);
                canvas.note(&words, [x, y], over(color));
            }
        }
    }

    fn webs(&self, canvas: &mut Canvas, [x, y, width, height]: [f32; 4], scale: f32) {
        let Some(plot) = self.plots.first() else { return };
        let count = plot.series.iter().map(|it| it.points.len()).max().unwrap_or(0);
        if count < 3 {
            return;
        }
        let range = self.range(self.plots.iter(), 0);
        let line = canvas.size * 1.5;
        let radius = (width / 2.0 - canvas.size * 3.0).min(height / 2.0 - line * 1.4).max(4.0);
        let center = [x + width / 2.0, y + height / 2.0];
        let point = |at: usize, share: f32| {
            let turn = at as f32 / count as f32 * TAU - FRAC_PI_2;
            [center[0] + turn.cos() * radius * share, center[1] + turn.sin() * radius * share]
        };
        let faint = self.values[0].lines.unwrap_or_else(|| t3_ui::rgb(0xd9d9d9));
        for mark in range.marks() {
            let ring = through((0..count).map(|at| point(at, range.share(mark)))).close();
            canvas.stroke(&ring, scale.clamp(0.5, 2.0), faint);
            let [x, y] = point(0, range.share(mark));
            let words = written(self.values[0].format.as_ref(), mark);
            let wide = canvas.size * 6.0;
            let place = [x - wide - canvas.size * 0.3, y - line / 2.0, wide, line];
            canvas.label(&words, place, Align::End);
        }
        for series in &plot.series {
            let points = series.points.iter().enumerate();
            let points = points.map(|(at, it)| point(at, range.share(it.value.unwrap_or(0.0))));
            let width = series.stroke * scale;
            canvas.stroke(&through(points).close(), width, series.color);
        }
        for (at, name) in plot.names.iter().enumerate().take(count) {
            let [x, y] = point(at, 1.0);
            let (dx, dy) = ((x - center[0]) / radius, (y - center[1]) / radius);
            let wide = canvas.wide(name) + 8.0;
            let place = [x + dx * wide * 0.55, y + dy * line * 0.8];
            canvas.note(name, place, self.text);
        }
    }
}

impl Plot {
    fn values(&self) -> impl Iterator<Item = f64> {
        self.series.iter().flat_map(|it| it.points.iter().filter_map(|point| point.value))
    }
}

/// The plot's rectangle, and which way its axes run.
#[derive(Clone, Copy)]
struct Frame {
    place: [f32; 4],
    /// Values run across and names down.
    across: bool,
    backwards: [bool; 2],
}

impl Frame {
    /// A point by its share along the names and along the values.
    fn at(&self, name: f32, value: f32) -> [f32; 2] {
        let [x, y, width, height] = self.place;
        let name = if self.backwards[0] { 1.0 - name } else { name };
        let value = if self.backwards[1] { 1.0 - value } else { value };
        let [right, up] = if self.across { [value, name] } else { [name, value] };
        [x + right * width, y + (1.0 - up) * height]
    }

    fn rect(&self, names: [f32; 2], values: [f32; 2]) -> [f32; 4] {
        let ([ax, ay], [bx, by]) = (self.at(names[0], values[0]), self.at(names[1], values[1]));
        [ax.min(bx), ay.min(by), (ax - bx).abs(), (ay - by).abs()]
    }
}

fn bounds(values: impl Iterator<Item = f64>) -> (f64, f64) {
    let (low, high) =
        values.fold((f64::MAX, f64::MIN), |(low, high), it| (low.min(it), high.max(it)));
    if low > high { (0.0, 0.0) } else { (low, high) }
}

/// Where a name stands: in the middle of its share, or from one edge to the other.
fn along(at: usize, count: usize, edges: bool) -> f32 {
    if edges && count > 1 {
        at as f32 / (count - 1) as f32
    } else {
        (at as f32 + 0.5) / count as f32
    }
}

/// How many labels to step over so that each has the room it needs.
fn every(count: usize, room: f32, wanted: f32) -> usize {
    ((count as f32 * wanted / room.max(1.0)).ceil() as usize).max(1)
}

/// Where each point of each series begins and ends. Losses pile up below zero.
fn stacked(plot: &Plot) -> Vec<Vec<[f64; 2]>> {
    let count = plot.series.iter().map(|it| it.points.len()).max().unwrap_or(0);
    let value = |series: &Series, at: usize| series.points.get(at).and_then(|it| it.value);
    let mut ends = vec![[0.0; 2]; count];
    let totals: Vec<f64> = (0..count)
        .map(|at| plot.series.iter().filter_map(|it| value(it, at)).map(f64::abs).sum())
        .collect();
    let mut piled = Vec::new();
    for series in &plot.series {
        let spans = (0..count).map(|at| {
            let mut own = value(series, at).unwrap_or(0.0);
            match plot.stack {
                Stack::None => return [0.0, own],
                Stack::Share if totals[at] > 0.0 => own /= totals[at],
                _ => {}
            }
            let end = &mut ends[at][usize::from(own < 0.0)];
            let from = *end;
            *end += own;
            [from, *end]
        });
        piled.push(spans.collect());
    }
    piled
}

fn label(series: &Series, at: usize, plot: &Plot, share: f32) -> String {
    let [value, percent, name] = series.labels;
    let mut parts = Vec::new();
    if name {
        parts.extend(plot.names.get(at).cloned());
    }
    if let Some(own) = series.points.get(at).and_then(|it| it.value).filter(|_| value) {
        parts.push(written(series.format.as_ref(), own));
    }
    if percent && matches!(plot.kind, Kind::Pie { .. }) {
        parts.push(format!("{:.0}%", share * 100.0));
    }
    parts.join("; ")
}

/// Black or white, whichever reads better on `ground`.
fn over(ground: Color) -> Color {
    if ground.luminance() > 0.3 || ground.a < 0.5 { t3_ui::rgb(0x262626) } else { Color::WHITE }
}

fn bars(canvas: &mut Canvas, plot: &Plot, frame: Frame, range: Range, count: usize) {
    let spans = stacked(plot);
    let beside = if plot.stack == Stack::None { plot.series.len().max(1) } else { 1 };
    // Bars side by side share the step less the gap, each covering part of the last.
    let step = 1.0 - plot.overlap;
    let bar = 1.0 / (1.0 + step * (beside - 1) as f32 + plot.gap) / count as f32;
    for (order, (series, spans)) in plot.series.iter().zip(&spans).enumerate() {
        let order = if beside == 1 { 0 } else { order };
        for (at, point) in series.points.iter().enumerate() {
            let Some(value) = point.value else { continue };
            let [from, to] = spans[at];
            let start = at as f32 / count as f32 + bar * (plot.gap / 2.0 + step * order as f32);
            let ends = [range.share(from), range.share(to)];
            let rect = frame.rect([start, start + bar], ends);
            canvas.rect(rect, point.color.unwrap_or(series.color));
            let words = label(series, at, plot, 0.0);
            if words.is_empty() {
                continue;
            }
            let [x, y, width, height] = rect;
            if plot.stack != Stack::None {
                let ink = over(point.color.unwrap_or(series.color));
                canvas.note(&words, [x + width / 2.0, y + height / 2.0], ink);
                continue;
            }
            let (away, ink) = (canvas.size * 0.8, canvas.color);
            let place = match (frame.across, value < 0.0) {
                (true, false) => [x + width + canvas.wide(&words) / 2.0 + 4.0, y + height / 2.0],
                (true, true) => [x - canvas.wide(&words) / 2.0 - 4.0, y + height / 2.0],
                (false, false) => [x + width / 2.0, y - away],
                (false, true) => [x + width / 2.0, y + height + away],
            };
            canvas.note(&words, place, ink);
        }
    }
}

fn lines(
    canvas: &mut Canvas,
    plot: &Plot,
    frame: Frame,
    range: Range,
    (count, edges): (usize, bool),
    scale: f32,
) {
    let spans = stacked(plot);
    let is_area = plot.kind == Kind::Area;
    for (spans, series) in spans.iter().zip(&plot.series) {
        let place =
            |at: usize, end: usize| frame.at(along(at, count, edges), range.share(spans[at][end]));
        if is_area {
            let top = (0..spans.len()).map(|at| place(at, 1));
            let back = (0..spans.len()).rev().map(|at| place(at, 0));
            canvas.fill(&through(top.chain(back)).close(), series.color);
            continue;
        }
        // Gaps in the values break the line.
        let mut run: Vec<[f32; 2]> = Vec::new();
        let width = series.stroke * scale;
        for at in 0..=series.points.len() {
            if series.points.get(at).is_some_and(|point| point.value.is_some()) {
                run.push(place(at, 1));
                continue;
            }
            if run.len() > 1 && width > 0.0 {
                canvas.stroke(&joined(&run, series.smooth), width, series.color);
            }
            run.clear();
        }
        for (at, point) in series.points.iter().enumerate() {
            if point.value.is_none() {
                continue;
            }
            let spot = place(at, 1);
            if series.marked || series.points.len() == 1 {
                canvas.dot(spot, 3.5 * scale, point.color.unwrap_or(series.color));
            }
            let words = label(series, at, plot, 0.0);
            canvas.note(&words, [spot[0], spot[1] - canvas.size * 0.9], canvas.color);
        }
    }
}

fn dots(canvas: &mut Canvas, plot: &Plot, frame: Frame, [across, up]: [Range; 2], scale: f32) {
    let sizes = plot.series.iter().flat_map(|it| &it.points).map(|point| point.size.abs());
    let largest = sizes.fold(f64::MIN_POSITIVE, f64::max);
    let [_, _, width, height] = frame.place;
    for series in &plot.series {
        let spots: Vec<_> = series
            .points
            .iter()
            .filter_map(|point| {
                Some((frame.at(across.share(point.across), up.share(point.value?)), point))
            })
            .collect();
        if plot.kind == Kind::Scatter && series.stroke > 0.0 && spots.len() > 1 {
            let line: Vec<_> = spots.iter().map(|(spot, _)| *spot).collect();
            canvas.stroke(&joined(&line, series.smooth), series.stroke * scale, series.color);
        }
        for (spot, point) in spots {
            let color = point.color.unwrap_or(series.color);
            if plot.kind == Kind::Bubble {
                let share = (point.size.abs() / largest).sqrt() as f32;
                canvas.dot(spot, width.min(height) * 0.12 * share, color.alpha(0.75));
            } else if series.marked {
                canvas.dot(spot, 3.5 * scale, color);
            }
        }
    }
}

fn through(points: impl Iterator<Item = [f32; 2]>) -> Path {
    points.enumerate().fold(Path::new(), |path, (at, point)| {
        if at == 0 { path.move_to(point) } else { path.line_to(point) }
    })
}

fn joined(points: &[[f32; 2]], smooth: bool) -> Path {
    if !smooth {
        return through(points.iter().copied());
    }
    let at = |index: isize| points[index.clamp(0, points.len() as isize - 1) as usize];
    let mut path = Path::new().move_to(points[0]);
    for index in 0..points.len() as isize - 1 {
        let [before, from, to, after] = [index - 1, index, index + 1, index + 2].map(at);
        let near = [from[0] + (to[0] - before[0]) / 6.0, from[1] + (to[1] - before[1]) / 6.0];
        let far = [to[0] - (after[0] - from[0]) / 6.0, to[1] - (after[1] - from[1]) / 6.0];
        path = path.cubic_to(near, far, to);
    }
    path
}

/// A slice of a pie, or of a ring when it has an inner radius.
fn slice(center: [f32; 2], [inner, outer]: [f32; 2], [from, to]: [f32; 2]) -> Path {
    let steps = (((to - from) / TAU * 96.0).ceil() as usize).max(2);
    let point = |step: usize, radius: f32| {
        let turn = from + (to - from) * step as f32 / steps as f32;
        [center[0] + turn.cos() * radius, center[1] + turn.sin() * radius]
    };
    let rim = (0..=steps).map(|step| point(step, outer));
    let back = (0..=steps).rev().map(|step| point(step, inner));
    let back = back.take(if inner > 0.0 { steps + 1 } else { 1 });
    through(rim.chain(back)).close()
}

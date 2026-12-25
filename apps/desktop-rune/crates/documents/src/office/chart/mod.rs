//! The charts Word, PowerPoint and Excel files hold, drawn from the values kept in the file.

use rune::{Align, Color, El, LineCap, Path, Shape as Ink, TextStyle, el, text};

use super::number;
use super::package::Package;
use super::slides::theme::Theme;
use super::xml;

mod plots;
mod read;

pub struct Chart {
    title: Option<(String, f32)>,
    plots: Vec<Plot>,
    names: Axis,
    /// The scale on the left, and a second one.
    values: [Axis; 2],
    legend: Option<Side>,
    size: f32,
    text: Color,
    ground: Color,
    edge: Option<Color>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Top,
    Right,
    Bottom,
    Left,
}

#[derive(Default)]
struct Axis {
    hidden: bool,
    title: Option<(String, f32)>,
    least: Option<f64>,
    most: Option<f64>,
    step: Option<f64>,
    backwards: bool,
    lines: Option<Color>,
    format: Option<number::Format>,
    /// On the right, or on top.
    far: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Bar { across: bool },
    Line,
    Area,
    Pie { hole: f32 },
    Scatter,
    Bubble,
    Radar,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stack {
    None,
    Sum,
    Share,
}

struct Plot {
    kind: Kind,
    stack: Stack,
    series: Vec<Series>,
    names: Vec<String>,
    /// Measured on the second scale.
    second: bool,
    /// Of a bar's width.
    gap: f32,
    overlap: f32,
}

struct Series {
    name: Option<String>,
    color: Color,
    points: Vec<Point>,
    /// Zero for dots without a line.
    stroke: f32,
    marked: bool,
    smooth: bool,
    /// Value, share and category.
    labels: [bool; 3],
    format: Option<number::Format>,
}

struct Point {
    value: Option<f64>,
    across: f64,
    size: f64,
    color: Option<Color>,
}

/// Reads the chart in one part of the package, with the colours of `theme`.
pub fn open(package: &mut Package, path: &str, theme: &Theme) -> Option<Chart> {
    let source = package.text(path)?;
    read::read(&xml::parse(&source)?, theme)
}

/// What is drawn so far: the shapes, and the words over them.
struct Canvas {
    ink: Ink,
    words: Vec<El>,
    size: f32,
    color: Color,
}

impl Canvas {
    /// Words in a box: left, top, width, height.
    fn write(&mut self, words: &str, place: [f32; 4], size: f32, align: Align, color: Color) {
        let [x, y, width, height] = place;
        if words.is_empty() || width < 4.0 {
            return;
        }
        let line = text(words.to_owned())
            .font(TextStyle::new(size, 400.0).lh((size * 1.25).round()).features("'tnum' 1"))
            .color(color)
            .align(align)
            .truncate()
            .w_full()
            .shrink();
        self.words.push(rune::row().absolute(x, y).size(width, height).items_center().child(line));
    }

    fn label(&mut self, words: &str, place: [f32; 4], align: Align) {
        self.write(words, place, self.size, align, self.color);
    }

    /// Words around a point.
    fn note(&mut self, words: &str, [x, y]: [f32; 2], color: Color) {
        let (width, height) = (self.wide(words) + 8.0, self.size * 1.4);
        let place = [x - width / 2.0, y - height / 2.0, width, height];
        self.write(words, place, self.size, Align::Center, color);
    }

    fn wide(&self, words: &str) -> f32 {
        crate::grid::text_width(words) * self.size / 12.0
    }

    fn line(&mut self, from: [f32; 2], to: [f32; 2], width: f32, color: Color) {
        self.ink = std::mem::take(&mut self.ink).line(from, to, width, LineCap::Butt, color);
    }

    fn rect(&mut self, rect: [f32; 4], color: Color) {
        self.ink = std::mem::take(&mut self.ink).rect(rect, color);
    }

    fn fill(&mut self, path: &Path, color: Color) {
        self.ink = std::mem::take(&mut self.ink).fill_path(path, color);
    }

    fn stroke(&mut self, path: &Path, width: f32, color: Color) {
        self.ink = std::mem::take(&mut self.ink).stroke_path(path, width, LineCap::Round, color);
    }

    fn dot(&mut self, [x, y]: [f32; 2], radius: f32, color: Color) {
        let place = [x - radius, y - radius, radius * 2.0, radius * 2.0];
        self.ink = std::mem::take(&mut self.ink).rounded_rect(place, radius, color);
    }
}

/// The values an axis runs between, and how far apart its lines are.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Range {
    least: f64,
    most: f64,
    step: f64,
}

impl Range {
    /// Round numbers around the values, starting at zero unless they are all far from it.
    fn around(low: f64, high: f64, axis: &Axis) -> Self {
        let (mut low, mut high) = (low.min(high), high.max(low));
        if low > 0.0 && (high - low) > high / 6.0 {
            low = 0.0;
        } else if high < 0.0 && (high - low) > -low / 6.0 {
            high = 0.0;
        }
        if high - low < f64::EPSILON * high.abs().max(1.0) {
            (low, high) = if high == 0.0 { (0.0, 1.0) } else { (low.min(0.0), high.max(0.0)) };
        }
        let (low, high) = (axis.least.unwrap_or(low), axis.most.unwrap_or(high));
        let high = if high > low { high } else { low + 1.0 };
        let rough = (high - low) / 5.0;
        let ten = 10_f64.powf(rough.log10().floor());
        let nice = [1.0, 2.0, 5.0, 10.0].into_iter().find(|by| by * ten >= rough * 0.999);
        let step = axis.step.unwrap_or(nice.unwrap_or(10.0) * ten);
        // A step written for other values must not fill the chart with lines.
        let step = if (high - low) / step > 50.0 { rough } else { step };
        Self {
            least: axis.least.unwrap_or((low / step + 1e-9).floor() * step),
            most: axis.most.unwrap_or((high / step - 1e-9).ceil() * step),
            step,
        }
    }

    fn share(&self, value: f64) -> f32 {
        ((value - self.least) / (self.most - self.least)).clamp(0.0, 1.0) as f32
    }

    fn marks(&self) -> impl Iterator<Item = f64> + use<> {
        let Self { least, most, step } = *self;
        let first = (least / step - 1e-9).ceil();
        let count = ((most / step + 1e-9).floor() - first).clamp(0.0, 60.0) as usize;
        (0..=count).map(move |at| (first + at as f64) * step)
    }
}

impl Chart {
    /// Draws the chart over `width` by `height`, with its text and lines `scale` times as large.
    pub fn draw(&self, [width, height]: [f32; 2], scale: f32) -> El {
        let size = self.size * scale;
        let mut canvas = Canvas { ink: Ink::new(), words: Vec::new(), size, color: self.text };
        let pad = size * 0.7;
        let mut room = [pad, pad, width - pad * 2.0, height - pad * 2.0];
        if let Some((title, size)) = &self.title {
            let tall = size * scale * 1.5;
            let place = [room[0], room[1], room[2], tall];
            canvas.write(title, place, size * scale, Align::Center, self.text);
            room[1] += tall + pad * 0.5;
            room[3] -= tall + pad * 0.5;
        }
        self.key(&mut canvas, &mut room, scale);
        if room[2] > 10.0 && room[3] > 10.0 {
            self.plot(&mut canvas, room, scale);
        }
        let ground = el().absolute(0.0, 0.0).size(width, height).fill(self.ground);
        let ground = match self.edge {
            Some(edge) => ground.border(scale.max(0.75), edge),
            None => ground,
        };
        let label = self.title.as_ref().map(|(title, _)| title.clone()).unwrap_or_default();
        el().size(width, height)
            .clip_rounded(0.0)
            .role("img")
            .label(label)
            .child(ground)
            .child(el().absolute(0.0, 0.0).size(width, height).shape(canvas.ink))
            .children(canvas.words)
    }

    /// The legend. Takes the space it needs from `room`.
    fn key(&self, canvas: &mut Canvas, room: &mut [f32; 4], scale: f32) {
        let Some(side) = self.legend else { return };
        let mut entries: Vec<(String, Color, bool)> = Vec::new();
        for plot in &self.plots {
            if let (Kind::Pie { .. }, Some(series)) = (plot.kind, plot.series.first()) {
                let points = series.points.iter().enumerate();
                entries.extend(points.map(|(at, point)| {
                    let name = plot.names.get(at).cloned();
                    let name = name.unwrap_or_else(|| (at + 1).to_string());
                    (name, point.color.unwrap_or(series.color), false)
                }));
                continue;
            }
            let is_line = matches!(plot.kind, Kind::Line | Kind::Radar);
            for (at, series) in plot.series.iter().enumerate() {
                let name = series.name.clone().unwrap_or_else(|| format!("Series {}", at + 1));
                entries.push((name, series.color, is_line));
            }
        }
        let size = canvas.size;
        let line = size * 1.5;
        let mark = size * 1.7;
        let gap = size;
        let wide: Vec<f32> =
            entries.iter().map(|it| mark + canvas.wide(&it.0) + size * 0.4).collect();
        let most = wide.iter().copied().fold(0.0, f32::max);
        let mut places = Vec::new();
        if matches!(side, Side::Left | Side::Right) {
            let width = most.min(room[2] * 0.4);
            let count = ((room[3] / line) as usize).min(entries.len());
            let x = if side == Side::Left { room[0] } else { room[0] + room[2] - width };
            let y = room[1] + (room[3] - count as f32 * line) / 2.0;
            places.extend((0..count).map(|at| [x, y + at as f32 * line, width]));
            room[2] -= width + gap;
            if side == Side::Left {
                room[0] += width + gap;
            }
        } else {
            let mut rows: Vec<(f32, Vec<f32>)> = Vec::new();
            for width in wide.iter().map(|width| width.min(room[2])) {
                match rows.last_mut() {
                    Some((used, row)) if *used + gap + width <= room[2] => {
                        *used += gap + width;
                        row.push(width);
                    }
                    _ => rows.push((width, vec![width])),
                }
            }
            rows.truncate((room[3] * 0.35 / line).max(1.0) as usize);
            let tall = rows.len() as f32 * line;
            let top = if side == Side::Top { room[1] } else { room[1] + room[3] - tall };
            for (at, (used, row)) in rows.into_iter().enumerate() {
                let mut x = room[0] + (room[2] - used) / 2.0;
                for width in row {
                    places.push([x, top + at as f32 * line, width]);
                    x += width + gap;
                }
            }
            room[3] -= tall + gap * 0.5;
            if side == Side::Top {
                room[1] += tall + gap * 0.5;
            }
        }
        for ((name, color, is_line), [x, y, width]) in entries.iter().zip(places) {
            let middle = y + line / 2.0;
            if *is_line {
                canvas.line([x, middle], [x + size * 1.3, middle], 2.25 * scale, *color);
            } else {
                let side = size * 0.6;
                canvas.rect([x + size * 0.6, middle - side / 2.0, side, side], *color);
            }
            canvas.label(name, [x + mark, y, width - mark, line], Align::Start);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_run_between_round_numbers() {
        let auto = Axis::default();
        let range = |low, high| Range::around(low, high, &auto);
        assert_eq!(range(3.0, 47.0), Range { least: 0.0, most: 50.0, step: 10.0 });
        assert_eq!(range(-12.0, 30.0), Range { least: -20.0, most: 30.0, step: 10.0 });
        // Values close together keep their own part of the scale.
        assert_eq!(range(100.0, 104.0), Range { least: 100.0, most: 104.0, step: 1.0 });
        assert_eq!(range(0.0, 0.0), Range { least: 0.0, most: 1.0, step: 0.2 });
        let set = Axis { least: Some(0.0), most: Some(1.0), step: Some(0.001), ..auto };
        assert!(Range::around(0.0, 1.0, &set).marks().count() <= 51);
    }

    #[test]
    fn reads_series_names_and_colours() {
        let source = r#"<c:chartSpace><c:chart><c:autoTitleDeleted val="1"/><c:plotArea>
            <c:barChart><c:barDir val="col"/><c:grouping val="stacked"/><c:ser><c:idx val="0"/>
            <c:tx><c:strRef><c:f>A!B1</c:f><c:strCache><c:pt idx="0"><c:v>North</c:v></c:pt>
            </c:strCache></c:strRef></c:tx><c:spPr><a:solidFill><a:srgbClr val="FF0000"/>
            </a:solidFill></c:spPr><c:cat><c:strLit><c:pt idx="0"><c:v>Q1</c:v></c:pt>
            <c:pt idx="2"><c:v>Q3</c:v></c:pt></c:strLit></c:cat><c:val><c:numRef><c:numCache>
            <c:formatCode>0%</c:formatCode><c:pt idx="0"><c:v>0.5</c:v></c:pt>
            <c:pt idx="2"><c:v>0.25</c:v></c:pt></c:numCache></c:numRef></c:val></c:ser>
            <c:axId val="1"/><c:axId val="2"/></c:barChart><c:catAx><c:axId val="1"/></c:catAx>
            <c:valAx><c:axId val="2"/></c:valAx></c:plotArea></c:chart></c:chartSpace>"#;
        let chart = read::read(&xml::parse(source).unwrap(), &Theme::default()).unwrap();
        let plot = &chart.plots[0];
        assert!(chart.title.is_none() && plot.kind == Kind::Bar { across: false });
        assert_eq!(plot.names, ["Q1", "", "Q3"]);
        let series = &plot.series[0];
        assert_eq!(series.name.as_deref(), Some("North"));
        assert_eq!(series.color, Color::srgb_u8(255, 0, 0));
        let values: Vec<_> = series.points.iter().map(|point| point.value).collect();
        assert_eq!(values, [Some(0.5), None, Some(0.25)]);
        assert_eq!(read::written(series.format.as_ref(), 0.5), "50%");
    }
}

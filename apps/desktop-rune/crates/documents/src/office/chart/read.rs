//! Reads a chart's part of an Office package. The values are the ones the file kept from when it
//! was last calculated.

use rune::Color;

use super::{Axis, Chart, Kind, Plot, Point, Series, Side, Stack};
use crate::office::number;
use crate::office::slides::theme::Theme;
use crate::office::xml::Element;

const SERIES: usize = 256;
const POINTS: usize = 4_000;
/// What Office paints with when a file has no theme.
const OFFICE: [u32; 6] = [0x4472c4, 0xed7d31, 0xa5a5a5, 0xffc000, 0x5b9bd5, 0x70ad47];

/// Sizes are written in hundredths of a point.
fn size(text: &Element<'_>) -> Option<f32> {
    let size = text.find("defRPr").and_then(|it| it.number("sz"));
    let size = size.or_else(|| text.find("rPr")?.number("sz"))?;
    Some((size / 75.0).clamp(4.0, 200.0))
}

fn value<'a>(it: &'a Element<'_>, name: &str) -> Option<&'a str> {
    it.child(name)?.get("val")
}

fn is_on(it: &Element<'_>, name: &str) -> bool {
    it.child(name).is_some_and(|it| !matches!(it.get("val"), Some("0" | "false")))
}

/// A colour of the theme's by turns, darker each time around.
fn accent(theme: &Theme, index: usize) -> Color {
    let name = ["accent1", "accent2", "accent3", "accent4", "accent5", "accent6"][index % 6];
    let [r, g, b] = theme.scheme(name).unwrap_or_else(|| {
        let [_, r, g, b] = OFFICE[index % 6].to_be_bytes();
        [r, g, b]
    });
    let share = [1.0, 0.6, 0.8, 0.45][index / 6 % 4];
    let [r, g, b] = [r, g, b].map(|part| (f32::from(part) * share) as u8);
    Color::srgb_u8(r, g, b)
}

/// The colour a series or point is given, and `None` when it is left to the chart. Fills that are
/// switched off come back as see-through.
fn ink(it: &Element<'_>, theme: &Theme, is_line: bool) -> Option<Color> {
    use crate::office::slides::Fill;
    let own = it.child("spPr")?;
    let own = if is_line { own.child("ln")? } else { own };
    match theme.fill(own, None)? {
        Fill::Solid(color) => Some(color),
        Fill::Gradient(_, stops) => stops.first().map(|(_, color)| *color),
        Fill::None => Some(Color::TRANSPARENT),
        Fill::Picture(..) => None,
    }
}

/// The kept values below a reference or list, by their place in it.
fn kept<T>(data: &Element<'_>, read: impl Fn(&str) -> Option<T>) -> Vec<(usize, T)> {
    // Categories in several levels name the innermost one first.
    let data = data.find("lvl").unwrap_or(data);
    let mut points = Vec::new();
    data.every("pt", &mut points);
    let point = |it: &&Element<'_>| {
        let at = it.get("idx")?.parse().ok().filter(|at| *at < POINTS)?;
        Some((at, read(it.child("v")?.text().trim())?))
    };
    points.iter().filter_map(point).collect()
}

fn numbers(data: Option<&Element<'_>>) -> Vec<Option<f64>> {
    let mut list = Vec::new();
    for (at, value) in data.map(|data| kept(data, |it| it.parse::<f64>().ok())).unwrap_or_default()
    {
        list.resize(list.len().max(at + 1), None);
        list[at] = Some(value).filter(|value: &f64| value.is_finite());
    }
    list
}

fn format(it: Option<&Element<'_>>, attribute: &str) -> Option<number::Format> {
    let it = it?;
    let code = it.get(attribute).map(str::to_owned).unwrap_or_else(|| it.text());
    (!code.is_empty() && code != "General").then(|| number::Format::new(&code, false))
}

fn categories(data: &Element<'_>) -> Vec<String> {
    let format = format(data.find("formatCode"), "");
    let is_number = data.find("numCache").is_some() || data.find("numLit").is_some();
    let mut list = Vec::new();
    for (at, words) in kept(data, |it| Some(it.to_owned())) {
        list.resize(list.len().max(at + 1), String::new());
        list[at] = match words.parse::<f64>() {
            Ok(number) if is_number => written(format.as_ref(), number),
            _ => words,
        };
    }
    list
}

pub fn written(format: Option<&number::Format>, value: f64) -> String {
    format.map_or_else(|| number::general(value), |format| format.number(value).text)
}

fn title(it: &Element<'_>) -> Option<(String, f32)> {
    let title = it.child("title")?;
    let mut words = Vec::new();
    match title.at(&["tx", "rich"]) {
        Some(rich) => {
            for paragraph in rich.all("p") {
                let mut runs = Vec::new();
                paragraph.every("t", &mut runs);
                words.push(runs.iter().map(|run| run.text()).collect::<String>());
            }
        }
        None => words.extend(kept(title, |it| Some(it.to_owned())).into_iter().map(|it| it.1)),
    }
    let words = words.join(" ").trim().to_owned();
    (!words.is_empty()).then(|| (words, size(title).unwrap_or(18.0)))
}

fn axis(it: &Element<'_>, theme: &Theme) -> Axis {
    let limit = |name: &str| it.at(&["scaling", name])?.get("val")?.parse::<f64>().ok();
    Axis {
        hidden: is_on(it, "delete") || value(it, "tickLblPos") == Some("none"),
        title: title(it),
        least: limit("min"),
        most: limit("max"),
        backwards: it.at(&["scaling", "orientation"]).and_then(|it| it.get("val"))
            == Some("maxMin"),
        lines: it
            .child("majorGridlines")
            .map(|lines| ink(lines, theme, true).unwrap_or_else(|| t3_ui::rgb(0xd9d9d9))),
        format: format(it.child("numFmt"), "formatCode"),
        far: value(it, "crosses") == Some("max") || matches!(value(it, "axPos"), Some("r" | "t")),
        step: value(it, "majorUnit").and_then(|step| step.parse().ok()).filter(|it| *it > 0.0),
    }
}

fn series(it: &Element<'_>, kind: Kind, varied: bool, theme: &Theme) -> Series {
    let index = |it: &Element<'_>| value(it, "idx").and_then(|at| at.parse::<usize>().ok());
    let order = index(it).unwrap_or(0);
    let is_line = matches!(kind, Kind::Line | Kind::Scatter | Kind::Radar);
    let marker = it.child("marker");
    let dot = marker.and_then(|marker| ink(marker, theme, false));
    let own = ink(it, theme, is_line);
    // A line that is switched off leaves only its dots.
    let bare = is_line && own.is_some_and(|color| color.a == 0.0);
    let color = own.filter(|_| !bare).or(dot).unwrap_or_else(|| accent(theme, order));
    let across = numbers(it.child("xVal"));
    let sizes = numbers(it.child("bubbleSize"));
    let heights = numbers(it.child("yVal").or_else(|| it.child("val")));
    let mut points: Vec<Point> = heights
        .into_iter()
        .enumerate()
        .map(|(at, value)| Point {
            value,
            across: across.get(at).copied().flatten().unwrap_or(at as f64 + 1.0),
            size: sizes.get(at).copied().flatten().unwrap_or(1.0),
            color: varied.then(|| accent(theme, at)),
        })
        .collect();
    for own in it.all("dPt") {
        if let (Some(at), Some(color)) = (index(own), ink(own, theme, is_line))
            && let Some(point) = points.get_mut(at)
        {
            point.color = Some(color);
        }
    }
    let labels = it.child("dLbls").filter(|labels| !is_on(labels, "delete"));
    Series {
        name: it.child("tx").map(|name| name.find("v").map(Element::text).unwrap_or_default()),
        color,
        points,
        stroke: match it.at(&["spPr", "ln"]).and_then(|line| line.number("w")) {
            _ if bare => 0.0,
            Some(width) => (width / 9525.0).clamp(0.5, 40.0),
            None => 3.0,
        },
        marked: marker
            .is_some_and(|marker| value(marker, "symbol").is_some_and(|symbol| symbol != "none")),
        smooth: is_on(it, "smooth"),
        labels: labels.map(shows).unwrap_or_default(),
        format: labels
            .and_then(|labels| format(labels.child("numFmt"), "formatCode"))
            .or_else(|| format(it.child("val")?.find("formatCode"), "")),
    }
}

/// Whether labels tell the value, the share of the whole, and the category.
fn shows(labels: &Element<'_>) -> [bool; 3] {
    ["showVal", "showPercent", "showCatName"].map(|name| is_on(labels, name))
}

fn plot(it: &Element<'_>, theme: &Theme, axes: &[(&str, bool)]) -> Option<Plot> {
    let kind = match &*it.name {
        "barChart" | "bar3DChart" => Kind::Bar { across: value(it, "barDir") == Some("bar") },
        "lineChart" | "line3DChart" => Kind::Line,
        "areaChart" | "area3DChart" => Kind::Area,
        "pieChart" | "pie3DChart" | "ofPieChart" => Kind::Pie { hole: 0.0 },
        "doughnutChart" => {
            let hole = it.child("holeSize").and_then(|hole| hole.number("val")).unwrap_or(50.0);
            Kind::Pie { hole: hole.clamp(1.0, 90.0) / 100.0 }
        }
        "scatterChart" => Kind::Scatter,
        "bubbleChart" => Kind::Bubble,
        "radarChart" => Kind::Radar,
        _ => return None,
    };
    let stack = match value(it, "grouping") {
        Some("stacked") => Stack::Sum,
        Some("percentStacked") => Stack::Share,
        _ => Stack::None,
    };
    let is_round = matches!(kind, Kind::Pie { .. });
    let mut found: Vec<_> = it.all("ser").take(SERIES).collect();
    let order = |it: &&Element<'_>| {
        value(it, "order").and_then(|order| order.parse::<usize>().ok()).unwrap_or(0)
    };
    found.sort_by_key(order);
    let varied = is_round || (is_on(it, "varyColors") && found.len() == 1);
    let varied = varied && matches!(kind, Kind::Pie { .. } | Kind::Bar { .. });
    let names = found.iter().find_map(|it| it.child("cat")).map(categories).unwrap_or_default();
    let mut list: Vec<_> = found.iter().map(|it| series(it, kind, varied, theme)).collect();
    // A pie has room for one series only.
    if matches!(kind, Kind::Pie { hole } if hole == 0.0) {
        list.truncate(1);
    }
    if let Some(labels) = it.child("dLbls").filter(|labels| !is_on(labels, "delete")) {
        let all = shows(labels);
        for series in list.iter_mut().filter(|series| series.labels == [false; 3]) {
            series.labels = all;
        }
    }
    if value(it, "scatterStyle").is_some() || kind == Kind::Line {
        // Dots are the default there, unless the file says none.
        for (series, it) in list.iter_mut().zip(&found) {
            let silent = it.child("marker").is_none();
            series.marked |= silent && (kind == Kind::Scatter || is_on(it, "marker"));
        }
    }
    let second = it
        .all("axId")
        .any(|id| axes.iter().any(|(axis, second)| *second && id.get("val") == Some(*axis)));
    let number = |name: &str| it.child(name).and_then(|it| it.number("val"));
    Some(Plot {
        kind,
        stack,
        series: list,
        names,
        second,
        gap: number("gapWidth").unwrap_or(150.0).clamp(0.0, 500.0) / 100.0,
        overlap: number("overlap").unwrap_or(0.0).clamp(-100.0, 100.0) / 100.0,
    })
}

/// The chart, or `None` when it is of a kind that is not drawn here.
pub fn read(root: &Element<'_>, theme: &Theme) -> Option<Chart> {
    let chart = root.child("chart")?;
    let area = chart.child("plotArea")?;
    let scales: Vec<_> = area.all("valAx").collect();
    let flat = area.elements().any(|it| matches!(&*it.name, "scatterChart" | "bubbleChart"));
    let (mut names, mut values) = (Axis::default(), [Axis::default(), Axis::default()]);
    // Which axes belong to the second scale: its own, and the one it crosses.
    let mut axes = Vec::new();
    if flat {
        let is_across = |it: &&&Element<'_>| matches!(value(it, "axPos"), Some("b" | "t"));
        if let Some(it) = scales.iter().find(is_across) {
            names = axis(it, theme);
        }
        if let Some(it) = scales.iter().find(|it| !is_across(it)) {
            values[0] = axis(it, theme);
        }
    } else {
        let mut own =
            area.elements().filter(|it| matches!(&*it.name, "catAx" | "dateAx" | "serAx"));
        if let Some(it) = own.next() {
            names = axis(it, theme);
        }
        for (at, it) in scales.iter().take(2).enumerate() {
            values[at] = axis(it, theme);
            axes.push((value(it, "axId")?, at == 1));
        }
    }
    let plots: Vec<_> = area.elements().filter_map(|it| plot(it, theme, &axes)).collect();
    if plots.iter().all(|plot| plot.series.is_empty()) {
        return None;
    }
    let only = match &*plots {
        [plot] if plot.series.len() == 1 => plot.series[0].name.clone(),
        _ => None,
    };
    let own = title(chart);
    let title = match own {
        Some(title) => Some(title),
        // Left out of the file, the title is the name of the only series.
        None if is_on(chart, "autoTitleDeleted") => None,
        None => {
            let size = chart.child("title").and_then(size).unwrap_or(18.0);
            only.filter(|name| !name.is_empty()).map(|name| (name, size))
        }
    };
    let legend = chart.child("legend").map(|legend| match value(legend, "legendPos") {
        Some("b") => Side::Bottom,
        Some("t") => Side::Top,
        Some("l") => Side::Left,
        _ => Side::Right,
    });
    let texts = area.elements().chain(chart.child("legend")).filter_map(|it| it.child("txPr"));
    let whole = root.child("txPr");
    let size = texts.chain(whole).find_map(size).unwrap_or(40.0 / 3.0);
    let text = whole
        .and_then(|text| theme.colour(text.find("defRPr")?.child("solidFill")?, None))
        .unwrap_or_else(|| t3_ui::rgb(0x595959));
    let ground = root.child("spPr");
    let ground = ground.map_or(Color::WHITE, |_| ink(root, theme, false).unwrap_or(Color::WHITE));
    let edge = root.at(&["spPr", "ln"]).and_then(|_| ink(root, theme, true));
    Some(Chart { title, plots, names, values, legend, size, text, ground, edge })
}

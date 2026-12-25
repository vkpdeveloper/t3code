//! The outlines shapes are drawn with. Those not known here are drawn as rectangles.

use rune::Path;

use crate::office::xml::Element;

#[derive(Clone, Default)]
pub enum Form {
    #[default]
    Rect,
    /// Corners, as a share of the shorter side.
    Round(f32),
    Ellipse,
    Path(Outline),
}

#[derive(Clone, Copy)]
enum Step {
    Move([f32; 2]),
    Line([f32; 2]),
    Quad([[f32; 2]; 2]),
    Cubic([[f32; 2]; 3]),
    Close,
}

/// An outline within a unit square.
#[derive(Clone)]
pub struct Outline(Vec<Step>);

impl Outline {
    fn polygon(points: &[[f32; 2]]) -> Self {
        let steps = points.iter().enumerate().map(|(index, point)| match index {
            0 => Step::Move(*point),
            _ => Step::Line(*point),
        });
        Self(steps.chain([Step::Close]).collect())
    }

    pub fn set(&self, place: impl Fn([f32; 2]) -> [f32; 2]) -> Path {
        self.0.iter().fold(Path::new(), |path, step| match *step {
            Step::Move(to) => path.move_to(place(to)),
            Step::Line(to) => path.line_to(place(to)),
            Step::Quad([by, to]) => path.quad_to(place(by), place(to)),
            Step::Cubic([a, b, to]) => path.cubic_to(place(a), place(b), place(to)),
            Step::Close => path.close(),
        })
    }
}

pub fn ellipse([width, height]: [f32; 2]) -> Path {
    // How far a curve's handles reach to round a quarter turn.
    const REACH: f32 = 0.276_142;
    let point = |x: f32, y: f32| [x * width, y * height];
    let (near, far) = (0.5 - REACH, 0.5 + REACH);
    Path::new()
        .move_to(point(1.0, 0.5))
        .cubic_to(point(1.0, far), point(far, 1.0), point(0.5, 1.0))
        .cubic_to(point(near, 1.0), point(0.0, far), point(0.0, 0.5))
        .cubic_to(point(0.0, near), point(near, 0.0), point(0.5, 0.0))
        .cubic_to(point(far, 0.0), point(1.0, near), point(1.0, 0.5))
        .close()
}

impl Form {
    pub fn line() -> Self {
        Self::Path(Outline(vec![Step::Move([0.0, 0.0]), Step::Line([1.0, 1.0])]))
    }

    /// A shape known by name, set as it is when it is square.
    pub fn named(name: &str) -> Self {
        preset(name, [1.0; 2], |_, or| or)
    }

    /// The outline of a shape, from its properties and its proportions.
    pub fn read(properties: &Element<'_>, size: [f32; 2]) -> Self {
        if let Some(own) = properties.child("custGeom") {
            return custom(own).map_or(Self::Rect, Self::Path);
        }
        let Some(own) = properties.child("prstGeom") else {
            return Self::Rect;
        };
        preset(own.get("prst").unwrap_or("rect"), size, |at, or| {
            let mut guides = own.child("avLst").into_iter().flat_map(|list| list.all("gd"));
            let guide = guides.nth(at).and_then(|guide| guide.get("fmla"));
            let guide = guide.and_then(|own| own.strip_prefix("val ")?.trim().parse::<f32>().ok());
            guide.map_or(or, |own| own / 100_000.0)
        })
    }
}

/// `guide` gives one of the shape's own measures, or else the usual one.
fn preset(name: &str, size: [f32; 2], guide: impl Fn(usize, f32) -> f32) -> Form {
    // How much of the width the shorter side is, for parts that keep their proportions.
    let narrow = (size[1] / size[0].max(0.01)).min(1.0);
    let flat = (size[0] / size[1].max(0.01)).min(1.0);
    let polygon = |points: &[[f32; 2]]| Form::Path(Outline::polygon(points));
    match name {
        "roundRect" | "round-rectangle" | "flowChartAlternateProcess" => {
            Form::Round(guide(0, 0.16667).clamp(0.0, 0.5))
        }
        "flowChartTerminator" => Form::Round(0.5),
        "round2SameRect" | "snipRoundRect" => Form::Round(0.1),
        "ellipse" | "flowChartConnector" => Form::Ellipse,
        "line" | "straightConnector1" => Form::line(),
        "bentConnector3" | "curvedConnector3" => {
            let at = guide(0, 0.5);
            let points = [[0.0, 0.0], [at, 0.0], [at, 1.0], [1.0, 1.0]];
            let mut outline = Outline::polygon(&points);
            outline.0.pop();
            Form::Path(outline)
        }
        "bentConnector2" | "curvedConnector2" => {
            let mut outline = Outline::polygon(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0]]);
            outline.0.pop();
            Form::Path(outline)
        }
        "triangle" | "flowChartExtract" => polygon(&[[guide(0, 0.5), 0.0], [1.0, 1.0], [0.0, 1.0]]),
        "flowChartMerge" => polygon(&[[0.0, 0.0], [1.0, 0.0], [0.5, 1.0]]),
        "rtTriangle" => polygon(&[[0.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
        "diamond" | "flowChartDecision" => {
            polygon(&[[0.5, 0.0], [1.0, 0.5], [0.5, 1.0], [0.0, 0.5]])
        }
        "parallelogram" | "flowChartInputOutput" => {
            let slant = guide(0, 0.25) * narrow;
            polygon(&[[slant, 0.0], [1.0, 0.0], [1.0 - slant, 1.0], [0.0, 1.0]])
        }
        "trapezoid" => {
            let slant = guide(0, 0.25) * narrow;
            polygon(&[[slant, 0.0], [1.0 - slant, 0.0], [1.0, 1.0], [0.0, 1.0]])
        }
        "pentagon" => {
            polygon(&[[0.5, 0.0], [1.0, 0.382], [0.809, 1.0], [0.191, 1.0], [0.0, 0.382]])
        }
        "hexagon" => {
            let slant = guide(0, 0.25) * narrow;
            let far = 1.0 - slant;
            polygon(&[[slant, 0.0], [far, 0.0], [1.0, 0.5], [far, 1.0], [slant, 1.0], [0.0, 0.5]])
        }
        "octagon" => {
            let cut = guide(0, 0.29289);
            let (x, y) = (cut * narrow, cut * flat);
            polygon(&[
                [x, 0.0],
                [1.0 - x, 0.0],
                [1.0, y],
                [1.0, 1.0 - y],
                [1.0 - x, 1.0],
                [x, 1.0],
                [0.0, 1.0 - y],
                [0.0, y],
            ])
        }
        "homePlate" => {
            let tip = 1.0 - guide(0, 0.5) * narrow;
            polygon(&[[0.0, 0.0], [tip, 0.0], [1.0, 0.5], [tip, 1.0], [0.0, 1.0]])
        }
        "chevron" => {
            let slant = guide(0, 0.5) * narrow;
            let tip = 1.0 - slant;
            polygon(&[[0.0, 0.0], [tip, 0.0], [1.0, 0.5], [tip, 1.0], [0.0, 1.0], [slant, 0.5]])
        }
        name @ ("rightArrow" | "leftArrow" | "upArrow" | "downArrow") => {
            let side = (1.0 - guide(0, 0.5)) / 2.0;
            let upright = matches!(name, "upArrow" | "downArrow");
            let head = 1.0 - guide(1, 0.5) * if upright { flat } else { narrow };
            let points = [
                [0.0, side],
                [head, side],
                [head, 0.0],
                [1.0, 0.5],
                [head, 1.0],
                [head, 1.0 - side],
                [0.0, 1.0 - side],
            ];
            polygon(&points.map(|[along, across]| match name {
                "leftArrow" => [1.0 - along, across],
                "downArrow" => [across, along],
                "upArrow" => [across, 1.0 - along],
                _ => [along, across],
            }))
        }
        "leftRightArrow" => {
            let side = (1.0 - guide(0, 0.5)) / 2.0;
            let head = guide(1, 0.5) * narrow;
            polygon(&[
                [0.0, 0.5],
                [head, 0.0],
                [head, side],
                [1.0 - head, side],
                [1.0 - head, 0.0],
                [1.0, 0.5],
                [1.0 - head, 1.0],
                [1.0 - head, 1.0 - side],
                [head, 1.0 - side],
                [head, 1.0],
            ])
        }
        "mathPlus" | "plus" => {
            let cut = guide(0, 0.25);
            let (x, y) = (cut * narrow, cut * flat);
            polygon(&[
                [x, 0.0],
                [1.0 - x, 0.0],
                [1.0 - x, y],
                [1.0, y],
                [1.0, 1.0 - y],
                [1.0 - x, 1.0 - y],
                [1.0 - x, 1.0],
                [x, 1.0],
                [x, 1.0 - y],
                [0.0, 1.0 - y],
                [0.0, y],
                [x, y],
            ])
        }
        "star5" => {
            let points = std::array::from_fn::<_, 10, _>(|index| {
                let reach = if index % 2 == 0 { 0.5 } else { 0.191 };
                let turn = std::f32::consts::PI * index as f32 / 5.0;
                [0.5 + reach * turn.sin(), 0.5 - reach * turn.cos()]
            });
            polygon(&points)
        }
        _ => Form::Rect,
    }
}

/// A freeform outline, when it only uses straight lines and curves.
fn custom(geometry: &Element<'_>) -> Option<Outline> {
    let mut steps = Vec::new();
    for path in geometry.child("pathLst")?.all("path") {
        let [width, height] = [path.number("w")?, path.number("h")?].map(|side| side.max(1.0));
        for step in path.elements() {
            let points = step
                .all("pt")
                .map(|point| Some([point.number("x")? / width, point.number("y")? / height]));
            let points = points.collect::<Option<Vec<_>>>()?;
            steps.push(match (&*step.name, points.as_slice()) {
                ("moveTo", [to]) => Step::Move(*to),
                ("lnTo", [to]) => Step::Line(*to),
                ("quadBezTo", [by, to]) => Step::Quad([*by, *to]),
                ("cubicBezTo", [a, b, to]) => Step::Cubic([*a, *b, *to]),
                ("close", _) => Step::Close,
                _ => return None,
            });
        }
    }
    (!steps.is_empty()).then_some(Outline(steps))
}

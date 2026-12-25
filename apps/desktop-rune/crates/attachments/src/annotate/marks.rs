//! The marks themselves, in the image's own pixels so they do not depend on how large it is shown.

use rune::{Color, Shape};

pub type Point = [f32; 2];

#[derive(Clone, Debug, PartialEq)]
pub enum Figure {
    Draw {
        points: Vec<Point>,
        width: f32,
    },
    Arrow {
        from: Point,
        to: Point,
        width: f32,
    },
    Frame {
        from: Point,
        to: Point,
        width: f32,
    },
    /// `at` is the top left corner.
    Text {
        at: Point,
        size: f32,
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// Index into the palette.
    pub color: usize,
    pub figure: Figure,
}

fn distance(a: Point, b: Point) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn midpoint(a: Point, b: Point) -> Point {
    [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
}

fn distance_to_segment(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length = dx * dx + dy * dy;
    if length == 0.0 {
        return distance(p, a);
    }
    let along = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / length).clamp(0.0, 1.0);
    distance(p, [a[0] + along * dx, a[1] + along * dy])
}

/// Rounds the corners a pointer leaves between two reports.
fn smooth(points: &[Point]) -> Vec<Point> {
    let [first, .., last] = points else { return points.to_vec() };
    let mut line = vec![*first];
    let mut from = *first;
    for pair in points.windows(2).skip(1) {
        let (control, to) = (pair[0], midpoint(pair[0], pair[1]));
        const STEPS: usize = 6;
        line.extend((1..=STEPS).map(|step| {
            let u = step as f32 / STEPS as f32;
            let at = |i: usize| {
                (1.0 - u) * (1.0 - u) * from[i] + 2.0 * (1.0 - u) * u * control[i] + u * u * to[i]
            };
            [at(0), at(1)]
        }));
        from = to;
    }
    line.push(*last);
    line
}

/// The two ends of an arrow's head.
fn barbs(from: Point, to: Point, width: f32) -> [Point; 2] {
    let head = (width * 4.5).min(distance(from, to) * 0.65);
    let angle = (to[1] - from[1]).atan2(to[0] - from[0]);
    [-1.0, 1.0].map(|side| {
        let turn = angle + side * std::f32::consts::PI / 7.0;
        [to[0] - head * turn.cos(), to[1] - head * turn.sin()]
    })
}

fn corners(a: Point, b: Point) -> [Point; 4] {
    [a, [b[0], a[1]], b, [a[0], b[1]]]
}

/// About how much room a label takes. Rune measures text only as it lays it out.
pub fn text_size(text: &str, size: f32) -> Point {
    let widest = text.lines().map(|line| line.chars().count()).max().unwrap_or(0);
    [widest as f32 * size * 0.6, size * LINE]
}

/// Line height of a label, in sizes.
pub const LINE: f32 = 1.25;

impl Figure {
    /// Too small to have been meant.
    pub fn is_stray(&self) -> bool {
        match self {
            Self::Draw { points, .. } => points.len() < 2,
            Self::Arrow { from, to, width } | Self::Frame { from, to, width } => {
                distance(*from, *to) < width * 2.0
            }
            Self::Text { text, .. } => text.trim().is_empty(),
        }
    }

    pub fn extend(&mut self, p: Point) {
        match self {
            Self::Draw { points, width } => {
                let step = *width * 0.25;
                if points.last().is_none_or(|last| distance(*last, p) >= step) {
                    points.push(p);
                }
            }
            Self::Arrow { to, .. } | Self::Frame { to, .. } => *to = p,
            Self::Text { .. } => {}
        }
    }

    pub fn is_at(&self, p: Point) -> bool {
        let near = |a: Point, b: Point, width: f32| distance_to_segment(p, a, b) <= width * 2.0;
        match self {
            Self::Draw { points, width } => {
                points.windows(2).any(|pair| near(pair[0], pair[1], *width))
            }
            Self::Arrow { from, to, width } => near(*from, *to, *width),
            Self::Frame { from, to, width } => {
                let corners = corners(*from, *to);
                (0..4).any(|i| near(corners[i], corners[(i + 1) % 4], *width))
            }
            Self::Text { at, size, text } => {
                let [w, h] = text_size(text, *size);
                (at[0]..=at[0] + w).contains(&p[0]) && (at[1]..=at[1] + h).contains(&p[1])
            }
        }
    }

    /// Adds the mark to `shape` at `scale` view points to an image pixel. Labels are text elements.
    pub fn paint(&self, shape: Shape, scale: f32, color: Color) -> Shape {
        let s = |p: Point| [p[0] * scale, p[1] * scale];
        match self {
            Self::Draw { points, width } => {
                let line: Vec<Point> = smooth(points).into_iter().map(s).collect();
                shape.stroke(line, width * scale, color)
            }
            Self::Arrow { from, to, width } => {
                let [left, right] = barbs(*from, *to, *width);
                shape.stroke(vec![s(*from), s(*to)], width * scale, color).stroke(
                    vec![s(left), s(*to), s(right)],
                    width * scale,
                    color,
                )
            }
            Self::Frame { from, to, width } => {
                let line: Vec<Point> = corners(*from, *to).into_iter().map(s).collect();
                shape.stroke_with(line, true, width * scale, rune::LineCap::Round, color)
            }
            Self::Text { .. } => shape,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smoothed_line_keeps_its_ends() {
        let line = smooth(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]);
        assert_eq!((line[0], line[line.len() - 1]), ([0.0, 0.0], [0.0, 10.0]));
        assert_eq!(smooth(&[[1.0, 1.0], [2.0, 2.0]]), [[1.0, 1.0], [2.0, 2.0]]);
    }

    #[test]
    fn marks_are_found_on_their_line_only() {
        let frame = Figure::Frame { from: [0.0, 0.0], to: [100.0, 60.0], width: 4.0 };
        assert!(frame.is_at([50.0, 5.0]) && frame.is_at([100.0, 30.0]));
        assert!(!frame.is_at([50.0, 30.0]));
        let arrow = Figure::Arrow { from: [0.0, 0.0], to: [100.0, 100.0], width: 4.0 };
        assert!(arrow.is_at([52.0, 50.0]) && !arrow.is_at([80.0, 20.0]));
    }

    #[test]
    fn a_click_is_not_a_mark() {
        let at = [5.0, 5.0];
        assert!(Figure::Arrow { from: at, to: [6.0, 5.0], width: 4.0 }.is_stray());
        assert!(Figure::Draw { points: vec![at], width: 4.0 }.is_stray());
    }
}

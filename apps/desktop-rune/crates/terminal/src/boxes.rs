//! Glyphs drawn from the cell's edges instead of the font, so lines and blocks meet their
//! neighbours without gaps: box drawing, blocks, braille and the powerline separators.

use rune::{Color, LineCap, Path, Shape};

/// The line from the centre of U+2500 to U+257F to the top, right, bottom and left edge: 0 none,
/// 1 light, 2 heavy, 3 double. A letter marks a dashed line and `-` a diagonal.
const ARMS: [&[u8; 4]; 128] = [
    b"0101", b"0202", b"1010", b"2020", b"h13 ", b"h23 ", b"v13 ", b"v23 ", b"h14 ", b"h24 ",
    b"v14 ", b"v24 ", b"0110", b"0210", b"0120", b"0220", b"0011", b"0012", b"0021", b"0022",
    b"1100", b"1200", b"2100", b"2200", b"1001", b"1002", b"2001", b"2002", b"1110", b"1210",
    b"2110", b"1120", b"2120", b"2210", b"1220", b"2220", b"1011", b"1012", b"2011", b"1021",
    b"2021", b"2012", b"1022", b"2022", b"0111", b"0112", b"0211", b"0212", b"0121", b"0122",
    b"0221", b"0222", b"1101", b"1102", b"1201", b"1202", b"2101", b"2102", b"2201", b"2202",
    b"1111", b"1112", b"1211", b"1212", b"2111", b"1121", b"2121", b"2112", b"2211", b"1122",
    b"1221", b"2212", b"1222", b"2122", b"2221", b"2222", b"h12 ", b"h22 ", b"v12 ", b"v22 ",
    b"0303", b"3030", b"0310", b"0130", b"0330", b"0013", b"0031", b"0033", b"1300", b"3100",
    b"3300", b"1003", b"3001", b"3003", b"1310", b"3130", b"3330", b"1013", b"3031", b"3033",
    b"0313", b"0131", b"0333", b"1303", b"3101", b"3303", b"1313", b"3131", b"3333", b"0110",
    b"0011", b"1001", b"1100", b"-/  ", b"-\\  ", b"-x  ", b"0001", b"1000", b"0100", b"0010",
    b"0002", b"2000", b"0200", b"0020", b"0201", b"1020", b"0102", b"2010",
];

const HEAVY: u8 = 2;
const DOUBLE: u8 = 3;

pub fn draws(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259f}' | '\u{2800}'..='\u{28ff}' | '\u{e0b0}'..='\u{e0bf}')
}

/// One cell in its row's points. `px` is a device pixel.
#[derive(Clone, Copy)]
pub struct Cell {
    pub x: f32,
    pub w: f32,
    pub h: f32,
    pub px: f32,
}

impl Cell {
    fn snap(self, value: f32) -> f32 {
        (value / self.px).round() * self.px
    }

    fn rect(self, shape: Shape, [x0, y0, x1, y1]: [f32; 4], color: Color) -> Shape {
        let (x0, x1, y0, y1) = (self.snap(x0), self.snap(x1), self.snap(y0), self.snap(y1));
        if x1 <= x0 || y1 <= y0 {
            return shape;
        }
        shape.rect([self.x + x0, y0, x1 - x0, y1 - y0], color)
    }

    fn light(self) -> f32 {
        self.snap(self.h / 16.0).max(self.px)
    }

    fn path(self, points: &[[f32; 2]]) -> Path {
        let at = |[x, y]: [f32; 2]| [self.x + x * self.w, y * self.h];
        let (first, rest) = points.split_first().expect("a shape has points");
        rest.iter().fold(Path::new().move_to(at(*first)), |path, point| path.line_to(at(*point)))
    }
}

pub fn draw(shape: Shape, c: char, cell: Cell, color: Color) -> Shape {
    match c {
        '\u{2500}'..='\u{257f}' => line(shape, c as usize - 0x2500, cell, color),
        '\u{2580}'..='\u{259f}' => block(shape, c as u32 - 0x2580, cell, color),
        '\u{2800}'..='\u{28ff}' => braille(shape, c as u32 - 0x2800, cell, color),
        '\u{e0b0}'..='\u{e0bf}' => powerline(shape, c as u32 - 0xe0b0, cell, color),
        _ => shape,
    }
}

fn line(shape: Shape, index: usize, cell: Cell, color: Color) -> Shape {
    match ARMS[index] {
        [b'-', kind, ..] => {
            let stroke = |shape: Shape, from, to| {
                shape.stroke_path(&cell.path(&[from, to]), cell.light(), LineCap::Butt, color)
            };
            let shape = if *kind == b'\\' { shape } else { stroke(shape, [1.0, 0.0], [0.0, 1.0]) };
            if *kind == b'/' { shape } else { stroke(shape, [0.0, 0.0], [1.0, 1.0]) }
        }
        [axis @ (b'h' | b'v'), weight, count, _] => {
            dashes(shape, *axis == b'h', weight - b'0', count - b'0', cell, color)
        }
        _ if (0x6d..=0x70).contains(&index) => corner(shape, index, cell, color),
        arms => junction(shape, arms.map(|arm| arm - b'0'), cell, color),
    }
}

fn dashes(shape: Shape, across: bool, weight: u8, count: u8, cell: Cell, color: Color) -> Shape {
    let thick = cell.light() * f32::from(weight);
    let (length, breadth) = if across { (cell.w, cell.h) } else { (cell.h, cell.w) };
    let step = length / f32::from(count);
    let gap = (step * 0.35).max(cell.px);
    let side = cell.snap((breadth - thick) / 2.0);
    (0..count).fold(shape, |shape, n| {
        let from = f32::from(n) * step + gap / 2.0;
        let to = from + step - gap;
        let rect =
            if across { [from, side, to, side + thick] } else { [side, from, side + thick, to] };
        cell.rect(shape, rect, color)
    })
}

/// A quarter ring joining the same bands the straight lines use.
fn corner(shape: Shape, index: usize, cell: Cell, color: Color) -> Shape {
    let (right, up) = (matches!(index, 0x6d | 0x70), matches!(index, 0x6f | 0x70));
    let light = cell.light();
    let x = cell.x + cell.snap((cell.w - light) / 2.0) + light / 2.0;
    let y = cell.snap((cell.h - light) / 2.0) + light / 2.0;
    let radius = (cell.w / 2.0).min(cell.h / 2.0);
    let (edge_x, toward_x) = if right { (cell.x + cell.w, 1.0) } else { (cell.x, -1.0) };
    let (edge_y, toward_y) = if up { (0.0, -1.0) } else { (cell.h, 1.0) };
    // The control distance that makes a cubic follow a circle.
    let bend = radius * (1.0 - 0.552_284_8);
    let path = Path::new()
        .move_to([x, edge_y])
        .line_to([x, y + toward_y * radius])
        .cubic_to([x, y + toward_y * bend], [x + toward_x * bend, y], [x + toward_x * radius, y])
        .line_to([edge_x, y]);
    shape.stroke_path(&path, light, LineCap::Butt, color)
}

fn junction(shape: Shape, [up, right, down, left]: [u8; 4], cell: Cell, color: Color) -> Shape {
    let light = cell.light();
    /// The offsets of a light, heavy and double line across one axis.
    struct Band {
        light: [f32; 2],
        heavy: [f32; 2],
        double: [f32; 2],
    }
    let band = |size: f32| {
        let start = cell.snap((size - light) / 2.0);
        let heavy = cell.snap((size - 2.0 * light) / 2.0);
        Band {
            light: [start, start + light],
            heavy: [heavy, heavy + 2.0 * light],
            double: [start - light, start + 2.0 * light],
        }
    };
    let (h, v) = (band(cell.h), band(cell.w));

    // How far an arm runs past the centre depends on the lines it has to close against. `far` is
    // the edge on the other side of the crossing line, counted from where the arm starts.
    let reach = |band: &Band, far: usize, sides: (u8, u8), own: u8, opposite: u8| {
        let near = 1 - far;
        if sides.0 == HEAVY || sides.1 == HEAVY {
            band.heavy[far]
        } else if sides.0 != sides.1 || own == opposite {
            if sides.0 == DOUBLE || sides.1 == DOUBLE { band.double[far] } else { band.light[far] }
        } else if sides == (0, 0) {
            band.light[far]
        } else {
            band.light[near]
        }
    };
    let up_end = reach(&h, 1, (left, right), up, down);
    let down_start = reach(&h, 0, (left, right), down, up);
    let left_end = reach(&v, 1, (up, down), left, right);
    let right_start = reach(&v, 0, (up, down), right, left);

    let mut rects: Vec<[f32; 4]> = Vec::new();
    match up {
        0 => {}
        HEAVY => rects.push([v.heavy[0], 0.0, v.heavy[1], up_end]),
        DOUBLE => {
            let end = |side| if side == DOUBLE { h.light[0] } else { up_end };
            rects.push([v.double[0], 0.0, v.light[0], end(left)]);
            rects.push([v.light[1], 0.0, v.double[1], end(right)]);
        }
        _ => rects.push([v.light[0], 0.0, v.light[1], up_end]),
    }
    match right {
        0 => {}
        HEAVY => rects.push([right_start, h.heavy[0], cell.w, h.heavy[1]]),
        DOUBLE => {
            let start = |side| if side == DOUBLE { v.light[1] } else { right_start };
            rects.push([start(up), h.double[0], cell.w, h.light[0]]);
            rects.push([start(down), h.light[1], cell.w, h.double[1]]);
        }
        _ => rects.push([right_start, h.light[0], cell.w, h.light[1]]),
    }
    match down {
        0 => {}
        HEAVY => rects.push([v.heavy[0], down_start, v.heavy[1], cell.h]),
        DOUBLE => {
            let start = |side| if side == DOUBLE { h.light[1] } else { down_start };
            rects.push([v.double[0], start(left), v.light[0], cell.h]);
            rects.push([v.light[1], start(right), v.double[1], cell.h]);
        }
        _ => rects.push([v.light[0], down_start, v.light[1], cell.h]),
    }
    match left {
        0 => {}
        HEAVY => rects.push([0.0, h.heavy[0], left_end, h.heavy[1]]),
        DOUBLE => {
            let end = |side| if side == DOUBLE { v.light[0] } else { left_end };
            rects.push([0.0, h.double[0], end(up), h.light[0]]);
            rects.push([0.0, h.light[1], end(down), h.double[1]]);
        }
        _ => rects.push([0.0, h.light[0], left_end, h.light[1]]),
    }
    rects.into_iter().fold(shape, |shape, rect| cell.rect(shape, rect, color))
}

fn block(shape: Shape, index: u32, cell: Cell, color: Color) -> Shape {
    let (w, h) = (cell.w, cell.h);
    let part = |n: u32| n as f32 / 8.0;
    let quadrants = |mask: u32| {
        let [mx, my] = [w / 2.0, h / 2.0];
        let all = [[0.0, 0.0, mx, my], [mx, 0.0, w, my], [0.0, my, mx, h], [mx, my, w, h]];
        all.into_iter().enumerate().filter(move |(n, _)| mask >> n & 1 == 1).map(|(_, rect)| rect)
    };
    match index {
        0x00 => cell.rect(shape, [0.0, 0.0, w, h / 2.0], color),
        n @ 0x01..=0x08 => cell.rect(shape, [0.0, h * (1.0 - part(n)), w, h], color),
        n @ 0x09..=0x0f => cell.rect(shape, [0.0, 0.0, w * part(0x10 - n), h], color),
        0x10 => cell.rect(shape, [w / 2.0, 0.0, w, h], color),
        n @ 0x11..=0x13 => {
            cell.rect(shape, [0.0, 0.0, w, h], color.alpha((n - 0x10) as f32 * 0.25))
        }
        0x14 => cell.rect(shape, [0.0, 0.0, w, h / 8.0], color),
        0x15 => cell.rect(shape, [w * 7.0 / 8.0, 0.0, w, h], color),
        n => {
            // Bits: upper left, upper right, lower left, lower right.
            let masks = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            quadrants(masks[(n - 0x16) as usize])
                .fold(shape, |shape, rect| cell.rect(shape, rect, color))
        }
    }
}

fn braille(shape: Shape, dots: u32, cell: Cell, color: Color) -> Shape {
    let size = cell.snap((cell.w / 4.0).min(cell.h / 8.0)).max(cell.px);
    let places = [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)];
    places.into_iter().enumerate().filter(|(bit, _)| dots >> bit & 1 == 1).fold(
        shape,
        |shape, (_, (col, row))| {
            let x = cell.snap(cell.w * (col as f32 + 0.5) / 2.0 - size / 2.0);
            let y = cell.snap(cell.h * (row as f32 + 0.5) / 4.0 - size / 2.0);
            cell.rect(shape, [x, y, x + size, y + size], color)
        },
    )
}

fn powerline(shape: Shape, index: u32, cell: Cell, color: Color) -> Shape {
    let fill =
        |shape: Shape, points: &[[f32; 2]]| shape.fill_path(&cell.path(points).close(), color);
    let stroke = |shape: Shape, points: &[[f32; 2]]| {
        shape.stroke_path(&cell.path(points), 1.0, LineCap::Butt, color)
    };
    let (top_left, top_right, bottom_left, bottom_right) =
        ([0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]);
    match index {
        0x0 => fill(shape, &[top_left, [1.0, 0.5], bottom_left]),
        0x1 => stroke(shape, &[top_left, [1.0, 0.5], bottom_left]),
        0x2 => fill(shape, &[top_right, [0.0, 0.5], bottom_right]),
        0x3 => stroke(shape, &[top_right, [0.0, 0.5], bottom_right]),
        n @ 0x4..=0x7 => {
            let (flat, tip) = if n < 0x6 { (0.0, 1.0) } else { (1.0, -1.0) };
            let at = |x: f32, y: f32| [cell.x + (flat + tip * x) * cell.w, y * cell.h];
            // Two cubics that follow half an ellipse.
            let k = 0.276_142_4;
            let path = Path::new()
                .move_to(at(0.0, 0.0))
                .cubic_to(at(2.0 * k, 0.0), at(1.0, 0.5 - k), at(1.0, 0.5))
                .cubic_to(at(1.0, 0.5 + k), at(2.0 * k, 1.0), at(0.0, 1.0));
            if n % 2 == 0 {
                shape.fill_path(&path.close(), color)
            } else {
                shape.stroke_path(&path, 1.0, LineCap::Butt, color)
            }
        }
        0x8 => fill(shape, &[top_left, bottom_right, bottom_left]),
        0xa => fill(shape, &[top_right, bottom_right, bottom_left]),
        0xc => fill(shape, &[top_left, top_right, bottom_left]),
        0xe => fill(shape, &[top_left, top_right, bottom_right]),
        0x9 | 0xf => stroke(shape, &[top_left, bottom_right]),
        _ => stroke(shape, &[top_right, bottom_left]),
    }
}

//! The charts that float over a sheet's cells, and where they are pinned.

use rune::El;

use super::chart::{self, Chart};
use super::package::Package;
use super::slides::theme::Theme;
use super::xml::{self, Element};
use crate::grid::Grid;

const EMU: f32 = 9525.0;
/// Of one sheet.
const CHARTS: usize = 200;

pub struct Placed {
    chart: Chart,
    from: Corner,
    to: End,
}

/// A point inside a cell: its row and column, and how far across and down it lies.
#[derive(Clone, Copy, Default)]
struct Corner {
    cell: [usize; 2],
    shift: [f32; 2],
}

enum End {
    Cell(Corner),
    /// Width and height.
    Size([f32; 2]),
}

impl Corner {
    fn read(it: &Element<'_>) -> Option<Self> {
        let number = |name: &str| it.child(name)?.text().trim().parse::<f32>().ok();
        Some(Self {
            cell: [number("row")? as usize, number("col")? as usize],
            shift: ["colOff", "rowOff"].map(|name| number(name).unwrap_or(0.0) / EMU),
        })
    }

    fn at(&self, grid: &Grid) -> [f32; 2] {
        let [row, col] = self.cell;
        let across = self.shift[0].clamp(0.0, grid.columns.size(col).max(0.0));
        let down = self.shift[1].clamp(0.0, grid.rows.size(row).max(0.0));
        [grid.columns.start(col) as f32 + across, grid.rows.start(row) as f32 + down]
    }
}

fn sides(it: &Element<'_>, names: [&str; 2]) -> Option<[f32; 2]> {
    let [across, down] = names.map(|name| it.number(name));
    Some([across? / EMU, down? / EMU])
}

impl Placed {
    /// How many rows and columns the sheet needs for all of it to be on the paper.
    pub fn extent(&self) -> [usize; 2] {
        match &self.to {
            End::Cell(corner) => corner.cell.map(|at| at + 2),
            // The smallest usual cell is 20 by 64.
            End::Size([width, height]) => {
                let [row, col] = self.from.cell;
                [row + (height / 20.0) as usize + 2, col + (width / 64.0) as usize + 2]
            }
        }
    }

    /// The chart, and its place among the cells: left, top, width and height.
    pub fn draw(&self, grid: &Grid) -> ([f32; 4], El) {
        let [x, y] = self.from.at(grid);
        let size = match &self.to {
            End::Cell(corner) => {
                let [right, bottom] = corner.at(grid);
                [(right - x).max(1.0), (bottom - y).max(1.0)]
            }
            End::Size(size) => *size,
        };
        ([x, y, size[0], size[1]], self.chart.draw(size, 1.0))
    }
}

/// The charts of the sheet in `part`, and whether any could not be read.
pub fn read(package: &mut Package, part: &str, theme: &Theme) -> (Vec<Placed>, bool) {
    let relations = package.relations(part);
    let Some(drawing) = relations.values().find(|relation| relation.kind == "drawing") else {
        return (Vec::new(), false);
    };
    let path = drawing.target.clone();
    let relations = package.relations(&path);
    let source = package.text(&path).unwrap_or_default();
    let root = xml::parse(&source).unwrap_or_default();
    let (mut charts, mut cut) = (Vec::new(), false);
    for anchor in root.elements().filter(|it| it.name.ends_with("Anchor")) {
        let Some(id) = anchor.find("chart").and_then(|chart| chart.get("id")) else { continue };
        let path = relations.get(id).map(|relation| &*relation.target);
        let size = || sides(anchor.child("ext")?, ["cx", "cy"]).map(End::Size);
        let from = match anchor.child("from") {
            Some(from) => Corner::read(from),
            None => anchor
                .child("pos")
                .and_then(|it| sides(it, ["x", "y"]))
                .map(|shift| Corner { shift, ..Corner::default() }),
        };
        let to = anchor.child("to").and_then(Corner::read).map(End::Cell).or_else(size);
        let chart = path.and_then(|path| chart::open(package, path, theme));
        match (chart, from, to) {
            (Some(chart), Some(from), Some(to)) if charts.len() < CHARTS => {
                charts.push(Placed { chart, from, to });
            }
            _ => cut = true,
        }
    }
    (charts, cut)
}

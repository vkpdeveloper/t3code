//! The machines as a map: this app, the environments it connects to, and what those are linked
//! with so that their agents can work there.

use std::collections::BTreeMap;

use rune::{Color, El, Shape, Tx, canvas_with, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{t, ui_state};
use t3_settings_connections::{LinkedMachine, environment_icon, linked_machines, refresh_links};
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, Segmented, font, icon, machine_icon, motion, status_dot,
};

use crate::live::Machines;

const SHOWN: &str = "machines.map";
const CARD: f32 = 56.0;
const STEP: f32 = CARD + 16.0;
/// Between two columns, where the lines run.
const GAP: f32 = 64.0;
const THIS_APP: &str = "this-app";

/// The environment picked on the map.
#[derive(Default)]
pub struct Picked(Option<String>);

struct Environment<'a> {
    id: &'a str,
    label: &'a str,
    connected: bool,
    links: Vec<LinkedMachine>,
}

/// What the map draws, from left to right after this app.
struct Map<'a> {
    environments: Vec<Environment<'a>>,
    /// Machines known only through a link: id, name and the colour of its first link.
    beyond: Vec<(String, String, Color)>,
}

#[derive(Clone, Copy)]
enum Line {
    /// From this app to an environment.
    Route(usize),
    /// Between two environments.
    Across(usize, usize),
    /// From an environment to a machine only it knows.
    Beyond(usize, usize),
}

pub fn is_shown(app: &App) -> bool {
    ui_state::get(app, SHOWN).unwrap_or(false)
}

pub fn switch(app: &App) -> El {
    let labels = [t!(app, "Cards"), t!(app, "Map")];
    Segmented::new("machines-view", &labels, usize::from(is_shown(app)))
        .on_change(|app, index, tx| {
            ui_state::set(app, SHOWN, &(index == 1));
            tx.animated();
        })
        .build(app)
}

fn read(app: &App) -> Map<'_> {
    let machines = app.get::<Machines>();
    let known = machines.environments();
    let mut beyond = BTreeMap::new();
    let environments = known.iter().map(|(id, label)| {
        let links = linked_machines(app, id);
        for link in &links {
            if !known.iter().any(|(id, _)| ***id == *link.environment) {
                let machine = (link.label.clone(), link.color);
                beyond.entry(link.environment.clone()).or_insert(machine);
            }
        }
        Environment { id, label, connected: machines.is_connected(id), links }
    });
    let environments = environments.collect();
    let beyond = beyond.into_iter().map(|(id, (label, color))| (id, label, color)).collect();
    Map { environments, beyond }
}

impl Map<'_> {
    /// Every line with the machines at its ends and its colour.
    fn lines(&self, app: &App) -> Vec<(Line, [&str; 2], Color)> {
        let c = &app.colors;
        let mut lines = Vec::new();
        for (from, environment) in self.environments.iter().enumerate() {
            let color = if environment.connected { c.success } else { c.text_faint };
            lines.push((Line::Route(from), [THIS_APP, environment.id], color));
            for link in &environment.links {
                let id = link.environment.as_str();
                let near = self.environments.iter().position(|it| it.id == id);
                let far = self.beyond.iter().position(|it| it.0 == id);
                let line = near
                    .map(|to| Line::Across(from, to))
                    .or_else(|| far.map(|to| Line::Beyond(from, to)));
                lines.extend(line.map(|line| (line, [environment.id, id], link.color)));
            }
        }
        lines
    }
}

pub fn view(app: &App) -> El {
    let map = read(app);
    let picked = app.get::<Picked>().0.as_deref();
    let rows = map.environments.len().max(map.beyond.len()).max(1);
    let height = rows as f32 * STEP - (STEP - CARD);
    let counts = [1, map.environments.len(), map.beyond.len()];
    let lines: Vec<_> = map
        .lines(app)
        .into_iter()
        .map(|(line, ends, color)| {
            let lit = picked.is_none_or(|id| ends.contains(&id));
            (line, color.alpha(if lit { 0.8 } else { 0.15 }))
        })
        .collect();
    let wires = canvas_with(move |[width, height], _| {
        lines.iter().fold(Shape::new(), |shape, (line, color)| {
            shape.stroke(curve(*line, width, height, counts), 1.5, *color)
        })
    });
    let screen = icon(Icon::Monitor, 16.0).color(app.colors.text_muted);
    let this_app = node(app, THIS_APP, screen, t!(app, "This app"), None);
    let environments = map.environments.iter().map(|it| {
        let (color, words) = if it.connected {
            (app.colors.success, t!(app, "Connected"))
        } else {
            (app.colors.text_faint, t!(app, "Not connected"))
        };
        let mark = environment_icon(app, it.id, 16.0);
        node(app, it.id, mark, it.label.to_owned(), Some((color, words)))
    });
    let beyond = map.beyond.iter().map(|(id, label, color)| {
        let words = Some((*color, t!(app, "Linked")));
        node(app, id, machine_icon(app, "server", 16.0), label.clone(), words)
    });
    let column = || col().grow(1.0).w(0.0).gap(STEP - CARD);
    let columns = row()
        .w_full()
        .h(height)
        .gap(GAP)
        .items_center()
        .child(column().child(this_app))
        .child(column().children(environments))
        .child(column().children(beyond));
    let scene = el()
        .w_full()
        .h(height)
        .child(wires.absolute(0.0, 0.0).w_full().h(height).a11y_hidden())
        .child(columns);
    col()
        .key("machines-map")
        .w_full()
        .max_w(960.0)
        .gap(24.0)
        .on_mount(|app: &mut App, _: &mut Tx| refresh_links(app))
        .child(scene)
        .children(details(app, &map))
}

/// The middle of card `index` in a column of `count`, centred in the map.
fn middle(index: usize, count: usize, height: f32) -> f32 {
    let column = count as f32 * STEP - (STEP - CARD);
    (height - column) / 2.0 + index as f32 * STEP + CARD / 2.0
}

fn curve(line: Line, width: f32, height: f32, counts: [usize; 3]) -> Vec<[f32; 2]> {
    let card = (width - 2.0 * GAP) / 3.0;
    let left = |column: usize| column as f32 * (card + GAP);
    let y = |column: usize, index| middle(index, counts[column], height);
    let (from, to, bend) = match line {
        Line::Route(to) => ([card, y(0, 0)], [left(1), y(1, to)], [GAP / 2.0, -GAP / 2.0]),
        Line::Beyond(from, to) => {
            ([left(1) + card, y(1, from)], [left(2), y(2, to)], [GAP / 2.0, -GAP / 2.0])
        }
        // Out of the right side and back in, further out the further apart they are. Each
        // direction leaves and arrives a little apart, so a link both ways shows as two lines.
        Line::Across(from, to) => {
            let apart = if from < to { -6.0 } else { 6.0 };
            let bulge = (24.0 + 12.0 * from.abs_diff(to) as f32).min(GAP) + apart;
            let edge = left(1) + card;
            ([edge, y(1, from) + apart], [edge, y(1, to) + apart], [bulge, bulge])
        }
    };
    let steps = 32;
    let at = |step: i32| {
        let t = step as f32 / steps as f32;
        let s = 1.0 - t;
        let [a, b, c, d] = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
        let x = (a + b) * from[0] + b * bend[0] + (c + d) * to[0] + c * bend[1];
        [x, (a + b) * from[1] + (c + d) * to[1]]
    };
    (0..=steps).map(at).collect()
}

fn node(app: &App, id: &str, mark: El, name: String, state: Option<(Color, String)>) -> El {
    let c = &app.colors;
    let on = app.get::<Picked>().0.as_deref() == Some(id);
    let pick = id.to_owned();
    let state = state.map(|(color, words)| {
        let words = text(words).font(font::SMALL).color(c.text_muted).truncate().shrink();
        row().w_full().gap(6.0).items_center().child(status_dot(color, 6.0)).child(words)
    });
    let title = text(name.clone()).font(font::BODY_MEDIUM).color(c.text).truncate();
    row()
        .key(format!("map-{id}"))
        .w_full()
        .h(CARD)
        .px(12.0)
        .gap(10.0)
        .items_center()
        .radius(10.0)
        .fill(if on { c.row_selected } else { c.surface })
        .border(1.0, if on { c.row_selected_border } else { c.hairline })
        .hover_fill(if on { c.row_selected } else { c.raised })
        .role("button")
        .label(name)
        .a11y_selected(on)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.5, c.focus)
        .transition(motion::rise())
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let picked = &mut app.get_mut::<Picked>().0;
            *picked = if picked.as_ref() == Some(&pick) { None } else { Some(pick.clone()) };
            tx.animated();
        })
        .child(mark)
        .child(col().grow(1.0).w(0.0).gap(3.0).child(title).children(state))
}

/// The links of the picked machine, both ways.
fn details(app: &App, map: &Map) -> Option<El> {
    let c = &app.colors;
    let picked = app.get::<Picked>().0.as_deref().filter(|id| *id != THIS_APP)?;
    let own = map.environments.iter().find(|it| it.id == picked);
    let far = map.beyond.iter().find(|it| it.0 == picked);
    let name = own.map(|it| it.label).or_else(|| far.map(|it| it.1.as_str()))?;
    let out = own.into_iter().flat_map(|it| &it.links).map(|link| (&*link.label, link));
    let back = map.environments.iter().flat_map(|from| {
        let links = from.links.iter().filter(|link| link.environment == picked);
        links.map(|link| (from.label, link))
    });
    let entry = |towards: bool, (label, link): (&str, &LinkedMachine)| {
        let words = if towards {
            t!(app, "Agents here can work on {machine}", machine = label)
        } else {
            t!(app, "Agents on {machine} can work here", machine = label)
        };
        row()
            .key(format!("map-link-{towards}-{label}"))
            .w_full()
            .gap(10.0)
            .py(8.0)
            .items_start()
            .child(el().pt(6.0).child(status_dot(link.color, 7.0)))
            .child(
                col()
                    .grow(1.0)
                    .w(0.0)
                    .gap(2.0)
                    .child(text(words).font(font::ROW).color(c.text).wrap())
                    .child(text(link.words.clone()).font(font::SMALL).color(c.text_muted).wrap()),
            )
    };
    let mut rows: Vec<El> = out.map(|it| entry(true, it)).collect();
    rows.extend(back.map(|it| entry(false, it)));
    if rows.is_empty() {
        let none = t!(app, "No linked environments");
        rows.push(text(none).font(font::ROW).color(c.text_muted));
    }
    let manage = Button::new(t!(app, "Manage environments"))
        .key("map-manage")
        .kind(ButtonKind::Outline)
        .size(ButtonSize::Sm)
        .on_press(|app, tx| app.emit(tx, Navigate(Route::Settings("connections"))));
    let title = text(name.to_owned()).font(font::BODY_MEDIUM).color(c.text_strong).truncate();
    let card = t3_ui::card(app)
        .key(format!("map-details-{picked}"))
        .w_full()
        .padding(16.0)
        .gap(8.0)
        .transition(motion::rise())
        .child(
            row()
                .w_full()
                .gap(12.0)
                .items_center()
                .child(title.role("heading").grow(1.0).w(0.0))
                .child(manage.build(app)),
        )
        .children(rows);
    Some(card)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_end_at_the_cards_they_join() {
        let counts = [1, 3, 1];
        let height = 3.0 * STEP - (STEP - CARD);
        let width = 3.0 * 200.0 + 2.0 * GAP;
        let ends = |line| {
            let curve = curve(line, width, height, counts);
            (curve[0], curve[curve.len() - 1])
        };
        let centre = height / 2.0;
        assert_eq!(ends(Line::Route(0)), ([200.0, centre], [264.0, CARD / 2.0]));
        assert_eq!(ends(Line::Beyond(2, 0)), ([464.0, height - CARD / 2.0], [528.0, centre]));
        let (from, to) = ends(Line::Across(0, 2));
        assert_eq!((from[0], to[0]), (464.0, 464.0));
        assert!(curve(Line::Across(0, 2), width, height, counts).iter().all(|at| at[0] < 528.0));
    }
}

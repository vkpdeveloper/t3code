//! The blocks of the card in the order people keep them, and dragging one to another place.

use std::cell::Cell;

use rune::{Color, Cursor, Cx, Drag, El, KeyEvent, Phase, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::t;
use t3_ui::{Icon, font, icon, menu, motion, separator};

use crate::items::{self, Block, Group, shows};
use crate::state::{BlockDrag, Details, state};
use crate::{
    automations, card, issues, lineage, machine, pulls, repositories, row as rows, servers, tasks,
    usage, workspace,
};

fn content(app: &App, thread: &ThreadRef, block: &str) -> Option<El> {
    let stack = |parts: Vec<El>| (!parts.is_empty()).then(|| col().w_full().children(parts));
    match block {
        "environment" if shows(app, block) => workspace::environment(app, thread),
        "workspace" if shows(app, block) => workspace::checkout(app, thread),
        "openIn" if shows(app, block) => workspace::open_in(app, thread),
        "scripts" if shows(app, block) => workspace::scripts(app, thread),
        "branch" if shows(app, block) => {
            let mut parts: Vec<El> = workspace::branch(app, thread).into_iter().collect();
            parts.extend(pulls::rows(app, thread));
            parts.extend(issues::rows(app, thread));
            stack(parts)
        }
        "git" if shows(app, "changes") => workspace::changes(app, thread),
        "repositories" if shows(app, block) => stack(repositories::rows(app, thread)),
        "servers" if shows(app, block) => servers::section_of(app, thread),
        "automations" if shows(app, block) => automations::section_of(app, thread),
        "relationships" => stack(lineage::sections(app, thread)),
        "tasks" if shows(app, block) => tasks::section_of(app, thread),
        "usage" if shows(app, block) => usage::limits(app, thread),
        "context" if shows(app, block) => usage::context(app, thread),
        "machineLoad" if shows(app, block) => machine::rows(app, thread),
        _ => None,
    }
}

fn block_key(id: &str) -> String {
    format!("thread-details-block-{id}")
}

pub(crate) fn blocks(app: &App, cx: &mut Cx<App>, thread: &ThreadRef) -> El {
    let mut shown: Vec<(&'static Block, El)> = Vec::new();
    for block in items::order(app) {
        if let Some(content) = content(app, thread, block.id) {
            shown.push((block, content));
        }
    }
    if shown.is_empty() {
        return empty(app);
    }
    let order: Vec<&'static str> = shown.iter().map(|(block, _)| block.id).collect();
    if let Some(drag) = &state(app).drag {
        drag.over.set(closest(cx, &order, drag.y));
        chip(app, cx, drag);
    }

    let mut units: Vec<(String, Option<Group>, Vec<El>)> = Vec::new();
    for (block, content) in shown {
        let content = framed(app, block, content, &order);
        match units.last_mut() {
            Some((_, group, blocks)) if block.group.is_some() && *group == block.group => {
                blocks.push(content);
            }
            _ => units.push((block.id.to_owned(), block.group, vec![content])),
        }
    }
    let units = units.into_iter().enumerate().map(|(index, (key, group, blocks))| {
        let body = if group.is_some() { rows::unit() } else { col().w_full() }.children(blocks);
        col()
            .key(format!("thread-details-unit-{key}"))
            .w_full()
            .children((index > 0).then(|| separator(app)))
            .child(body)
    });
    col().w_full().children(units)
}

fn empty(app: &App) -> El {
    let label = t(app, "Choose what to show", &[]);
    let trigger = rows::line("thread-details-choose")
        .child(rows::mark(app, Icon::SlidersHorizontal))
        .child(rows::name(app, label.clone()))
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .hover_fill(app.colors.row_highlight);
    rows::unit()
        .child(menu(app, "thread-details-choices", trigger, |menu| card::choices(app, menu)))
}

fn framed(app: &App, block: &'static Block, content: El, order: &[&'static str]) -> El {
    let drag = state(app).drag.as_ref();
    let is_dragged = drag.is_some_and(|drag| drag.block == block.id);
    let at = |id: &str| order.iter().position(|it| *it == id);
    let lands_after = drag.map(|drag| at(drag.block) < at(block.id));
    let is_target = !is_dragged && drag.is_some_and(|drag| drag.over.get() == Some(block.id));
    let line = lands_after.filter(|_| is_target).map(|after| {
        let line = el().w_full().h(2.0).radius(1.0).fill(app.colors.accent);
        let room = el().grow(1.0);
        let guide = col().absolute(0.0, 0.0).w_full().h_full().px(8.0).a11y_hidden();
        if after { guide.child(room).child(line) } else { guide.child(line).child(room) }
    });
    el().key(block_key(block.id))
        .w_full()
        .hover_group()
        .child(content.w_full().opacity(if is_dragged { 0.4 } else { 1.0 }))
        .child(grip(app, block, order))
        .children(line)
}

fn grip(app: &App, block: &'static Block, order: &[&'static str]) -> El {
    let c = &app.colors;
    // Beside the first row: a section's heading stands inside its padding, a row fills its box.
    let (x, y) = if block.group.is_none() { (0.0, 8.0) } else { (-8.0, 0.0) };
    let key = format!("{}-grip", block_key(block.id));
    let label = t3_prefs::t!(app, "Move {name}", name = t(app, block.label, &[]));
    let at = order.iter().position(|id| *id == block.id);
    let before = at.and_then(|at| order.get(at.checked_sub(1)?)).copied();
    let after = at.and_then(|at| order.get(at + 1)).copied();
    let grip = row()
        .key(key.clone())
        .absolute(x, y)
        .size(10.0, rows::HEIGHT)
        .center()
        .radius(4.0)
        .cursor(Cursor::Grab)
        .role("button")
        .label(label)
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .on_key(move |app: &mut App, press: &KeyEvent, tx: &mut Tx| {
            let target = match press.key {
                rune::Key::Up => before,
                rune::Key::Down => after,
                _ => return false,
            };
            if let Some(target) = target {
                items::move_block(app, tx, block.id, target);
                tx.animated();
            }
            true
        })
        .on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| {
            drag_block(app, block.id, drag, tx)
        })
        .child(icon(Icon::GripVertical, 12.0).color(c.text_faint).group_color(c.text_muted));
    motion::reveal_on_hover(grip, key)
}

fn drag_block(app: &mut App, block: &'static str, drag: &mut Drag, tx: &mut Tx) {
    match drag.phase {
        Phase::Down => {}
        Phase::Move => {
            let over = app.get::<Details>().drag.as_ref().and_then(|drag| drag.over.get());
            let y = drag.window[1];
            app.get_mut::<Details>().drag = Some(BlockDrag { block, y, over: Cell::new(over) });
        }
        Phase::Up => {
            let Some(held) = app.get_mut::<Details>().drag.take() else { return };
            let target = held.over.get().filter(|over| *over != block && !drag.cancelled);
            if let Some(target) = target {
                items::move_block(app, tx, block, target);
            }
            tx.animated();
        }
    }
}

fn closest(cx: &mut Cx<App>, order: &[&'static str], y: f32) -> Option<&'static str> {
    let away = |id: &str, cx: &mut Cx<App>| {
        let [_, top, _, height] = cx.layout(&block_key(id))?;
        Some((top + height / 2.0 - y).abs())
    };
    let known: Vec<_> = order.iter().filter_map(|id| Some((*id, away(id, cx)?))).collect();
    known.into_iter().min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
}

/// The name of the dragged block, following the pointer up and down.
fn chip(app: &App, cx: &mut Cx<App>, drag: &BlockDrag) {
    let Some([x, _, _, _]) = cx.layout("thread-details-card") else { return };
    let Some(block) = items::BLOCKS.iter().find(|block| block.id == drag.block) else { return };
    let c = &app.colors;
    let chip = row()
        .key("thread-details-drag")
        .absolute(x + 8.0, drag.y - rows::HEIGHT / 2.0)
        .h(rows::HEIGHT)
        .px(10.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .shadow(4.0, 12.0, Color::BLACK.alpha(0.5))
        .a11y_hidden()
        .child(icon(Icon::GripVertical, 12.0).color(c.text_muted))
        .child(text(t(app, block.label, &[])).font(font::ROW_MEDIUM).color(c.text_prose));
    app.popups(|layer| layer.push(chip));
}

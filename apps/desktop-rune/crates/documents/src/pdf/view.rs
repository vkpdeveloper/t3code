use std::f32::consts::E;

use rune::{
    Cursor, Cx, El, GrowthSpec, Key, KeyEvent, MagnifyEvent, ScrollPos, TextHighlight, Tx,
    WheelEvent, col, el, positioned_text, row, text,
};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonKind, ButtonSize, FieldSize, Icon, font};

use super::links::Target;
use super::{Document, Find, GAP, MAX_ZOOM, MIN_ZOOM};
use super::{close_find, go_to, open_find, scroller, search, show_match, step, zoom_to};
use crate::chrome;
use crate::state::{self, Id};

pub fn find_key(id: Id) -> String {
    format!("pdf-{id}-find")
}

pub fn view(app: &App, cx: &mut Cx<App>, id: Id, doc: &Document) -> El {
    let density = cx.env().scale;
    let cut = "Preview limited to 2,000 pages. Save this PDF to read it in full.";
    let stage = el()
        .key("stage")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .on_magnify(move |app: &mut App, pinch: MagnifyEvent, tx| {
            pinched(app, tx, id, pinch.delta * 200.0, [pinch.x, pinch.y])
        })
        .on_wheel(move |app: &mut App, wheel: WheelEvent, tx| {
            (wheel.mods.ctrl || wheel.mods.cmd)
                && pinched(app, tx, id, wheel.dy, [wheel.x, wheel.y])
        })
        .child(pages(app, id, doc, density))
        .children(doc.find.open.then(|| finder(app, id, &doc.find)));
    col()
        .key(format!("document-{id}"))
        .w_full()
        .h_full()
        .min_h(0.0)
        .on_key_preview(move |app: &mut App, key: &KeyEvent, tx| {
            let open = key.is_command('f');
            if open {
                open_find(app, tx, id);
            }
            open
        })
        .child(toolbar(app, id, doc))
        .children(doc.cut.then(|| chrome::notice(app, cut)))
        .child(stage)
}

fn pinched(app: &mut App, tx: &mut Tx, id: Id, by: f32, at: [f32; 2]) -> bool {
    let Some(doc) = state::pdf(app, id) else {
        return false;
    };
    let factor = E.powf(by.clamp(-25.0, 25.0) / 100.0);
    zoom_to(app, tx, id, Some(doc.scale() * factor), at);
    true
}

fn toolbar(app: &App, id: Id, doc: &Document) -> El {
    let count = doc.sizes.len();
    let line = t(
        app,
        if count == 1 { "{current} / {count} page" } else { "{current} / {count} pages" },
        &[("current", (doc.current + 1).into()), ("count", count.into())],
    );
    let page = doc.current;
    let fit = match doc.zoom {
        None => t(app, "Fit width", &[]),
        Some(zoom) => format!("{}%", (zoom * 100.0).round()),
    };
    let scale = doc.scale();
    let fit = Button::new(fit)
        .key("fit")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .tooltip(t(app, "Fit width", &[]))
        .on_press(move |app, tx| zoom_to(app, tx, id, None, [0.0; 2]));
    let previous = move |app: &mut App, tx: &mut Tx| go_to(app, tx, id, page.saturating_sub(1));
    let next = move |app: &mut App, tx: &mut Tx| go_to(app, tx, id, page + 1);
    chrome::bar(app)
        .child(chrome::status(app, line).grow(1.0))
        .child(chrome::tool(app, Icon::ChevronUp, "Previous page", page > 0, previous))
        .child(chrome::tool(app, Icon::ChevronDown, "Next page", page + 1 < count, next))
        .child(el().w(8.0))
        .child(chrome::tool(app, Icon::Minus, "Zoom out", scale > MIN_ZOOM, move |app, tx| {
            step(app, tx, id, false);
        }))
        .child(row().min_w(72.0).justify_center().child(fit.build(app)))
        .child(chrome::tool(app, Icon::Plus, "Zoom in", scale < MAX_ZOOM, move |app, tx| {
            step(app, tx, id, true);
        }))
}

fn pages(app: &App, id: Id, doc: &Document, density: f32) -> El {
    // Nothing can be sized until the first layout has said how wide the page may be.
    let count = if doc.viewport[0] > 0.0 { doc.sizes.len() } else { 0 };
    let scale = doc.scale();
    let list = col()
        .key("pages")
        .w(doc.width(scale))
        .selection_group(true)
        .growth(GrowthSpec::default())
        .virtual_rows(
            count,
            800.0,
            |_: &App, index| index.to_string().into(),
            move |app: &App, index| page(app, id, index),
        )
        .virtual_row_heights(move |app: &App, index| {
            let doc = state::pdf(app, id)?;
            let last = index + 1 == doc.sizes.len();
            let gap = if last { 2.0 * GAP } else { GAP };
            Some(doc.sizes[index][1] * doc.scale() + gap as f32)
        })
        .virtual_row_heights_version(scale.to_bits())
        .virtual_rows_version((doc.version, scale.to_bits()));
    col()
        .key(scroller(id))
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll_xy()
        .focusable(true)
        .label(t(app, "PDF pages", &[]))
        .fill(app.colors.canvas)
        .on_mount(move |app: &mut App, tx| {
            if let Some(doc) = state::pdf(app, id) {
                tx.scroll_to_instant(scroller(id), doc.offset[0], doc.offset[1]);
            }
        })
        .on_scroll_offset_state(move |app: &mut App, pos: ScrollPos, tx| {
            scrolled(app, id, pos, density, tx);
        })
        .child(list)
}

fn scrolled(app: &mut App, id: Id, pos: ScrollPos, density: f32, tx: &mut Tx) {
    let Some(doc) = state::pdf_mut(app, id) else {
        return;
    };
    let resized = doc.viewport != pos.viewport || doc.density != density;
    if resized && doc.zoom.is_none() && doc.viewport[0] > 0.0 && doc.viewport[0] != pos.viewport[0]
    {
        // Fitting to a new width keeps the page being read at the top.
        let old = doc.scale();
        let page = doc.page_at(f64::from(doc.offset[1]), old);
        let down = (f64::from(doc.offset[1]) - doc.top(page, old)) / f64::from(old);
        doc.viewport = pos.viewport;
        let new = doc.scale();
        doc.offset = [0.0, (doc.top(page, new) + down * f64::from(new)).max(0.0) as f32];
        tx.scroll_to_instant(scroller(id), 0.0, doc.offset[1]);
    } else if doc.viewport[0] > 0.0 {
        doc.offset = pos.offset;
    }
    doc.viewport = pos.viewport;
    doc.density = density;
    let current = doc.page_at(f64::from(doc.offset[1]) + GAP + 1.0, doc.scale());
    let same = current == doc.current && !resized;
    doc.current = current;
    doc.fetch();
    if same {
        tx.live_only();
    } else {
        tx.instant();
    }
}

fn page(app: &App, id: Id, index: usize) -> El {
    let Some(doc) = state::pdf(app, id) else {
        return el();
    };
    let scale = doc.scale();
    let [width, height] = doc.sizes[index].map(|side| side * scale);
    let mut sheet = el()
        .key("sheet")
        .size(width, height)
        // Paper is white whatever the theme.
        .fill(rune::Color::WHITE)
        .shadow(1.0, 6.0, app.colors.shade())
        .label(t(app, "Page {number}", &[("number", (index + 1).into())]));
    if let Some(drawn) = doc.drawn.get(&index) {
        match &drawn.pixels {
            Some(pixels) => {
                sheet = sheet.child(el().absolute(0.0, 0.0).size(width, height).pixels(pixels))
            }
            None => {
                let line = t(app, "This PDF page could not render.", &[]);
                sheet = sheet
                    .fill(app.colors.surface)
                    .center()
                    .child(text(line).font(font::SMALL).color(app.colors.text_muted).wrap());
            }
        }
        if let Some(letters) = &drawn.text {
            let hit = doc.find.hits.iter().position(|hit| hit.page == index);
            let marks = hit.into_iter().flat_map(|at| {
                let strength = if at == doc.find.at { 0.45 } else { 0.22 };
                let ink = app.colors.attention.alpha(strength);
                let ranges = doc.find.hits[at].ranges.iter();
                ranges.map(move |range| TextHighlight::new(range.clone(), ink).pad(0.0).radius(2.0))
            });
            sheet = sheet.child(
                positioned_text(letters)
                    .key("letters")
                    .absolute(0.0, 0.0)
                    .size(width, height)
                    .selectable(true)
                    // Drawn over the page's own letters, so they must show through.
                    .selection_color(app.colors.accent.alpha(0.3))
                    .cursor(Cursor::Text)
                    .text_highlights(marks),
            );
        }
        let links = drawn.links.iter().enumerate().map(|(at, link)| {
            let [x, y, w, h] = link.area.map(|side| side * scale);
            let target = link.target.clone();
            let area = el()
                .key(format!("link-{at}"))
                .absolute(x, y)
                .size(w, h)
                .radius(2.0)
                .cursor(Cursor::Pointer)
                .role("link")
                .hover_fill(app.colors.accent.alpha(0.12))
                .on_press(move |app: &mut App, tx: &mut Tx| match &target {
                    Target::Web(address) => t3_ui::open_link(app, tx, address),
                    Target::Page(page) => go_to(app, tx, id, *page),
                });
            match &link.target {
                Target::Web(address) => area.label(address.clone()).help(address.clone()),
                Target::Page(page) => {
                    area.label(t(app, "Page {number}", &[("number", (page + 1).into())]))
                }
            }
        });
        sheet = sheet.children(links);
    }
    row().w_full().pt(GAP as f32).items_start().justify_center().child(sheet)
}

fn finder(app: &App, id: Id, find: &Find) -> El {
    let c = &app.colors;
    let count = find.hits.len();
    let asked = !find.query.text.trim().is_empty();
    let line = match find.failed {
        Some(message) => t(app, message, &[]),
        None if !asked => String::new(),
        None if count == 0 && find.busy => t(app, "Searching…", &[]),
        None if count == 0 => t(app, "No matches", &[]),
        None => format!("{}/{count}", find.at + 1),
    };
    let field = t3_ui::input(&find.query, t(app, "Find in PDF", &[]), FieldSize::Compact)
        .placeholder(t(app, "Find in PDF", &[]))
        .autofocus()
        .on_edit(move |app: &mut App| state::query_mut(app, id))
        .on_change(move |app: &mut App, _: &mut Tx| search(app, id))
        .build(&app.kit)
        .key(find_key(id));
    let next =
        chrome::tool(app, Icon::ChevronDown, "Next matching page", count > 0, move |app, tx| {
            show_match(app, tx, id, 1);
        });
    let close = chrome::tool(app, Icon::X, "Close find", true, move |app, tx| {
        close_find(app, tx, id);
    });
    let status = text(line)
        .font(font::TINY.features("'tnum' 1"))
        .color(if find.failed.is_some() { c.error } else { c.text_muted })
        .wrap()
        .role("status");
    let long = find.failed.is_some();
    let bar = row()
        .w_full()
        .gap(4.0)
        .items_center()
        .child(row().grow(1.0).shrink().child(field))
        .children((!long && asked).then(|| status.clone().nowrap().px(4.0)))
        .child(next)
        .child(close);
    col()
        .key("finder")
        .pin(None, Some(12.0), Some(12.0), None)
        .w(288.0)
        .padding(6.0)
        .gap(6.0)
        .radius(12.0)
        .fill(c.overlay)
        .border(1.0, c.overlay_border)
        .transition(motion::popup(1.0, 0.0))
        .on_key_preview(move |app: &mut App, key: &KeyEvent, tx| {
            match key.key {
                Key::Escape => close_find(app, tx, id),
                Key::Enter => show_match(app, tx, id, if key.mods.shift { -1 } else { 1 }),
                _ => return false,
            }
            true
        })
        .child(bar)
        .children(long.then_some(status))
}

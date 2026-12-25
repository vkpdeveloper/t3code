//! The dialog's body: a live preview, the four lines with their items to drag, and the row height.

use std::cell::Cell;

use rune::{Cursor, Drag, El, Key, KeyEvent, LiveRegion, Phase, Tx, col, el, row, text};
use t3_core::{App, ThreadRef, motion};
use t3_prefs::{t, t_in, ui_state};
use t3_sidebar_row::{RowLook, lazy_row};
use t3_store::Store;
use t3_ui::{
    Button, ButtonKind, ButtonSize, Icon, MenuItem, SplitAxis, SplitHandle, font, icon, menu,
};

use super::model::{Layout, Line, SPACER, Token, drop_target};
use super::{current, save};

/// Pointer travel that turns a press into a drag.
const START: f32 = 4.0;
const ROOT: &str = "row-layout-editor";
const PREVIEW_ROWS: usize = 6;
const SIDEBAR_WIDTH: f32 = 256.0;
const SIDEBAR_MIN: f32 = 208.0;

#[derive(Default)]
pub(super) struct Editor {
    dragging: Option<Dragging>,
    /// The preview's width, once changed from the sidebar's own.
    preview: Option<f32>,
}

struct Dragging {
    key: String,
    /// Where on the item it was taken.
    grab: [f32; 2],
    at: [f32; 2],
    /// Where a drop would put it. Set while building, the only time positions can be read.
    target: Cell<Option<(Line, usize)>>,
    begun: bool,
}

pub(super) fn view(app: &App, layout: &Layout) -> El {
    let c = &app.colors;
    let dragging = app.get::<Editor>().dragging.as_ref().filter(|drag| drag.begun);
    if let Some(drag) = dragging {
        drag.target.set(target(layout, &drag.key, drag.at));
    }
    let spacer = Button::new(spacer_word(app))
        .key("row-layout-spacer")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Xs)
        .lead(Icon::Plus)
        .on_press(|app, tx| {
            tx.motion(motion::LAYOUT);
            save(app, tx, &current(app).with_spacer());
        });
    let hint = "Layout \u{b7} drag items to move them";
    let heading =
        row().w_full().items_center().child(caption(app, hint).grow(1.0)).child(spacer.build(app));
    let lines = Line::ALL.into_iter().fold(col().w_full().gap(6.0), |lines, line| {
        lines.child(lane(app, layout, line, dragging))
    });
    let status = "A thread's status, such as Working or Done, shows in place of its time. With the time hidden, the status stays at the end of the top line.";
    let body = col()
        .w_full()
        .gap(20.0)
        .children(preview(app))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(heading)
                .child(lines)
                .child(text(t(app, status, &[])).font(font::SMALL).color(c.text_muted).wrap()),
        )
        .child(height(app, layout));
    let lifted = dragging.and_then(|drag| {
        let [left, top, ..] = rune::memo::layout(ROOT)?;
        let token = layout.token(&drag.key)?;
        let ([x, y], [dx, dy]) = (drag.at, drag.grab);
        let chip = if token.is_spacer() { face(app, token).w(64.0) } else { face(app, token) };
        Some(
            el().absolute(x - dx - left, y - dy - top)
                .inert()
                .a11y_hidden()
                .child(chip.radius(6.0).fill(c.overlay).border(1.0, c.border)),
        )
    });
    el().key(ROOT).w_full().child(body).children(lifted)
}

fn caption(app: &App, words: &str) -> El {
    text(t(app, words, &[])).font(font::SMALL).color(app.colors.text_muted)
}

fn spacer_word(app: &App) -> String {
    t_in(app, "flexible empty space in a layout", "Spacer", &[])
}

/// The person's own latest threads, drawn by the sidebar's own row, so it cannot drift from it.
fn preview(app: &App) -> Option<El> {
    let c = &app.colors;
    let mut threads: Vec<_> = app
        .get::<Store>()
        .threads()
        .filter(|(_, thread)| thread.is_listed() && !thread.is_archived() && !thread.is_settled())
        .collect();
    if threads.is_empty() {
        return None;
    }
    threads.sort_by_key(|(_, thread)| std::cmp::Reverse(thread.updated_at));
    let sidebar = ui_state::get(app, "sidebar.width").unwrap_or(SIDEBAR_WIDTH).max(SIDEBAR_MIN);
    let width = app.get::<Editor>().preview.unwrap_or(sidebar);
    let room = rune::memo::layout_with(ROOT, |rect| rect[2] - 40.0).unwrap_or(600.0);
    let rows = threads.iter().take(PREVIEW_ROWS).map(|(environment, thread)| {
        let at = ThreadRef { environment: (*environment).clone(), thread: thread.id.clone() };
        lazy_row(app, &at, RowLook::default())
    });
    let list = col().w(width.min(room)).padding(4.0).inert().children(rows);
    let edge =
        SplitHandle::new("row-preview-edge", SplitAxis::Horizontal, width, SIDEBAR_MIN..=room)
            .reset(sidebar)
            .on_resize(|app, width, _, _| app.get_mut::<Editor>().preview = Some(width));
    let sheet = row().radius(6.0).fill(c.canvas).child(list).child(edge.build(app));
    let area = col()
        .key("row-preview-scroll")
        .w_full()
        .max_h(278.0)
        .scroll(Default::default())
        .child(row().w_full().px(16.0).py(12.0).justify_center().child(sheet));
    // The scroller sits inside the border, so rows do not run over it.
    let area =
        col().w_full().padding(1.0).radius(8.0).fill(c.surface).border(1.0, c.hairline).child(area);
    Some(col().w_full().gap(8.0).child(caption(app, "Preview")).child(area))
}

fn line_word(app: &App, line: Line) -> String {
    match line {
        Line::Top => t_in(app, "sidebar row line", "Top", &[]),
        Line::Middle => t_in(app, "sidebar row line", "Middle", &[]),
        Line::Bottom => t_in(app, "sidebar row line", "Bottom", &[]),
        Line::Hidden => t_in(app, "sidebar row items that are not shown", "Hidden", &[]),
    }
}

fn lane_key(line: Line) -> String {
    format!("row-line-{line:?}")
}

fn chip_key(key: &str) -> String {
    format!("row-item-{key}")
}

fn lane(app: &App, layout: &Layout, line: Line, dragging: Option<&Dragging>) -> El {
    let c = &app.colors;
    let insert = dragging.and_then(|drag| drag.target.get()).filter(|(on, _)| *on == line);
    let insert = insert.map(|(_, at)| at);
    let is_dragged = |token: &Token| dragging.is_some_and(|drag| drag.key == token.key);
    let hidden = line == Line::Hidden;
    let refuses = hidden && dragging.is_some_and(|drag| drag.key == "title");
    // Drawn over the gap, so items do not move aside for it.
    let mark = || {
        el().key("row-insert")
            .w(0.0)
            .h(20.0)
            .child(el().absolute(-4.0, 0.0).size(2.0, 20.0).radius(1.0).fill(c.accent))
    };
    let mut items = row().w(0.0).grow(1.0).gap(6.0).items_center().flex_wrap();
    let mut before = 0;
    let tokens = layout.line(line);
    for token in tokens {
        // The place counts without the dragged item, as a move takes it out first.
        if !is_dragged(token) {
            if insert == Some(before) {
                items = items.child(mark());
            }
            before += 1;
        }
        items = items.child(chip(app, token, is_dragged(token)));
    }
    if insert.is_some_and(|at| at >= before) {
        items = items.child(mark());
    }
    if hidden && tokens.is_empty() && insert.is_none() {
        let words = t(app, "Drop an item here to hide it.", &[]);
        items = items.child(text(words).font(font::SMALL).color(c.text_faint));
    }
    let name = line_word(app, line);
    let lane = row()
        .key(lane_key(line))
        .w_full()
        .min_h(44.0)
        .px(12.0)
        .py(6.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .role("group")
        .label(name.clone())
        .opacity(if refuses { 0.5 } else { 1.0 })
        .child(text(name).font(font::SMALL).color(c.text_muted).w(56.0))
        .child(items);
    match (insert.is_some(), hidden) {
        (true, _) => lane.fill(c.accent.alpha(0.12)).border(1.0, c.accent.alpha(0.5)),
        (false, true) => lane.border(1.0, c.border).border_dash(4.0, 3.0),
        (false, false) => lane.fill(c.surface).border(1.0, c.hairline),
    }
}

fn item_word(app: &App, id: &str) -> String {
    match id {
        "projectIcon" => t(app, "Project icon", &[]),
        "projectName" => t(app, "Project name", &[]),
        "environment" => t(app, "Environment", &[]),
        "branch" => t(app, "Branch and worktree", &[]),
        "terminals" => t(app, "Running terminals", &[]),
        "pullRequest" => t(app, "Pull request", &[]),
        "issues" => t(app, "Linked issues", &[]),
        "agents" => {
            t_in(app, "the AI provider running a thread, shown as its logo", "Provider", &[])
        }
        "subagents" => t(app, "Running subagents", &[]),
        "time" => t_in(
            app,
            "how long ago a thread was active, or its status such as Working",
            "Time and status",
            &[],
        ),
        SPACER => spacer_word(app),
        _ => t(app, "Thread title", &[]),
    }
}

fn item_icon(id: &str) -> Icon {
    match id {
        "projectIcon" => Icon::SquareDashed,
        "projectName" => Icon::Folder,
        "environment" => Icon::Laptop,
        "branch" => Icon::GitBranch,
        "terminals" => Icon::Terminal,
        "pullRequest" => Icon::GitPullRequestArrow,
        "issues" => Icon::CircleDot,
        "agents" => Icon::Cpu,
        "subagents" => Icon::Bot,
        "time" => Icon::Clock,
        _ => Icon::Type,
    }
}

fn form_word(app: &App, form: &str) -> String {
    match form {
        "compact" => t(app, "Icon only", &[]),
        "wide" => t(app, "Icon and name", &[]),
        "wrap" => t_in(app, "thread title may wrap", "Wrap to two lines", &[]),
        _ => t_in(app, "thread title stays on one line", "One line", &[]),
    }
}

fn face(app: &App, token: &Token) -> El {
    let c = &app.colors;
    if token.is_spacer() {
        let word = t_in(app, "flexible empty space in a layout", "space", &[]);
        return row()
            .w_full()
            .h(28.0)
            .items_center()
            .justify_center()
            .child(text(word).font(font::SMALL).color(c.text_faint));
    }
    let form =
        token.form.map(|form| text(form_word(app, form)).font(font::SMALL).color(c.text_faint));
    row()
        .h(28.0)
        .pl(4.0)
        .pr(8.0)
        .gap(6.0)
        .items_center()
        .child(icon(Icon::GripVertical, 12.0).color(c.text_faint))
        .child(icon(item_icon(token.id), 14.0).color(c.text_muted))
        .child(text(item_word(app, token.id)).font(font::SMALL).color(c.text))
        .children(form)
}

fn chip(app: &App, token: &Token, is_dragged: bool) -> El {
    let c = &app.colors;
    let name = item_word(app, token.id);
    let says = [("item", name.as_str().into())];
    let (dragged, moved) = (token.key.clone(), token.key.clone());
    let handle = face(app, token)
        .key(chip_key(&token.key))
        .radius(6.0)
        .cursor(if is_dragged { Cursor::Grabbing } else { Cursor::Grab })
        .role("button")
        .label(t(app, "Move {item}", &says))
        .description(t(app, "Use the arrow keys to move this item: left and right within its line, up and down to another line.", &[]))
        .focusable(true)
        .focus_ring(1.5, 0.0, c.focus)
        .on_drag(move |app: &mut App, drag: &mut Drag, tx: &mut Tx| on_drag(app, tx, &dragged, drag))
        .on_key(move |app: &mut App, key: &KeyEvent, tx: &mut Tx| on_key(app, tx, &moved, key));
    let shell = row()
        .key(format!("row-chip-{}", token.key))
        .items_center()
        .radius(6.0)
        .opacity(if is_dragged { 0.4 } else { 1.0 });
    if token.is_spacer() {
        return shell
            .w(0.0)
            .min_w(64.0)
            .grow(1.0)
            .border(1.0, c.border)
            .border_dash(3.0, 3.0)
            .child(handle);
    }
    let forms = token.form.map(|current| {
        let title = t(app, "Show {item} as", &says);
        let trigger = Button::icon(Icon::ChevronDown, title.clone())
            .key(format!("row-item-form-{}", token.key))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Micro)
            .build(app);
        let forms = token.forms().iter().map(|form| {
            let key = token.key.clone();
            MenuItem::new(form_word(app, form)).radio(*form == current).on_select(move |app, tx| {
                tx.motion(motion::LAYOUT);
                save(app, tx, &super::current(app).with_form(&key, form));
            })
        });
        menu(app, &format!("row-form-menu-{}", token.key), trigger, |menu| {
            menu.label(title).items(forms)
        })
    });
    shell
        .pr(if forms.is_some() { 2.0 } else { 0.0 })
        .fill(c.raised)
        .border(1.0, c.border)
        .child(handle)
        .children(forms)
}

fn on_drag(app: &mut App, tx: &mut Tx, key: &str, drag: &Drag) {
    match drag.phase {
        Phase::Down => {
            app.get_mut::<Editor>().dragging = Some(Dragging {
                key: key.to_owned(),
                grab: [drag.x, drag.y],
                at: drag.window,
                target: Cell::default(),
                begun: false,
            });
        }
        Phase::Move => {
            tx.instant();
            if let Some(dragging) = &mut app.get_mut::<Editor>().dragging {
                dragging.begun |= drag.dx.hypot(drag.dy) >= START;
                dragging.at = drag.window;
            }
        }
        Phase::Up => {
            let ended = app.get_mut::<Editor>().dragging.take().filter(|ended| ended.begun);
            if drag.cancelled() {
                return;
            }
            if let Some((line, at)) = ended.and_then(|ended| ended.target.get()) {
                tx.motion(motion::LAYOUT);
                save(app, tx, &current(app).moved(key, line, at));
            }
        }
    }
}

fn target(layout: &Layout, key: &str, at: [f32; 2]) -> Option<(Line, usize)> {
    let lines: Vec<_> = Line::ALL
        .into_iter()
        .filter_map(|line| Some((line, rune::memo::layout(&lane_key(line))?)))
        .collect();
    let items = Line::ALL.into_iter().flat_map(|line| {
        let rect = |token: &Token| {
            Some((line, token.key.clone(), rune::memo::layout(&chip_key(&token.key))?))
        };
        layout.line(line).iter().filter_map(rect).collect::<Vec<_>>()
    });
    drop_target(&lines, &items.collect::<Vec<_>>(), key, at)
}

/// Arrow keys move an item without a pointer: along its line, or to the line above or below.
fn on_key(app: &mut App, tx: &mut Tx, key: &str, pressed: &KeyEvent) -> bool {
    let layout = current(app);
    let Some((line, at)) = layout.find(key) else {
        return false;
    };
    let next_line = |step: isize| {
        let line = Line::ALL.get((line as usize).checked_add_signed(step)?).copied()?;
        let allowed = !(line == Line::Hidden && key == "title");
        allowed.then(|| (line, at.min(layout.line(line).len())))
    };
    let target = match pressed.key {
        Key::Left => at.checked_sub(1).map(|at| (line, at)),
        Key::Right => (at + 1 < layout.line(line).len()).then_some((line, at + 1)),
        Key::Up => next_line(-1),
        Key::Down => next_line(1),
        _ => return false,
    };
    let Some((to, place)) = target else {
        return true;
    };
    let item = item_word(app, layout.token(key).map_or(SPACER, |token| token.id));
    let next = layout.moved(key, to, place);
    // Saving numbers the spacers again, so focus goes by place rather than by key.
    let saved = Layout::resolve(&next.stored());
    let focus = match next.find(key) {
        Some((line, at)) => {
            let says = [
                ("item", item.into()),
                ("line", line_word(app, line).into()),
                ("position", (at + 1).into()),
                ("count", next.line(line).len().into()),
            ];
            let words = "{item} moved to {line}, position {position} of {count}.";
            tx.announce(t(app, words, &says), LiveRegion::Polite);
            saved.line(line).get(at)
        }
        None => {
            tx.announce(t(app, "Removed {item}.", &[("item", item.into())]), LiveRegion::Polite);
            saved.line(line).get(at).or(saved.line(line).last())
        }
    };
    if let Some(token) = focus {
        tx.focus_when_shown(chip_key(&token.key), true);
    }
    tx.motion(motion::LAYOUT);
    save(app, tx, &next);
    true
}

fn height(app: &App, layout: &Layout) -> El {
    let c = &app.colors;
    let choice = |same: bool, words: &str| {
        let on = layout.same_height == same;
        let dot = el()
            .size(16.0, 16.0)
            .radius(8.0)
            .center()
            .border(1.0, if on { c.accent } else { c.border })
            .fill(if on { c.accent } else { c.accent.alpha(0.0) })
            .children(on.then(|| el().size(6.0, 6.0).radius(3.0).fill(rune::Color::WHITE)));
        row()
            .key(format!("row-height-{same}"))
            .padding(10.0)
            .gap(12.0)
            .items_center()
            .radius(8.0)
            .fill(if on { c.accent.alpha(0.1) } else { c.accent.alpha(0.0) })
            .border(1.0, if on { c.focus.alpha(0.6) } else { c.border })
            .hover(if on { c.accent.alpha(0.1) } else { c.row_hover })
            .cursor(Cursor::Pointer)
            .role("radio")
            .checked(on)
            .label(t(app, words, &[]))
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 1.0, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                tx.motion(motion::CONTROL);
                let mut layout = current(app);
                layout.same_height = same;
                save(app, tx, &layout);
            })
            .child(sketch(app, same))
            .child(dot)
            .child(text(t(app, words, &[])).font(font::BODY).color(c.text).truncate().shrink())
    };
    let group = el()
        .w_full()
        .equal_columns(2)
        .gap(12.0)
        .role("radiogroup")
        .label(t(app, "Row height", &[]))
        .child(choice(false, "Fit each thread"))
        .child(choice(true, "Same height"));
    col().w_full().gap(8.0).child(caption(app, "Row height")).child(group)
}

/// Three threads: a full one, one with only a title, and one without a last line.
fn sketch(app: &App, same: bool) -> El {
    let c = &app.colors;
    let threads = [[true, true, true], [false, true, false], [true, true, false]];
    let widths = [0.6, 1.0, 0.8];
    let card = |lines: [bool; 3]| {
        let mut card = col()
            .w_full()
            .px(8.0)
            .py(6.0)
            .gap(4.0)
            .radius(4.0)
            .fill(c.canvas)
            .border(1.0, c.border);
        for (at, has) in lines.into_iter().enumerate() {
            if has || same {
                let tone = if at == 1 { c.text.alpha(0.7) } else { c.text_muted.alpha(0.5) };
                let tone = if has { tone } else { tone.alpha(0.0) };
                card = card.child(el().w_frac(widths[at]).h(4.0).radius(2.0).fill(tone));
            }
        }
        card
    };
    col()
        .w(96.0)
        .padding(6.0)
        .gap(4.0)
        .radius(6.0)
        .fill(c.raised)
        .a11y_hidden()
        .children(threads.map(card))
}

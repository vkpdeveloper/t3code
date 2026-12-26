//! One thread row in each of its shapes.

use std::f32::consts::FRAC_PI_2;

use rune::{Color, El, Key, KeyEvent, PointerPress, Side, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonSize, FieldSize, Icon, context_menu, font, icon, input, is_open, motion,
};

use crate::items::{RowView, machine, provider};
use crate::layout::{Item, Layout, Line, Token};
use crate::state::{self, Rows, SNOOZE_MENU, THREAD_MENU, rows};
use crate::status::facts;
use crate::{Place, RowLook, SelectionMenu, actions, menu, row_key, snooze};

/// The first column of every row: a thread's sign, a project's icon, a page's icon.
const LEAD: f32 = 16.0;
/// From a group's heading to the rows under it, with the line that ties them together.
const RAIL: f32 = 20.0;
/// Room at the end of a row for its two buttons, so they cover nothing when they appear.
const CORNER: f32 = 42.0;
/// How far a title takes to fade out under those buttons.
const FADE: f32 = 16.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Shape {
    /// The title over a quieter line, or whatever the person arranged.
    Card,
    /// One line, for threads out of the way.
    Slim,
    Folder {
        details: bool,
    },
}

pub fn build(app: &App, target: &ThreadRef, look: RowLook) -> El {
    let Some(facts) = facts(app, target) else { return el() };
    let settings = t3_prefs::client::settings(app);
    let shape = match look.place {
        Place::Folder { .. } if !facts.snoozed && !facts.thread.is_settled() => {
            Shape::Folder { details: settings.boring_sidebar_multiline_rows }
        }
        _ if facts.snoozed || facts.thread.is_settled() => Shape::Slim,
        _ => Shape::Card,
    };
    let (tick, wait) = facts.tick();
    if let Some(wait) = wait {
        state::wake_at(app, facts.now.0 + wait.max(1));
    }
    let layout = state::layout(app);
    let mut machine = machine(app, &target.environment);
    if layout.standard && app.environments.len() < 2 {
        // Every row would say the same.
        machine.label = "";
    }
    let (driver, provider_name) = provider(app, target, facts.thread);
    let view = RowView { app, target, driver, provider_name, machine, facts, look };
    let id = format!("{}-box", row_key(target));
    if state::is_renaming(app, target) {
        return view.draw(shape, &layout, false).key(id);
    }
    let menu_open = is_open(app, SNOOZE_MENU) && rows(app).menu.contains(target);
    let facts = &view.facts;
    let version = (
        (facts.thread.revision, facts.project.map(|project| project.revision), facts.status),
        (facts.unread, facts.woke, facts.snoozed, facts.can_snooze, tick),
        (shape, look, menu_open, &*layout),
        (driver, provider_name, &view.machine, tr(app).code(), t3_images::revision(app)),
    );
    rune::memo(id, version, || view.draw(shape, &layout, menu_open))
}

impl RowView<'_> {
    fn draw(&self, shape: Shape, layout: &Layout, menu_open: bool) -> El {
        let body = match shape {
            Shape::Card => self.card(layout, menu_open),
            Shape::Slim => self.slim(layout, menu_open),
            Shape::Folder { details } => self.folder(layout, menu_open, details),
        };
        // Lines of one project sit close, so the room between projects tells them apart.
        let gap = if self.in_folder() { 0.0 } else { 1.0 };
        let row = col().py(gap).child(self.press(body, menu_open));
        match self.look.place {
            Place::Group { last, active } => {
                let row = row.grow(1.0).min_w(0.0);
                rune::row().w_full().child(self.rail(last, active)).child(row)
            }
            _ => row.w_full(),
        }
    }

    /// Makes `body` the row a person presses, renames and right-clicks.
    fn press(&self, body: El, menu_open: bool) -> El {
        let c = &self.app.colors;
        let title = &self.facts.thread.title;
        let body = match (self.look.selected, self.look.marked) {
            (true, _) => body,
            (_, true) => body.fill(c.accent_faint()),
            _ if menu_open => body.fill(c.hover()),
            _ => body.hover_fill(c.hover()),
        };
        let on = |run: fn(&mut App, &mut Tx, &ThreadRef)| {
            let target = self.target.clone();
            move |app: &mut App, tx: &mut Tx| run(app, tx, &target)
        };
        let (hovered, pressed, named) =
            (self.target.clone(), self.target.clone(), self.target.clone());
        let marked = self.look.marked;
        body.key(row_key(self.target))
            .w_full()
            .radius(8.0)
            .press_scale(0.985)
            .hover_group()
            .role("button")
            .label(title.clone())
            .a11y_selected(self.look.selected || self.look.marked)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, -1.5, c.focus)
            .on_press(on(actions::press))
            .on_double_press(on(actions::rename))
            .on_hover_change(move |app: &mut App, over, tx: &mut Tx| {
                state::hover(app, tx, &hovered, over);
            })
            .on_secondary_press(move |app: &mut App, press: PointerPress, tx: &mut Tx| {
                let point = [press.x, press.y];
                if marked {
                    app.emit(tx, SelectionMenu { thread: pressed.clone(), point });
                } else {
                    actions::open_thread_menu(app, tx, &pressed, point);
                }
            })
            .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
                let rename = event.key == Key::Function(2);
                if rename {
                    actions::rename(app, tx, &named);
                }
                rename
            })
    }

    /// `lines` beside the first column, over the ground of the chosen row, which slides over from
    /// the row that had it.
    fn body(&self, lead: Option<El>, lines: Vec<El>) -> El {
        let ground = self.look.selected.then(|| motion::selection(self.app, "sidebar", 8.0));
        let lead = row().key("lead").size(LEAD, 20.0).shrink_by(0.0).center().children(lead);
        // Keyed, or the ground coming and going before them would pass each for the next one, and
        // both would show while one fades into the other.
        let lines = col().key("lines").grow(1.0).w(0.0).gap(2.0).children(lines);
        row().px(8.0).gap(8.0).items_start().children(ground).child(lead).child(lines)
    }

    fn in_folder(&self) -> bool {
        matches!(self.look.place, Place::Folder { .. })
    }

    fn sign(&self) -> Option<El> {
        self.facts.mark(self.app).map(|mark| mark.draw())
    }

    fn card(&self, layout: &Layout, menu_open: bool) -> El {
        let mut lines = layout.card(|item| self.has(item));
        if !layout.shows(Item::Time) {
            lines[0].get_or_insert_default().push(Token { item: Item::Time, second: false });
        }
        let title_line = layout.title_line();
        let all = [Line::Top, Line::Middle, Line::Bottom].into_iter().zip(lines);
        let lines = all.filter_map(|(line, tokens)| {
            let tokens = tokens?;
            let holds_title = line == title_line;
            let holds_corner = tokens.iter().any(|token| token.item == Item::Time);
            let height = if holds_title || holds_corner { 20.0 } else { 16.0 };
            let news = (layout.standard && !holds_title).then(|| self.news()).flatten();
            let content = self.line(tokens, menu_open, holds_title, news);
            let content = if holds_title && layout.title_wraps() {
                content.min_h(height)
            } else {
                content.h(height)
            };
            Some(content.key(["top", "middle", "bottom"][line as usize]))
        });
        self.body(self.sign(), lines.collect()).py(6.0)
    }

    /// One line of items. `news` takes the line's free room.
    fn line(
        &self,
        mut tokens: Vec<Token>,
        menu_open: bool,
        holds_title: bool,
        mut news: Option<El>,
    ) -> El {
        if holds_title && let Some(field) = self.rename_field() {
            return field;
        }
        let has = |tokens: &[Token], item| tokens.iter().any(|token| token.item == item);
        let time_last = tokens.last().is_some_and(|token| token.item == Item::Time);
        let spaced = has(&tokens, Item::Spacer);
        if time_last && !spaced && !holds_title {
            tokens.insert(tokens.len() - 1, Token { item: Item::Spacer, second: false });
        }
        if news.is_some() {
            // The project's mark still says which one it is.
            tokens.retain(|token| token.item != Item::ProjectName);
        }
        // Beside a title of two lines the rest stays level with the first.
        let wraps = has_wrapped_title(&tokens);
        let level = |item: El| match wraps {
            true => row().h(20.0).items_center().shrink().min_w(0.0).child(item),
            false => item,
        };
        let mut items = Vec::with_capacity(tokens.len() + 1);
        for token in tokens {
            match token.item {
                Item::Title => {
                    items.push(self.title(token.second, !spaced));
                    items.extend(self.pin().map(level));
                }
                Item::Time => items.push(self.corner_box(menu_open)),
                Item::Spacer if news.is_some() => items.extend(news.take()),
                Item::Spacer => items.extend(self.item(token)),
                _ => items.extend(self.item(token).map(level)),
            }
        }
        let line = row().w_full().gap(6.0).children(items);
        if wraps { line.items_start() } else { line.items_center() }
    }

    fn news(&self) -> Option<El> {
        let words = text(self.facts.news()?).font(font::SMALL).color(self.app.colors.text_faint);
        Some(words.truncate().grow(1.0).w(0.0))
    }

    fn title(&self, wrap: bool, fill: bool) -> El {
        let c = &self.app.colors;
        let calm = self.facts.is_calm() && !self.look.selected && !self.look.marked;
        let (style, color) = match calm {
            true => (font::ROW, c.text_prose),
            // Only the project's name is heavier there.
            false if self.in_folder() => (font::ROW, c.text),
            false => (font::ROW_MEDIUM, c.text),
        };
        let words = text(self.facts.thread.title.clone()).font(style).color(color);
        let words = if wrap { words.wrap().max_lines(2) } else { words.truncate() };
        let words = words.key("title").shrink().min_w(0.0);
        if fill { words.grow(1.0) } else { words }
    }

    fn rename_field(&self) -> Option<El> {
        let renaming = rows(self.app).renaming.as_ref().filter(|it| it.thread == *self.target)?;
        let (submit, blur, cancel) =
            (self.target.clone(), self.target.clone(), self.target.clone());
        let field = input(&renaming.edit, t(self.app, "Thread title", &[]), FieldSize::Compact)
            .height(20.0)
            .select_all_on_focus(true)
            .text_style(font::ROW_MEDIUM)
            .on_edit_opt(|app: &mut App| {
                app.get_mut::<Rows>().renaming.as_mut().map(|renaming| &mut renaming.edit)
            })
            .on_submit(move |app: &mut App, tx: &mut Tx| {
                actions::end_rename(app, tx, &submit, true)
            })
            .on_blur(move |app: &mut App, tx: &mut Tx| actions::end_rename(app, tx, &blur, true))
            .on_key_preview(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
                let leave = event.key == Key::Escape;
                if leave {
                    actions::end_rename(app, tx, &cancel, false);
                }
                leave
            })
            .autofocus()
            .build(&self.app.kit)
            .key(actions::rename_key(self.target));
        Some(row().w_full().h(20.0).child(field))
    }

    fn pin(&self) -> Option<El> {
        // Above the projects there are only pinned threads.
        if !self.facts.thread.is_pinned() || self.in_folder() {
            return None;
        }
        let c = &self.app.colors;
        let label = t(self.app, "Unpin thread", &[]);
        let target = self.target.clone();
        let glyph = |which, rest, over| {
            let glyph = row().absolute(0.0, 0.0).w_full().h_full().center();
            glyph.child(icon(which, 12.0).color(c.text_faint)).group_opacity(rest, over)
        };
        let pin = el()
            .key("unpin")
            .size(16.0, 16.0)
            .hover_group()
            .child(glyph(Icon::Pin, 1.0, 0.0))
            .child(glyph(Icon::PinOff, 0.0, 1.0))
            .role("button")
            .label(label.clone())
            .help(label)
            .focusable(true)
            .press_on_return()
            .focus_ring(1.5, 0.0, c.focus)
            .on_press(move |app: &mut App, tx: &mut Tx| {
                actions::unpin(app, tx, std::slice::from_ref(&target));
            });
        Some(pin)
    }

    /// The end of a row: a status or a time, and under the pointer the row's buttons.
    fn corner_box(&self, menu_open: bool) -> El {
        row()
            .key("corner")
            .h(20.0)
            .min_w(if self.in_folder() { 0.0 } else { CORNER })
            .shrink_by(0.0)
            .items_center()
            .justify_end()
            .child(self.corner())
            .child(self.controls(menu_open))
    }

    fn controls(&self, menu_open: bool) -> El {
        let button = |glyph, label: &str| {
            Button::icon(glyph, t(self.app, label, &[]))
                .size(ButtonSize::Micro)
                .tooltip_side(Side::Right)
        };
        let act = |run: fn(&mut App, &mut Tx, &[ThreadRef])| {
            let target = self.target.clone();
            move |app: &mut App, tx: &mut Tx| run(app, tx, std::slice::from_ref(&target))
        };
        let mut buttons = Vec::new();
        if self.facts.snoozed {
            buttons
                .push(button(Icon::AlarmClockOff, "Wake thread now").on_press(act(actions::wake)));
        } else if self.facts.thread.is_settled() {
            buttons.push(button(Icon::Undo2, "Un-settle thread").on_press(act(actions::unsettle)));
        } else {
            if self.facts.can_snooze || self.facts.woke {
                let woke = self.facts.woke;
                let label = if woke { "Woke from snooze" } else { "Snooze thread" };
                let glyph = if woke { Icon::AlarmClock } else { Icon::Clock };
                let (target, key) =
                    (self.target.clone(), format!("{}-snooze", row_key(self.target)));
                let open = button(glyph, label).key(key.clone()).expanded(menu_open);
                buttons.push(open.on_press(move |app, tx| {
                    actions::open_snooze_menu(app, tx, &target, key.clone());
                }));
            }
            buttons.push(button(Icon::Check, "Settle thread").on_press(act(actions::settle)));
        }
        // Keep the time and the title's layout fixed. The fade covers just the title's tail.
        let width = FADE + 31.0 + 22.0 * buttons.len() as f32;
        let c = &self.app.colors;
        let tint = if self.look.selected { c.accent_soft() } else { c.hover() };
        let fade = |color: Color| {
            let stops = [(0.0, color.alpha(0.0)), (1.0, color)];
            el().absolute(0.0, 0.0).w(FADE).h_full().linear_gradient(FRAC_PI_2, stops)
        };
        let ground = |color| el().pin(Some(FADE), Some(0.0), Some(0.0), Some(0.0)).fill(color);
        let mark = match self.driver {
            "grok" | "xai" => t3_ui::brand(self.app, t3_ui::Brand::Xai, 12.0),
            driver => t3_ui::agent_icon(self.app, driver, 12.0),
        };
        let first = rune::Anim::from(motion::OVERLAY.exit);
        let second = rune::Anim { delay: motion::stagger(4), ..motion::CONTROL.into() };
        // A pivot just beyond the icon moves it four points left as it grows into place.
        let mark = row()
            .size(18.0, 20.0)
            .center()
            .child(mark)
            .role("img")
            .label(self.provider_name)
            .help(self.provider_name)
            .origin(1.75, 0.5)
            .group_scale(1.18)
            .group_focus_within(row_key(self.target))
            .group_motion(second, motion::CONTROL);
        // Clear the title before the controls arrive, and restore it after they leave.
        let mask = el().absolute(0.0, 0.0).w_full().h_full().children([
            fade(c.canvas),
            ground(c.canvas),
            fade(tint),
            ground(tint),
        ]);
        let controls = row()
            .w_full()
            .h_full()
            .gap(2.0)
            .pr(4.0)
            .items_center()
            .justify_end()
            .child(mark)
            .children(buttons.into_iter().map(|button| button.build(self.app)));
        let reveal = |part: El, enter, exit| {
            if menu_open {
                part
            } else {
                motion::reveal_on_hover(part, row_key(self.target)).group_motion(enter, exit)
            }
        };
        row()
            .key("controls")
            .absolute(-width, 0.0)
            .size(width, 20.0)
            .child(reveal(mask, first, second))
            .child(reveal(controls, second, first))
    }

    /// The items a one-line row keeps, after its title.
    fn extras(&self, layout: &Layout, items: &[Item]) -> Vec<El> {
        let shown = items.iter().filter(|item| layout.shows(**item));
        shown.filter_map(|item| self.item(Token { item: *item, second: false })).collect()
    }

    fn slim(&self, layout: &Layout, menu_open: bool) -> El {
        let c = &self.app.colors;
        let lead = layout.shows(Item::ProjectIcon).then_some(self.facts.project).flatten();
        let lead = lead.map(|project| {
            t3_images::project(self.app, &self.target.environment, project, 16.0)
                .group_opacity(0.5, 1.0)
        });
        if let Some(field) = self.rename_field() {
            return self.body(lead, vec![field]).py(4.0);
        }
        let title = {
            let color = if self.look.selected { c.text } else { c.text_muted };
            let words = text(self.facts.thread.title.clone()).font(font::ROW).color(color);
            words.key("title").group_color(c.text).truncate().grow(1.0).shrink().min_w(0.0)
        };
        let line = row()
            .w_full()
            .h(20.0)
            .gap(6.0)
            .items_center()
            .child(title)
            .children(self.pin())
            .children(self.extras(layout, &[Item::Terminals, Item::Issues]))
            .child(self.corner_box(menu_open));
        self.body(lead, vec![line]).py(4.0)
    }

    fn rail(&self, last: bool, active: bool) -> El {
        let color = self.app.colors.text.alpha(if active { 0.28 } else { 0.12 });
        let rail = col().w(RAIL).h_full().shrink_by(0.0).pl(15.5).a11y_hidden();
        let rail = rail.pb(if last { 8.0 } else { 0.0 });
        rail.child(el().w(1.0).grow(1.0).fill(color))
    }

    /// Under a project's heading, in line with it.
    fn folder(&self, layout: &Layout, menu_open: bool, details: bool) -> El {
        let news = (details && layout.standard).then(|| self.news()).flatten();
        let has = |item| self.has(item);
        let below = details.then(|| layout.under_title(has, news.is_some())).flatten();
        let on_title = layout.line(layout.title_line());
        let own = |item| {
            !matches!(
                item,
                Item::Title | Item::ProjectIcon | Item::ProjectName | Item::Time | Item::Spacer
            )
        };
        let extras =
            on_title.iter().filter(|token| own(token.item)).filter_map(|it| self.item(*it));
        let foreign = matches!(self.look.place, Place::Folder { foreign: true });
        let project = foreign.then_some(Token { item: Item::ProjectIcon, second: false });
        let project = project.and_then(|token| self.item(token));
        let line = self
            .rename_field()
            .unwrap_or_else(|| {
                row()
                    .w_full()
                    .h(20.0)
                    .gap(6.0)
                    .items_center()
                    .child(self.title(false, true))
                    .children(extras)
                    .children(self.pin())
                    .children(project)
                    .child(self.corner_box(menu_open))
            })
            .key("top");
        let below =
            below.map(|tokens| self.line(tokens, menu_open, false, news).key("details").h(16.0));
        self.body(self.sign(), std::iter::once(line).chain(below).collect()).py(4.0)
    }
}

fn has_wrapped_title(tokens: &[Token]) -> bool {
    tokens.iter().any(|token| token.item == Item::Title && token.second)
}

/// The menus rows open. Only the overlay draws them.
pub fn menus(app: &App) {
    let targets = &rows(app).menu;
    if let [target] = targets.as_slice() {
        let _ = context_menu(app, THREAD_MENU, el(), |it| menu::fill(app, it, target));
    }
    let _ = context_menu(app, SNOOZE_MENU, el(), |it| snooze::button_menu(app, it, targets));
}

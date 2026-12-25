//! One thread row in each of its shapes.

use rune::{El, Key, KeyEvent, PointerPress, Side, Tx, col, el, row, text};
use t3_core::{App, ThreadRef};
use t3_prefs::{t, tr};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, context_menu, font, icon, input, is_open,
    motion,
};

use crate::items::{RowView, machine, numbers, providers};
use crate::layout::{Item, Layout, Line, Token};
use crate::state::{self, Rows, SNOOZE_MENU, THREAD_MENU, rows};
use crate::status::facts;
use crate::{Place, RowLook, SelectionMenu, actions, menu, row_key, snooze};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Shape {
    /// Up to three lines.
    Card,
    /// One line, for threads out of the way.
    Slim,
    Outline {
        last: bool,
        active: bool,
    },
    Folder {
        details: bool,
    },
}

pub fn build(app: &App, target: &ThreadRef, look: RowLook) -> El {
    let Some(facts) = facts(app, target) else { return el() };
    let settings = t3_prefs::client::settings(app);
    let shape = match look.place {
        Place::Group { last, active } => Shape::Outline { last, active },
        Place::Folder => Shape::Folder { details: settings.boring_sidebar_multiline_rows },
        Place::List if facts.snoozed || facts.thread.is_settled() => Shape::Slim,
        Place::List => Shape::Card,
    };
    let (tick, wait) = facts.tick();
    if let Some(wait) = wait {
        state::wake_at(app, facts.now.0 + wait.max(1));
    }
    let layout = state::layout(app);
    let view = RowView {
        app,
        target,
        providers: providers(app, target, &facts),
        machine: machine(app, &target.environment),
        facts,
        look,
    };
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
        (&view.providers, &view.machine, tr(app).code(), t3_images::revision(app)),
    );
    rune::memo(id, version, || view.draw(shape, &layout, menu_open))
}

impl RowView<'_> {
    /// The selected row's ground, which slides over from the row that had it. On the way it lies
    /// over the rows between them, so it lets them through.
    fn ground(&self) -> Option<El> {
        let c = &self.app.colors;
        self.look.selected.then(|| {
            el().key("ground")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .radius(6.0)
                .fill(motion::sheer(c.row_selected, c.canvas))
                .border(1.0, motion::sheer(c.row_selected_border, c.canvas))
                .matched("sidebar-selection")
                .matched_motion(motion::CONTROL)
                .matched_in_place()
                .a11y_hidden()
        })
    }

    fn draw(&self, shape: Shape, layout: &Layout, menu_open: bool) -> El {
        let body = match shape {
            Shape::Card => self.card(layout, menu_open),
            Shape::Slim => self.slim(layout, menu_open),
            Shape::Outline { last, active } => {
                return self.outline(layout, menu_open, last, active);
            }
            Shape::Folder { details } => self.folder(layout, menu_open, details),
        };
        col().w_full().py(2.0).child(self.press(body, menu_open))
    }

    /// Makes `body` the row a person presses, renames and right-clicks.
    fn press(&self, body: El, menu_open: bool) -> El {
        let c = &self.app.colors;
        let title = &self.facts.thread.title;
        let body = match (self.look.selected, self.look.marked) {
            (true, _) => body,
            (_, true) => body.fill(c.row_highlight),
            _ if menu_open => body.fill(c.row_hover),
            _ => body.hover_fill(c.row_hover),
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
            .radius(6.0)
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

    fn card(&self, layout: &Layout, menu_open: bool) -> El {
        let [top, middle, bottom] = layout.card(|item| self.has(item));
        let mut top = top.unwrap_or_default();
        if !layout.shows(Item::Time) {
            top.push(Token { item: Item::Time, second: false });
        }
        let title_line = layout.title_line();
        let wraps = layout.title_wraps();
        let height =
            |line: Line, own: f32| if line == title_line { 20.0_f32.max(own) } else { own };
        let line = |line: Line, tokens: Vec<Token>, own: f32| {
            let content = self.line(tokens, menu_open, line == Line::Top);
            let content = if line == title_line && wraps {
                content.min_h(height(line, own))
            } else {
                content.h(height(line, own))
            };
            content.key(["top", "middle", "bottom"][line as usize])
        };
        // Keyed, or the ground coming and going before them would pass each line for the next one,
        // and both would show while one fades into the other.
        let wrap = |key, top, line| el().key(key).w_full().pt(top).child(line);
        let mut body =
            col().px(10.0).py(8.0).children(self.ground()).child(line(Line::Top, top, 20.0));
        body = body.children(
            middle.map(|it| line(Line::Middle, it, 20.0)).map(|it| wrap("middle-box", 4.0, it)),
        );
        body.children(
            bottom.map(|it| line(Line::Bottom, it, 16.0)).map(|it| wrap("bottom-box", 2.0, it)),
        )
    }

    /// One line of items. The corner holds the hover controls on whichever line it is.
    fn line(&self, mut tokens: Vec<Token>, menu_open: bool, top: bool) -> El {
        let has = |tokens: &[Token], item| tokens.iter().any(|token| token.item == item);
        let time_last = tokens.last().is_some_and(|token| token.item == Item::Time);
        let spaced = has(&tokens, Item::Spacer);
        if time_last && !spaced && !has(&tokens, Item::Title) {
            tokens.insert(tokens.len() - 1, Token { item: Item::Spacer, second: false });
        }
        let corner = has(&tokens, Item::Time);
        let pin_at = usize::from(tokens.first().is_some_and(|it| it.item == Item::ProjectIcon));
        let mut items = Vec::with_capacity(tokens.len() + 1);
        for token in tokens {
            match token.item {
                Item::Title => items.push(self.title(token.second, !spaced)),
                Item::Time => {
                    let rest = self.corner(false);
                    items.push(if menu_open {
                        rest.opacity(0.0)
                    } else {
                        rest.group_opacity(1.0, 0.0)
                    });
                }
                _ => items.extend(self.item(token)),
            }
        }
        if top && let Some(pin) = self.pin() {
            items.insert(pin_at.min(items.len()), pin);
        }
        let controls = corner.then(|| self.controls(true, menu_open));
        row().w_full().gap(6.0).items_center().children(items).children(controls)
    }

    fn title(&self, wrap: bool, fill: bool) -> El {
        let c = &self.app.colors;
        if let Some(field) = self.rename_field() {
            return field;
        }
        let style = if self.recedes() { font::ROW } else { font::ROW_MEDIUM };
        let words = text(self.facts.thread.title.clone()).font(style).color(c.text_strong);
        let words = if wrap { words.wrap().max_lines(2) } else { words.truncate() };
        let words = words.key("title").shrink().min_w(0.0);
        self.quiet(if fill { words.grow(1.0) } else { words })
    }

    fn rename_field(&self) -> Option<El> {
        let renaming = rows(self.app).renaming.as_ref().filter(|it| it.thread == *self.target)?;
        let (submit, blur, cancel) =
            (self.target.clone(), self.target.clone(), self.target.clone());
        let field = input(&renaming.edit, t(self.app, "Thread title", &[]), FieldSize::Compact)
            .height(20.0)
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
        Some(row().grow(1.0).min_w(0.0).child(field))
    }

    fn pin(&self) -> Option<El> {
        if !self.facts.thread.is_pinned() {
            return None;
        }
        let c = &self.app.colors;
        let label = t(self.app, "Unpin thread", &[]);
        let target = self.target.clone();
        let glyph = |which, rest, over| {
            let glyph = row().absolute(0.0, 0.0).w_full().h_full().center();
            glyph.child(icon(which, 12.0).color(c.text_muted)).group_opacity(rest, over)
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

    /// The buttons that take the corner's place under the pointer. They lie over the line, so
    /// nothing in it moves.
    fn controls(&self, words: bool, menu_open: bool) -> El {
        let c = &self.app.colors;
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
            let settle = if words {
                Button::new(t(self.app, "Settle", &[]))
                    .lead(Icon::Check)
                    .kind(ButtonKind::GhostMuted)
                    .size(ButtonSize::Micro)
                    .tooltip(t(self.app, "Settle thread", &[]))
                    .tooltip_side(Side::Right)
            } else {
                button(Icon::Check, "Settle thread")
            };
            buttons.push(settle.on_press(act(actions::settle)));
        }
        let ground = match (self.look.selected, self.look.marked) {
            (true, _) => c.row_selected,
            (_, true) => c.row_highlight,
            _ => c.row_hover,
        };
        let group = row()
            .h_full()
            .pl(6.0)
            .gap(2.0)
            .items_center()
            .fill(ground)
            .children(buttons.into_iter().map(|button| button.build(self.app)));
        let over = row().key("controls").absolute(0.0, 0.0).w_full().h_full().justify_end();
        let over = over.child(group);
        if menu_open { over } else { motion::reveal_on_hover(over, row_key(self.target)) }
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
                .group_opacity(0.4, 1.0)
        });
        let time = match self.facts.wakes_in(self.app) {
            Some(left) => row()
                .gap(4.0)
                .items_center()
                .child(icon(Icon::AlarmClock, 12.0).color(c.link))
                .child(text(left).font(numbers(font::TINY)).color(c.link)),
            None => {
                let ago = self.facts.ago(self.app);
                text(ago).font(numbers(font::TINY)).color(c.text_faint)
            }
        };
        let time = if menu_open { time.opacity(0.0) } else { time.group_opacity(1.0, 0.0) };
        let title = self.rename_field().unwrap_or_else(|| {
            let color = if self.look.selected { c.text_strong } else { c.text_muted };
            let words = text(self.facts.thread.title.clone()).font(font::ROW).color(color);
            words.key("title").group_color(c.text_strong).truncate().grow(1.0).shrink().min_w(0.0)
        });
        row().h(36.0).px(10.0).items_center().children(self.ground()).child(
            row()
                .w_full()
                .h(20.0)
                .gap(10.0)
                .items_center()
                .children(lead)
                .child(title)
                .children(self.pin())
                .children(self.extras(layout, &[Item::Terminals, Item::Issues]))
                .child(time)
                .child(self.controls(false, menu_open)),
        )
    }

    /// The title with its marks, for rows under a heading.
    fn heading_line(
        &self,
        layout: &Layout,
        menu_open: bool,
        icon_only: bool,
        lead: Option<El>,
    ) -> El {
        let on_title = layout.line(layout.title_line()).iter().copied();
        let implied = |item| {
            matches!(
                item,
                Item::Title | Item::ProjectIcon | Item::ProjectName | Item::Time | Item::Spacer
            ) || icon_only && matches!(item, Item::PullRequest | Item::Agents)
        };
        let extras = on_title.filter(|token| !implied(token.item)).filter_map(|it| self.item(it));
        let shows_corner = !icon_only || self.facts.mark(self.app).is_some();
        let corner = shows_corner.then(|| {
            let corner = self.corner(icon_only);
            if menu_open { corner.opacity(0.0) } else { corner.group_opacity(1.0, 0.0) }
        });
        row()
            .key("top")
            .w_full()
            .h(24.0)
            .gap(6.0)
            .items_center()
            .children(lead)
            .child(self.title(false, true))
            .children(extras)
            .children(self.pin())
            .children(corner)
            .child(self.controls(false, menu_open))
    }

    fn details(&self, layout: &Layout, outline: bool) -> Option<El> {
        let tokens = layout.under_title(outline, |item| self.has(item))?;
        let items = tokens.into_iter().filter_map(|token| self.item(token));
        Some(row().key("details").w_full().h(16.0).gap(6.0).items_center().children(items))
    }

    fn outline(&self, layout: &Layout, menu_open: bool, last: bool, active: bool) -> El {
        let lead = layout.shows(Item::ProjectIcon).then_some(self.facts.project).flatten();
        let lead = lead.map(|project| {
            self.quiet(t3_images::project(self.app, &self.target.environment, project, 14.0))
        });
        let body = col()
            .pl(8.0)
            .pr(10.0)
            .py(4.0)
            .children(self.ground())
            .child(self.heading_line(layout, menu_open, true, lead))
            .children(self.details(layout, true));
        row()
            .w_full()
            .child(self.rail(last, active))
            .child(col().grow(1.0).min_w(0.0).py(1.0).child(self.press(body, menu_open)))
    }

    /// The line that ties a row to its group's heading, ending in an elbow at the last one.
    fn rail(&self, last: bool, active: bool) -> El {
        const X: f32 = 11.0;
        const ELBOW: f32 = 17.0;
        let color = self.app.colors.text.alpha(if active { 0.4 } else { 0.2 });
        let rail = el().w(20.0).h_full().a11y_hidden();
        if last {
            let elbow = el().absolute(X, 0.0).size(8.0, ELBOW).corners([0.0, 0.0, 0.0, 6.0]);
            return rail.child(elbow.border_sides([0.0, 0.0, 1.0, 1.0], color));
        }
        rail.child(el().absolute(X, 0.0).w(1.0).h_full().fill(color))
            .child(el().absolute(X, ELBOW - 1.0).size(8.0, 1.0).fill(color))
    }

    fn folder(&self, layout: &Layout, menu_open: bool, details: bool) -> El {
        col()
            .pl(34.0)
            .pr(10.0)
            .py(4.0)
            .children(self.ground())
            .child(self.heading_line(layout, menu_open, false, None))
            .children(details.then(|| self.details(layout, false)).flatten())
    }
}

/// The menus rows open. Only the overlay draws them.
pub fn menus(app: &App) {
    let targets = &rows(app).menu;
    if let [target] = targets.as_slice() {
        let _ = context_menu(app, THREAD_MENU, el(), |it| menu::fill(app, it, target));
    }
    let _ = context_menu(app, SNOOZE_MENU, el(), |it| snooze::button_menu(app, it, targets));
}

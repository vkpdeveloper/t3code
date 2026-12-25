//! One shortcut's row, and the row that writes a new one.

use rune::{El, KeyEvent, Tx, col, row, text};
use t3_core::App;
use t3_prefs::t_in;
use t3_ui::{
    Button, ButtonKind, ButtonSize, ComboboxOption, Icon, MenuItem, SearchSelect, font, icon,
    keycaps, menu, motion, outline_badge,
};

use super::rows::{self, Row, Source, wire};
use super::{Draft, Keybindings, NEW, capture, labels, state, stop_adding, when_editor};
use crate::common::{muted, narrow, t};

/// The field that takes key presses; only one takes them at a time.
pub const CAPTURE: &str = "keybinding-capture";
const FIELD_WIDTH: f32 = 176.0;
const STACK_BELOW: f32 = 512.0;

pub fn pill_key(id: &str) -> String {
    format!("keys-{id}")
}

fn unassigned(app: &App) -> String {
    t_in(app, "keyboard shortcut with no key assigned", "Unassigned", &[])
}

fn start_recording(app: &mut App, tx: &mut Tx, id: &str) {
    state(app).recording = Some(id.to_owned());
    tx.focus_when_shown(CAPTURE, true);
    tx.animated();
}

/// The box that shows the keys while they change, and takes the next press once focused.
fn field(app: &App, id: &str, draft: &Draft, label: String) -> El {
    let c = &app.colors;
    let recording = app.get::<Keybindings>().recording.as_deref() == Some(id);
    let written = draft.chord.as_ref().map(wire).filter(|_| !recording);
    let shown = written
        .clone()
        .unwrap_or_else(|| if recording { t(app, "Press shortcut", &[]) } else { unassigned(app) });
    let ink = if written.is_some() { c.text } else { c.text_faint };
    let (pressed, focused, clicked) = (id.to_owned(), id.to_owned(), id.to_owned());
    row()
        .key(if recording { CAPTURE.to_owned() } else { format!("field-{id}") })
        .w(FIELD_WIDTH)
        .h(28.0)
        .px(8.0)
        .items_center()
        .radius(6.0)
        .fill(c.raised)
        .border(1.0, c.overlay_border)
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .role("textbox")
        .label(label)
        .a11y_value(written.unwrap_or_default())
        .child(text(shown).font(font::MONO).color(ink).truncate().shrink())
        .on_key(move |app: &mut App, event: &KeyEvent, tx: &mut Tx| {
            capture(app, &pressed, event, tx)
        })
        .on_focus_change(move |app: &mut App, on, tx: &mut Tx| {
            let recording = &mut state(app).recording;
            if !on && recording.as_deref() == Some(&*focused) {
                *recording = None;
                tx.animated();
            }
        })
        .on_press(move |app: &mut App, tx: &mut Tx| start_recording(app, tx, &clicked))
}

fn pill(app: &App, row_of: &Row, label: &str) -> El {
    let c = &app.colors;
    let chord = row_of.chord().filter(|_| !row_of.unassigned);
    let named = match &chord {
        Some(chord) => chord.label_on(rune::KeyPlatform::current()),
        None => unassigned(app),
    };
    let label = t(
        app,
        "Edit shortcut for {command}: {shortcut}",
        &[("command", label), ("shortcut", &named)],
    );
    let content = match &chord {
        Some(chord) => keycaps(app, &wire(chord)),
        None => text(named).font(font::BODY).color(c.text_muted),
    };
    let id = row_of.id.clone();
    row()
        .key(pill_key(&id))
        .h(28.0)
        .px(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(c.row_hover)
        .focusable(true)
        .focus_ring(1.5, -1.5, c.focus)
        .role("button")
        .label(label)
        .child(content)
        .on_press(move |app: &mut App, tx: &mut Tx| start_recording(app, tx, &id))
}

fn conflict_mark(app: &App, id: &str, draft: &Draft) -> Option<El> {
    let rows = &app.get::<Keybindings>().rows;
    let label = |command: &str| labels::command_label(app, command);
    let clashes = rows::conflicts(rows, id, draft.chord, draft.when.as_ref(), label);
    let said = match clashes.as_slice() {
        [] => return None,
        [command] => t(app, "Conflicts with {command}.", &[("command", command)]),
        commands => {
            let more = commands.len() > 3;
            let named = commands[..commands.len().min(3)].join(", ");
            let line = if more {
                "Conflicts with {commands}, and more."
            } else {
                "Conflicts with {commands}."
            };
            t(app, line, &[("commands", &named)])
        }
    };
    let rule = "The most recent matching binding wins when both conditions can apply.";
    let mark = icon(Icon::TriangleAlert, 14.0).color(app.colors.attention);
    Some(
        row()
            .key("conflict")
            .focusable(true)
            .radius(4.0)
            .focus_ring(1.5, 1.0, app.colors.focus)
            .label(said.clone())
            .help(format!("{said} {}", t(app, rule, &[])))
            .child(mark),
    )
}

fn actions(app: &App, row_of: &Row, label: &str, group: &str) -> Option<El> {
    let can_reset = row_of.source == Source::Custom && row_of.default.is_some();
    let can_unassign = row_of.source == Source::Default && row_of.binding.is_some();
    // Reset to default is the way back. Removing would drop the default for good.
    let can_remove = row_of.source != Source::Default && !row_of.unassigned;
    if !can_reset && !can_unassign && !can_remove {
        return None;
    }
    let id = &row_of.id;
    let trigger =
        Button::icon(Icon::Ellipsis, t(app, "Actions for {command}", &[("command", label)]))
            .kind(ButtonKind::GhostMuted)
            .size(ButtonSize::Sm)
            .disabled(app.get::<Keybindings>().saving.is_some())
            .build(app);
    type Act = fn(&mut App, &mut Tx, &str);
    let item = |label: String, act: Act| {
        let id = id.clone();
        MenuItem::new(label).on_select(move |app, tx| act(app, tx, &id))
    };
    let trigger = menu(app, &format!("keybinding-menu-{id}"), trigger, |menu| {
        let reset = can_reset.then(|| item(t(app, "Reset to default", &[]), super::reset));
        let unassign = can_unassign.then(|| {
            let context = "verb, removes the key from a keyboard shortcut";
            item(t_in(app, context, "Unassign", &[]), super::unassign).danger()
        });
        let remove = can_remove.then(|| {
            item(t_in(app, "verb, removes a keybinding", "Remove", &[]), super::remove).danger()
        });
        menu.maybe(reset).maybe(unassign).maybe(remove)
    });
    Some(motion::reveal_on_hover(row().child(trigger), group.to_owned()))
}

fn save_button(app: &App, id: &str, disabled: bool) -> El {
    let saving = app.get::<Keybindings>().saving.as_deref() == Some(id);
    let label = if saving { t(app, "Saving", &[]) } else { t_in(app, "verb", "Save", &[]) };
    let id = id.to_owned();
    Button::new(label)
        .key("save")
        .primary()
        .size(ButtonSize::Sm)
        .disabled(saving || disabled || when_editor::is_broken(app, &id))
        .on_press(move |app, tx| super::save(app, tx, &id))
        .build(app)
}

fn when_line(app: &App, id: &str, draft: &Draft, label: String) -> El {
    let title = t_in(app, "heading for keybinding conditions", "When", &[]);
    row()
        .gap(4.0)
        .min_w(0.0)
        .items_center()
        .child(text(title).font(font::SMALL).color(app.colors.text_faint))
        .child(when_editor::trigger(app, id, draft.when.as_ref(), label))
}

/// Name and condition on the left, keys on the right; one above the other when narrow.
fn line(app: &App, key: String, title: El, below: El, control: El) -> El {
    let words = col().gap(2.0).min_w(0.0).child(title).child(below);
    let base = row()
        .hover_group()
        .w_full()
        .min_h(56.0)
        .px(16.0)
        .py(8.0)
        .hover_fill(app.colors.row_hover.alpha(0.5));
    let content = if narrow(&key, STACK_BELOW) {
        col().w_full().gap(6.0).child(words.w_full()).child(control)
    } else {
        row().w_full().gap(16.0).items_center().child(words.grow(1.0).shrink()).child(control)
    };
    base.key(key).child(content)
}

pub fn build(app: &App, row_of: &Row, label: String) -> El {
    let c = &app.colors;
    let keybindings = app.get::<Keybindings>();
    let id = row_of.id.as_str();
    let saved = Draft { chord: row_of.chord(), when: row_of.when().cloned() };
    let draft = keybindings.drafts.get(id).unwrap_or(&saved);
    let dirty = draft.chord != saved.chord || draft.when != saved.when;
    let recording = keybindings.recording.as_deref() == Some(id);

    let badge = (row_of.source != Source::Default).then(|| {
        let label = t_in(app, "keybinding source badge", row_of.source.label(), &[]);
        outline_badge(app, label)
    });
    let title = row()
        .gap(8.0)
        .min_w(0.0)
        .items_center()
        .child(
            text(label.clone())
                .font(font::BODY_MEDIUM)
                .color(c.text)
                .truncate()
                .shrink()
                .help(row_of.command.to_string()),
        )
        .children(badge);
    let below = if row_of.unassigned && !dirty {
        muted(app, t(app, "No keyboard shortcut assigned. Click Unassigned to set one.", &[]))
    } else {
        let name = t(app, "Edit when clause for {command}", &[("command", &label)]);
        when_line(app, id, draft, name)
    };
    let key = format!("keybinding-{id}");
    let keys = if recording || dirty {
        let name = t(app, "Keybinding for {command}", &[("command", &label)]);
        field(app, id, draft, name)
    } else {
        pill(app, row_of, &label)
    };
    let mut parts: Vec<El> = conflict_mark(app, id, draft)
        .into_iter()
        .chain(actions(app, row_of, &label, &key))
        .chain(dirty.then(|| save_button(app, id, draft.chord.is_none())))
        .chain([keys])
        .collect();
    // Under the name the keys start the line, with room for the hidden menu after them.
    if narrow(&key, STACK_BELOW) {
        parts.reverse();
    }
    let control = row().gap(6.0).items_center().children(parts);
    line(app, key, title, below, control)
}

pub fn adding(app: &App) -> El {
    let keybindings = app.get::<Keybindings>();
    let command = keybindings.adding.clone().flatten();
    let empty = Draft::default();
    let draft = keybindings.drafts.get(NEW).unwrap_or(&empty);
    let name = command.as_deref().map(|command| labels::command_label(app, command));
    let title = text(t(app, "New keybinding", &[])).font(font::BODY_MEDIUM).color(app.colors.text);
    let when = match &name {
        None => t(app, "Edit when clause for new keybinding", &[]),
        Some(name) => t(app, "Edit when clause for {command}", &[("command", name)]),
    };
    let keys = match &name {
        None => t(app, "Keybinding for new keybinding", &[]),
        Some(name) => t(app, "Keybinding for {command}", &[("command", name)]),
    };
    let cancel = Button::icon(Icon::X, t(app, "Cancel new keybinding", &[]))
        .key("cancel-new")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .disabled(keybindings.saving.is_some())
        .tooltip(t(app, "Cancel", &[]))
        .on_press(stop_adding)
        .build(app);
    let missing = command.is_none() || draft.chord.is_none();
    let control = row()
        .gap(8.0)
        .items_center()
        .flex_wrap()
        .child(commands(app, command.as_deref()))
        .children(conflict_mark(app, NEW, draft))
        .child(field(app, NEW, draft, keys))
        .child(save_button(app, NEW, missing))
        .child(cancel);
    line(app, "keybinding-new".into(), title, when_line(app, NEW, draft, when), control)
}

fn commands(app: &App, current: Option<&str>) -> El {
    let rows = &app.get::<Keybindings>().rows;
    let mut seen = std::collections::HashSet::new();
    let mut commands: Vec<_> = rows
        .iter()
        .filter(|row| seen.insert(row.command.clone()))
        .map(|row| (row.command.clone(), labels::command_label(app, &row.command)))
        .collect();
    commands.sort_by_cached_key(|(command, _)| {
        labels::sort_key(command, |command| labels::command_label(app, command))
    });
    let keys = |command: &str| {
        let bound = rows.iter().filter(|row| &*row.command == command && !row.unassigned);
        let bound = bound.filter(|row| !rows::is_never(row.when())).filter_map(Row::chord);
        let mut names: Vec<_> =
            bound.map(|chord| chord.label_on(rune::KeyPlatform::current())).collect();
        names.dedup();
        names.join(", ")
    };
    let options = commands
        .into_iter()
        .map(|(command, label)| ComboboxOption::new(&*command, label).detail(keys(&command)))
        .collect();
    let label = t(app, "Command", &[]);
    SearchSelect::new("new-keybinding-command", label.clone())
        .options(options)
        .current(current.unwrap_or_default())
        .placeholder(label)
        .search_placeholder(t(app, "Search", &[]))
        .empty(t(app, "No results found.", &[]))
        .width(224.0)
        .list_width(384.0)
        .on_change(|app, command, _| state(app).adding = Some(Some(command.into())))
        .build(app)
}

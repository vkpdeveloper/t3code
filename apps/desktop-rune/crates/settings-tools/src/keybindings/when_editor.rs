//! The panel that edits when a shortcut applies, as text or as conditions and groups.

use std::collections::BTreeSet;
use std::rc::Rc;

use rune::{El, TextEdit, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::keys::{self, When};
use t3_prefs::t_in;
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Popover, Select, close, font, icon, input,
    is_open, open,
};

use super::{Keybindings, state};
use crate::common::t;

pub const POPOVER: &str = "keybinding-when";

/// Names the app answers beyond those the default shortcuts use.
const CORE: [&str; 8] = [
    "terminalFocus",
    "terminalOpen",
    "previewOpen",
    "composerEmpty",
    "isWeb",
    "isDesktop",
    "true",
    "false",
];

/// The condition being edited and the row it belongs to.
pub struct Editing {
    pub row: String,
    pub text: TextEdit,
}

impl Editing {
    fn parsed(&self) -> Result<Option<When>, ()> {
        let text = self.text.text.trim();
        if text.is_empty() { Ok(None) } else { When::parse(text).map(Some).map_err(drop) }
    }
}

/// Whether the text typed for this row does not read as a condition.
pub fn is_broken(app: &App, id: &str) -> bool {
    let editing = app.get::<Keybindings>().editing.as_ref();
    is_open(app, POPOVER) && editing.is_some_and(|it| it.row == id && it.parsed().is_err())
}

pub fn trigger(app: &App, id: &str, when: Option<&When>, label: String) -> El {
    let shown = when.map_or_else(|| t(app, "Always", &[]), When::to_string);
    let ink = if when.is_some() { app.colors.text } else { app.colors.text_muted };
    let owner = id.to_owned();
    let expression = super::rows::clause(when);
    let editing = app.get::<Keybindings>().editing.as_ref();
    let expanded = is_open(app, POPOVER) && editing.is_some_and(|it| it.row == id);
    row()
        .key(trigger_key(id))
        .h(24.0)
        .px(6.0)
        .gap(4.0)
        .min_w(0.0)
        .shrink()
        .items_center()
        .radius(6.0)
        .hover_fill(app.colors.row_hover)
        .focusable(true)
        .focus_ring(1.5, -1.5, app.colors.focus)
        .role("button")
        .label(label)
        .expanded(expanded)
        .child(text(shown).font(font::MONO).color(ink).truncate().shrink())
        .child(icon(Icon::ChevronDown, 14.0).color(app.colors.text_faint))
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let text = TextEdit::new(expression.clone());
            state(app).editing = Some(Editing { row: owner.clone(), text });
            open(app, tx, POPOVER);
        })
}

fn trigger_key(id: &str) -> String {
    format!("when-{id}")
}

pub fn build(app: &App) {
    let Some(editing) = &app.get::<Keybindings>().editing else { return };
    Popover::new(POPOVER)
        .label(t(app, "When expression", &[]))
        .padding(12.0)
        .width(440.0)
        .build_beside(app, &trigger_key(&editing.row), || panel(app, editing));
}

/// Writes the condition into the row and the text field.
fn set(app: &mut App, tx: &mut Tx, when: Option<When>) {
    let keybindings = state(app);
    let Some(editing) = &mut keybindings.editing else { return };
    editing.text = TextEdit::new(super::rows::clause(when.as_ref()));
    let row = editing.row.clone();
    keybindings.draft(&row).when = when;
    tx.animated();
}

fn typed(app: &mut App, _: &mut Tx) {
    let keybindings = state(app);
    let Some(editing) = &keybindings.editing else { return };
    let (row, parsed) = (editing.row.clone(), editing.parsed());
    if let Ok(when) = parsed {
        keybindings.draft(&row).when = when;
    }
}

fn condition() -> When {
    When::Identifier { name: CORE[0].into() }
}

fn not(node: When) -> When {
    When::Not { node: node.into() }
}

fn join(all: bool, left: When, right: When) -> When {
    let (left, right) = (left.into(), right.into());
    if all { When::And { left, right } } else { When::Or { left, right } }
}

fn group(all: bool) -> When {
    join(all, condition(), not(condition()))
}

/// The parts of a run of the same operator, however it was nested.
fn flat<'a>(node: &'a When, all: bool, into: &mut Vec<&'a When>) {
    match node {
        When::And { left, right } if all => {
            flat(left, all, into);
            flat(right, all, into);
        }
        When::Or { left, right } if !all => {
            flat(left, all, into);
            flat(right, all, into);
        }
        node => into.push(node),
    }
}

fn joined(parts: impl IntoIterator<Item = When>, all: bool) -> When {
    let parts = parts.into_iter();
    parts.reduce(|left, right| join(all, left, right)).unwrap_or_else(condition)
}

fn names<'a>(node: &'a When, into: &mut BTreeSet<&'a str>) {
    match node {
        When::Identifier { name } => {
            into.insert(name);
        }
        When::Not { node } => names(node, into),
        When::And { left, right } | When::Or { left, right } => {
            names(left, into);
            names(right, into);
        }
    }
}

fn is_known(name: &str) -> bool {
    CORE.contains(&name) || from_defaults().contains(name)
}

fn from_defaults() -> BTreeSet<String> {
    let defaults = keys::defaults();
    let mut found = BTreeSet::new();
    for when in defaults.iter().filter_map(|binding| binding.when.as_ref()) {
        names(when, &mut found);
    }
    found.into_iter().filter(|name| !CORE.contains(name)).map(str::to_owned).collect()
}

fn unknown_mark(app: &App, names: &[&str]) -> Option<El> {
    let title = match names {
        [] => return None,
        [name] => t(app, "Unknown condition: {condition}", &[("condition", name)]),
        names => t(app, "Unknown conditions: {conditions}", &[("conditions", &names.join(", "))]),
    };
    let why = t(
        app,
        "T3 Code does not recognize this condition yet. It can still be saved, but it may not \
         match unless the runtime provides it.",
        &[],
    );
    let mark = icon(Icon::TriangleAlert, 14.0).color(app.colors.attention);
    Some(row().label(title.clone()).help(format!("{title}. {why}")).child(mark))
}

fn add_buttons(
    app: &App,
    key: &str,
    disabled: bool,
    add: impl Fn(When) -> When + Clone + 'static,
    nested_all: bool,
) -> El {
    let button = |name: &str, label: String| {
        Button::new(label)
            .key(format!("{key}-{name}"))
            .kind(ButtonKind::Outline)
            .size(ButtonSize::Compact)
            .lead(Icon::Plus)
            .disabled(disabled)
    };
    let add_group = add.clone();
    row()
        .gap(6.0)
        .items_center()
        .child(
            button(
                "condition",
                t_in(app, "button, adds a when-clause condition", "Condition", &[]),
            )
            .on_press(move |app, tx| {
                let next = add(condition());
                set(app, tx, Some(next));
            })
            .build(app),
        )
        .child(
            button(
                "group",
                t_in(app, "button, adds a group of when-clause conditions", "Group", &[]),
            )
            .on_press(move |app, tx| {
                let next = add_group(group(nested_all));
                set(app, tx, Some(next));
            })
            .build(app),
        )
}

fn panel(app: &App, editing: &Editing) -> El {
    let c = &app.colors;
    let parsed = editing.parsed();
    let broken = parsed.is_err();
    // While the text is broken the conditions stay as they last read.
    let kept = app.get::<Keybindings>().drafts.get(&editing.row).and_then(|it| it.when.clone());
    let value = parsed.unwrap_or(kept);
    let current = value.clone();
    let add = move |part: When| match current.clone() {
        Some(when) => join(true, when, part),
        None => part,
    };
    let title = t_in(app, "heading for keybinding conditions", "When", &[]);
    let header = row()
        .w_full()
        .items_center()
        .child(text(title).font(font::BODY_MEDIUM).color(c.text).grow(1.0))
        .child(add_buttons(app, "when-root", broken, add, false));
    let mut unknown = BTreeSet::new();
    if let Some(when) = value.as_ref().filter(|_| !broken) {
        names(when, &mut unknown);
    }
    let unknown: Vec<_> = unknown.into_iter().filter(|name| !is_known(name)).collect();
    let mut field = input(&editing.text, t(app, "When expression", &[]), FieldSize::Compact)
        .placeholder(t(app, "Always", &[]))
        .on_edit_opt(|app: &mut App| state(app).editing.as_mut().map(|it| &mut it.text))
        .on_change(typed)
        .on_submit(|app: &mut App, tx: &mut Tx| close(app, tx, POPOVER))
        .text_style(font::MONO)
        .invalid(broken);
    if let Some(mark) = unknown_mark(app, &unknown) {
        field = field.trailing(mark);
    }
    let problem = broken.then(|| {
        let line = t(app, "Use variables with !, &&, ||, and parentheses.", &[]);
        crate::common::marked(Icon::CircleX, c.error, crate::common::problem(app, line))
    });
    let tree = value.as_ref().map(|when| {
        let put: Put = Rc::new(|when| when);
        let remove: Remove = Rc::new(|| None);
        let tree = node(app, when, "when-0", 0, put, Some(remove));
        let fix = broken.then(|| {
            let line = t(app, "Fix the expression above to continue editing visually.", &[]);
            crate::common::muted(app, line)
        });
        col().w_full().gap(8.0).children(fix).child(tree.disabled(broken).opacity(if broken {
            0.4
        } else {
            1.0
        }))
    });
    col()
        .w_full()
        .gap(10.0)
        .child(header)
        .child(field.build(&app.kit).key("when-text"))
        .children(problem)
        .children(tree)
}

/// Puts a changed part back into the whole condition.
type Put = Rc<dyn Fn(When) -> When>;
/// The whole condition without the part.
type Remove = Rc<dyn Fn() -> Option<When>>;

fn remove_button(app: &App, key: &str, label: String, remove: Remove) -> El {
    Button::icon(Icon::Minus, label)
        .key(format!("{key}-remove"))
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Compact)
        .on_press(move |app, tx| {
            let next = remove();
            set(app, tx, next);
        })
        .build(app)
}

fn not_button(app: &App, key: &str, label: String, on: bool, next: When, put: &Put) -> El {
    let put = put.clone();
    Button::new(t_in(app, "logical negation toggle", "Not", &[]))
        .key(format!("{key}-not"))
        .kind(if on { ButtonKind::Secondary } else { ButtonKind::Outline })
        .size(ButtonSize::Compact)
        .pressed(on)
        .tooltip(label)
        .on_press(move |app, tx| {
            let next = put(next.clone());
            set(app, tx, Some(next));
        })
        .build(app)
}

fn frame(app: &App, key: &str) -> El {
    col()
        .key(key.to_owned())
        .w_full()
        .gap(8.0)
        .padding(8.0)
        .radius(8.0)
        .border(1.0, app.colors.hairline)
}

fn nested(app: &App, content: El) -> El {
    row()
        .w_full()
        .gap(9.0)
        .pl(6.0)
        .child(el().w(1.0).self_stretch().fill(app.colors.hairline))
        .child(content.grow(1.0).shrink().min_w(0.0))
}

fn node(app: &App, when: &When, key: &str, depth: usize, put: Put, remove: Option<Remove>) -> El {
    let single = match when {
        When::Identifier { name } => Some((name, false)),
        When::Not { node } => match &**node {
            When::Identifier { name } => Some((name, true)),
            _ => None,
        },
        _ => None,
    };
    let removal = remove.map(|remove| {
        let label = match (depth, single) {
            (0, _) => "Clear all conditions",
            (_, Some(_)) => "Remove condition",
            _ => "Remove group and its conditions",
        };
        remove_button(app, key, t(app, label, &[]), remove)
    });
    if let Some((name, negated)) = single {
        return one(app, name, negated, key, put, removal);
    }
    if let When::Not { node: inner } = when {
        let label = t(app, "Negate group", &[]);
        let toggle = not_button(app, key, label, true, (**inner).clone(), &put);
        let inside: Put = Rc::new(move |when| put(not(when)));
        let bar = row().w_full().items_center().child(toggle).child(el().grow(1.0));
        return frame(app, key)
            .child(bar.children(removal))
            .child(nested(app, node(app, inner, &format!("{key}-0"), depth + 1, inside, None)));
    }
    let all = !matches!(when, When::Or { .. });
    let mut parts = Vec::new();
    flat(when, all, &mut parts);
    let parts: Rc<[When]> = parts.into_iter().cloned().collect();
    let words = |all: bool| {
        t_in(app, "logical operator in a when clause", if all { "and" } else { "or" }, &[])
    };
    let operator = {
        let (parts, put) = (parts.clone(), put.clone());
        Select::new(format!("{key}-operator"), t(app, "Operator", &[]))
            .size(FieldSize::Compact)
            .width(80.0)
            .option("and", words(true))
            .option("or", words(false))
            .current(if all { "and" } else { "or" })
            .on_change(move |app, chosen, tx| {
                let next = put(joined(parts.iter().cloned(), chosen == "and"));
                set(app, tx, Some(next));
            })
            .build(app)
    };
    let add = {
        let (parts, put) = (parts.clone(), put.clone());
        move |part: When| put(joined(parts.iter().cloned().chain([part]), all))
    };
    let bar = row()
        .w_full()
        .gap(6.0)
        .items_center()
        .child(operator)
        .child(add_buttons(app, key, false, add, !all))
        .child(el().grow(1.0))
        .children(removal);
    let mut list = col().w_full().gap(8.0);
    for (index, part) in parts.iter().enumerate() {
        let replace: Put = {
            let (parts, put) = (parts.clone(), put.clone());
            Rc::new(move |next| {
                let swap = |(at, part): (usize, &When)| {
                    if at == index { next.clone() } else { part.clone() }
                };
                put(joined(parts.iter().enumerate().map(swap), all))
            })
        };
        let without: Remove = {
            let (parts, put) = (parts.clone(), put.clone());
            Rc::new(move || {
                let rest = parts.iter().enumerate().filter(|(at, _)| *at != index);
                Some(put(joined(rest.map(|(_, part)| part.clone()), all)))
            })
        };
        let key = format!("{key}-{index}");
        list = list.child(node(app, part, &key, depth + 1, replace, Some(without)));
    }
    frame(app, key).child(bar).child(nested(app, list))
}

fn one(app: &App, name: &str, negated: bool, key: &str, put: Put, removal: Option<El>) -> El {
    let with = |name: &str, negated: bool| {
        let plain = When::Identifier { name: name.to_owned() };
        if negated { not(plain) } else { plain }
    };
    let label = t(app, "Negate {condition}", &[("condition", name)]);
    let toggle = not_button(app, key, label, negated, with(name, !negated), &put);
    let mut select = Select::new(format!("{key}-name"), t(app, "Condition", &[]))
        .size(FieldSize::Compact)
        .fill_width()
        .current(name);
    if !is_known(name) {
        select = select.option(name, name);
    }
    select = CORE.iter().fold(select, |select, name| select.option(*name, *name));
    let select = from_defaults()
        .into_iter()
        .fold(select, |select, name| select.option(name.clone(), name))
        .on_change(move |app, chosen, tx| {
            let next = put(with(chosen, negated));
            set(app, tx, Some(next));
        })
        .build(app);
    let unknown = (!is_known(name)).then(|| unknown_mark(app, &[name])).flatten();
    row()
        .key(key.to_owned())
        .w_full()
        .gap(8.0)
        .items_center()
        .child(toggle)
        .child(row().grow(1.0).shrink().min_w(0.0).child(select))
        .children(unknown)
        .children(removal)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chain_edits_as_one_group() {
        let when = When::parse("a && b && (c || d)").unwrap();
        let mut parts = Vec::new();
        flat(&when, true, &mut parts);
        assert_eq!(parts.iter().map(|it| it.to_string()).collect::<Vec<_>>(), ["a", "b", "c || d"]);
        let either = joined(parts.into_iter().cloned(), false);
        assert_eq!(When::parse(&either.to_string()).unwrap().to_string(), either.to_string());
        assert_eq!(joined([], true), condition());
    }
}

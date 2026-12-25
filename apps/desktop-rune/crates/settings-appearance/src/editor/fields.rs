//! The editor's colour fields and their picker.

use rune::{Color, Cursor, El, Tx, col, el, row, text};
use rune_kit::headless::ColorPickerLabel;
use rune_kit::{ColorInputState, ColorPicker, Hsv};
use t3_core::{App, motion};
use t3_prefs::{t, t_in};
use t3_ui::{FieldSize, Placement, Popover, Toggle, font, input};

use super::draft::{Family, GROUPS};
use super::{Editor, Open, Picker, change, repaint, state};
use crate::color::Oklch;
use crate::roles::Role;

pub(super) const PICKER: &str = "theme-color-picker";
const PICKER_WIDTH: f32 = 288.0;

/// The picker's typed values. Apart from the editor, as a field can still lose focus after it
/// closed.
#[derive(Default)]
pub(super) struct Inputs(ColorInputState);

pub(super) fn colors(app: &App, open: &Open) -> El {
    let c = &app.colors;
    let advanced = open.draft.colors.advanced;
    let heading = text(t(app, "Colors", &[])).font(font::BODY_MEDIUM).color(c.text);
    let hint = (!advanced).then(|| {
        text(t(app, "Two colors, rest derived", &[])).font(font::SMALL).color(c.text_muted).wrap()
    });
    let filter = advanced.then(|| {
        input(&open.filter, t(app, "Filter colors", &[]), FieldSize::Sm)
            .placeholder(t(app, "Filter colors", &[]))
            .on_edit_opt(|app: &mut App| {
                app.get_mut::<Editor>().0.as_mut().map(|open| &mut open.filter)
            })
            .on_key(|app: &mut App, key: &rune::KeyEvent, _| {
                let clears = key.key == rune::Key::Escape && !state(app).filter.text.is_empty();
                if clears {
                    change(app, |open| open.filter.clear());
                }
                clears
            })
            .build(&app.kit)
            .key("theme-editor-filter")
            .w(0.0)
            .grow(1.0)
    });
    let switch = Toggle::new("theme-editor-advanced", t(app, "Advanced", &[]), advanced).on_change(
        |app, on, tx| {
            change(app, |open| open.draft.set_advanced(on));
            tx.motion(motion::LAYOUT);
            repaint(app, tx, true);
        },
    );
    let header = row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(col().w(0.0).grow(1.0).pt(5.0).gap(2.0).child(heading).children(hint))
        .child(
            row()
                .w(0.0)
                .grow(2.0)
                .min_h(28.0)
                .gap(12.0)
                .items_center()
                .justify_end()
                .children(filter)
                .child(text(t(app, "Advanced", &[])).font(font::SMALL).color(app.colors.text_muted))
                .child(switch.switch(app).label(t(app, "Use advanced theme colors", &[]))),
        );
    let fields = if advanced { groups(app, open) } else { simple(app) };
    col().w_full().gap(12.0).child(header).child(fields)
}

fn simple(app: &App) -> El {
    col().w_full().gap(4.0).child(field(app, Role::Canvas, t(app, "Background", &[]))).child(field(
        app,
        Role::Accent,
        t(app, "Accent", &[]),
    ))
}

fn family_label(app: &App, family: &Family) -> String {
    match family.role {
        Role::Input => t_in(app, "theme color for text fields", "Input", &[]),
        _ => t(app, family.label, &[]),
    }
}

fn groups(app: &App, open: &Open) -> El {
    let query = open.filter.text.trim().to_lowercase();
    let wanted = |family: &&Family| {
        let names = family.roles.iter().map(|role| spaced(role.name()));
        let mut names = names.chain([family_label(app, family).to_lowercase()]);
        query.is_empty() || names.any(|name| name.contains(&query))
    };
    let mut list = col().w_full().gap(20.0);
    let mut found = false;
    for group in &GROUPS {
        let families: Vec<&Family> = group.families.iter().filter(wanted).collect();
        if families.is_empty() {
            continue;
        }
        found = true;
        let title = text(t(app, group.title, &[])).font(font::BODY_MEDIUM).color(app.colors.text);
        let fields =
            families.iter().map(|family| field(app, family.role, family_label(app, family)));
        let fields = col().w_full().gap(4.0).children(fields);
        list = list.child(col().key(group.title).w_full().gap(8.0).child(title).child(fields));
    }
    if found {
        return list;
    }
    text(t(app, "No matches.", &[])).font(font::SMALL).color(app.colors.text_muted)
}

/// `toolbarControlHover` as `toolbar control hover`.
fn spaced(name: &str) -> String {
    name.chars().fold(String::new(), |mut words, letter| {
        if letter.is_ascii_uppercase() {
            words.push(' ');
        }
        words.push(letter.to_ascii_lowercase());
        words
    })
}

fn is_short(hex: &str) -> bool {
    let digits = hex.trim().strip_prefix('#').unwrap_or_default();
    matches!(digits.len(), 3 | 4) && digits.bytes().all(|digit| digit.is_ascii_hexdigit())
}

fn field(app: &App, role: Role, label: String) -> El {
    let open = state(app);
    let c = &app.colors;
    let color = open.draft.palette()[role];
    let says = [("label", label.as_str().into())];
    let hex = &open.hex[&role];
    let code = input(hex, t(app, "{label} hex value", &says), FieldSize::Compact)
        .invalid(Oklch::parse(&hex.text).is_none())
        .on_edit_opt(move |app: &mut App| {
            app.get_mut::<Editor>().0.as_mut().and_then(|open| open.hex.get_mut(&role))
        })
        .on_change(move |app: &mut App, tx: &mut Tx| {
            let Editor(Some(open)) = app.get::<Editor>() else {
                return;
            };
            // A short code is usually a longer one being deleted, so it waits for the blur.
            let typed = Oklch::parse(&open.hex[&role].text);
            if let Some(color) = typed.filter(|_| !is_short(&open.hex[&role].text)) {
                set(app, tx, role, color);
            }
        })
        .on_blur(move |app: &mut App, tx: &mut Tx| {
            let Editor(Some(open)) = &mut app.get_mut::<Editor>() else {
                return;
            };
            let edit = open.hex.get_mut(&role).expect("every field has one");
            let typed = Oklch::parse(&edit.text).filter(|_| is_short(&edit.text));
            let color = typed.unwrap_or(open.draft.palette()[role]);
            edit.replace_text(color.hex());
            if typed.is_some() {
                set(app, tx, role, color);
            }
        })
        .build(&app.kit)
        .key(format!("theme-hex-{}", role.name()))
        .font(font::MONO)
        .w(112.0);
    let anchor = format!("theme-swatch-{}", role.name());
    if open.picker.as_ref().is_some_and(|picker| picker.role == role) {
        Popover::new(PICKER)
            .label(label.clone())
            .placement(Placement::BottomEnd)
            .padding(0.0)
            .width(PICKER_WIDTH)
            .build_beside(app, &anchor, || picker(app));
    }
    let choose = t(app, "Choose {label} color", &says);
    let name = label.clone();
    let swatch = el()
        .key(anchor)
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(color.paint())
        .border(1.0, c.text.alpha(0.3))
        .cursor(Cursor::Pointer)
        .role("button")
        .label(choose.clone())
        .help(choose)
        .focusable(true)
        .press_on_return()
        .hover_scale(1.05)
        .focus_ring(2.0, 2.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| pick(app, tx, role, &name));
    row()
        .key(format!("theme-color-{}", role.name()))
        .w_full()
        .min_h(44.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .child(text(label).font(font::BODY).color(c.text_muted).truncate().w(0.0).grow(1.0))
        .child(swatch)
        .child(code)
}

fn set(app: &mut App, tx: &mut Tx, role: Role, color: Oklch) {
    change(app, |open| open.draft.set_color(role, color));
    repaint(app, tx, false);
}

fn pick(app: &mut App, tx: &mut Tx, role: Role, label: &str) {
    let hsv = Hsv::from_color(state(app).draft.palette()[role].paint());
    app.get_mut::<Inputs>().0.sync(hsv);
    change(app, |open| {
        open.picker =
            Some(Picker { role, label: label.to_owned(), hsv, before: open.draft.colors.clone() });
    });
    t3_ui::open(app, tx, PICKER);
}

/// Takes the colour from the picker and keeps the transparency the picker cannot show.
fn picked(app: &mut App, tx: &mut Tx, hsv: Hsv) {
    let Editor(Some(open)) = app.get_mut::<Editor>() else {
        return;
    };
    let Some(picker) = &mut open.picker else {
        return;
    };
    picker.hsv = hsv;
    let role = picker.role;
    let Some(color) = Oklch::parse(&hsv.hex()) else {
        return;
    };
    let alpha = open.draft.palette()[role].alpha;
    set(app, tx, role, Oklch { alpha, ..color });
}

fn cancel(app: &mut App, tx: &mut Tx) {
    change(app, |open| {
        if let Some(picker) = &open.picker {
            open.draft.colors = picker.before.clone();
        }
    });
    repaint(app, tx, true);
    t3_ui::close(app, tx, PICKER);
}

fn picker(app: &App) -> El {
    let c = &app.colors;
    let Some(picker) = &state(app).picker else {
        return el();
    };
    let title = col()
        .w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(text(picker.label.clone()).font(font::SMALL_MEDIUM).color(c.text).truncate())
        .child(text(t(app, "Choose a color", &[])).font(font::TINY).color(c.text_muted));
    let color: Color = picker.hsv.to_color();
    let header = row()
        .w_full()
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], c.hairline)
        .child(title)
        .child(el().size(28.0, 28.0).radius(14.0).fill(color).border(1.0, c.border));
    let hue = t(app, "{label} hue", &[("label", picker.label.as_str().into())]);
    let plane = ColorPicker::new(picker.hsv)
        .labels(move |label| matches!(label, ColorPickerLabel::Hue).then(|| hue.clone()))
        .size(PICKER_WIDTH - 24.0, 150.0)
        .on_change(|app: &mut App, hsv, tx| picked(app, tx, hsv))
        .inputs(&app.get::<Inputs>().0, |app: &mut App| &mut app.get_mut::<Inputs>().0)
        .build(&app.kit);
    col().w_full().on_escape(cancel).child(header).child(el().w_full().padding(12.0).child(plane))
}

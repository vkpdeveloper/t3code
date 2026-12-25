//! "Delete after so many days": off, or a number of days.

use std::collections::HashSet;
use std::rc::Rc;

use rune::{El, Tx, row, text};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_ui::{Toggle, font};

use super::Pages;
use super::controls::{Number, focus_number, take_number};

const LONGEST: f64 = 3650.0;
const FIRST: f64 = 8.0;

/// Rules switched on but not saved yet. Saving an age can start a clean-up at once, so turning
/// one on only opens its number, and the age is saved when the person confirms it.
#[derive(Default)]
pub struct Opening(HashSet<String>);

pub fn retention(
    app: &App,
    key: &str,
    label: &str,
    value: Option<f64>,
    minimum: f64,
    change: impl Fn(&mut App, Option<f64>, &mut Tx) + 'static,
) -> El {
    let c = &app.colors;
    let opening = value.is_none() && app.get::<Opening>().0.contains(key);
    let change = Rc::new(change);
    let on = value.is_some() || opening;
    let number = on.then(|| {
        let days = value.unwrap_or(FIRST);
        let (owner, save) = (key.to_owned(), change.clone());
        let closing = key.to_owned();
        let shown = app.get::<Pages>().drafts.typed(&format!("{key}-days"));
        let count = shown.and_then(|typed| typed.trim().parse().ok()).unwrap_or(days as i64);
        Number {
            key: format!("{key}-days"),
            label: t(app, "{label} in days", &[("label", label.into())]),
            value: days,
            min: minimum,
            max: LONGEST,
            step: 1.0,
            unit: Some(t(
                app,
                "{count, plural, one {day} other {days}}",
                &[("count", count.into())],
            )),
            owned: true,
            change: Rc::new(move |app, days, tx| {
                app.get_mut::<Opening>().0.remove(&owner);
                save(app, Some(days), tx);
            }),
            cancel: opening.then(|| {
                Rc::new(move |app: &mut App, _: &mut Tx| {
                    app.get_mut::<Opening>().0.remove(&closing);
                }) as Rc<dyn Fn(&mut App, &mut Tx)>
            }),
        }
        .build(app)
    });
    let off = (!on).then(|| {
        text(t_in(app, "setting state", "Off", &[])).font(font::SMALL).color(c.text_muted)
    });
    let leave = change.clone();
    let owner = key.to_owned();
    let switch = Toggle::new(format!("{key}-switch"), label, on)
        .hide_label()
        .on_change(move |app, on, tx| {
            app.get_mut::<Pages>().drafts.take(&format!("{owner}-days"));
            let opening = &mut app.get_mut::<Opening>().0;
            if on {
                opening.insert(owner.clone());
                focus_number(tx, &format!("{owner}-days"));
            } else if !opening.remove(&owner) {
                change(app, None, tx);
            }
        })
        .switch(app);
    let (owner, days_key) = (key.to_owned(), format!("{key}-days"));
    row()
        .key(format!("{key}-retention"))
        .gap(8.0)
        .items_center()
        .children(number)
        .children(off)
        .child(switch)
        .on_focus_within_change(move |app: &mut App, inside: bool, tx: &mut Tx| {
            if inside {
                return;
            }
            app.get_mut::<Opening>().0.remove(&owner);
            let typed = take_number(app, &days_key, minimum, LONGEST);
            if let Some(days) = typed.filter(|days| Some(*days) != value) {
                leave(app, Some(days), tx);
            }
        })
}

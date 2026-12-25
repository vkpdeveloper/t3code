//! The themes to pick from, one card each. An imported collection shares one card.

use std::sync::Arc;

use rune::{Cursor, El, GridTrack, Tx, col, el, row, text};
use t3_core::{App, motion};
use t3_prefs::t;
use t3_ui::{Button, ButtonSize, Icon, Toast, card, choose_save_path, font, icon, toast};

use crate::editor::{self, Session};
use crate::page::Page;
use crate::theme::{self, Appearance, Theme};
use crate::{library, preview, removal};

const CARD_MIN: f32 = 256.0;
const GAP: f32 = 8.0;

pub(crate) fn grid(app: &App, width: f32) -> El {
    let columns = (((width + GAP) / (CARD_MIN + GAP)) as usize).max(1);
    let shipped = std::iter::once(theme::stock_theme()).chain(theme::built_in());
    let shipped = shipped.chain(library::published(app)).map(|theme| single(app, theme, false));
    let custom = collections(library::custom(app)).into_iter().map(|themes| match &themes[..] {
        [theme] => single(app, theme, true),
        themes => collection(app, themes),
    });
    let cards: Vec<El> = shipped.chain(custom).collect();
    el().w_full()
        .grid_columns(&vec![GridTrack::new(0.0, 1.0); columns.min(cards.len())])
        .gap(GAP)
        .children(cards)
}

/// Themes with those of one collection together, where its first one is.
fn collections(themes: &[Arc<Theme>]) -> Vec<Vec<Arc<Theme>>> {
    let mut groups: Vec<Vec<Arc<Theme>>> = Vec::new();
    for theme in themes {
        let same = |group: &&mut Vec<Arc<Theme>>| {
            theme.collection.is_some()
                && group[0].collection.as_ref().map(|c| &c.id)
                    == theme.collection.as_ref().map(|c| &c.id)
        };
        match groups.iter_mut().find(same) {
            Some(group) => group.push(theme.clone()),
            None => groups.push(vec![theme.clone()]),
        }
    }
    groups
}

/// The id to store: T3 Code is stored as no theme.
fn stored_id(theme: &Theme) -> Option<&str> {
    (theme.id != theme::STOCK).then_some(theme.id.as_str())
}

fn is_picked(app: &App, theme: &Theme, appearance: Appearance) -> bool {
    library::owner(app, appearance).as_deref() == stored_id(theme)
}

fn pick(app: &mut App, tx: &mut Tx, theme: &Theme, appearance: Appearance) {
    library::set_half(app, tx, appearance, stored_id(theme));
}

fn pick_whole(app: &mut App, tx: &mut Tx, theme: &Theme) {
    if theme.id == theme::STOCK {
        library::set_theme(app, tx, None);
    } else {
        library::use_theme(app, tx, theme);
    }
}

fn single(app: &App, theme: &Arc<Theme>, custom: bool) -> El {
    let c = &app.colors;
    let shown = |appearance: &Appearance| theme.colors_for(*appearance).is_some();
    let circles = Appearance::BOTH.into_iter().filter(shown).map(|appearance| {
        let picked = is_picked(app, theme, appearance);
        let (own, label) = (theme.clone(), theme.label.as_str());
        let (says, tip) = match appearance {
            Appearance::Light => ("Use {label} light mode", "Use for light mode only"),
            Appearance::Dark => ("Use {label} dark mode", "Use for dark mode only"),
        };
        let colors = theme.colors_for(appearance).expect("only shown appearances are drawn");
        el().key(format!("theme-{}-{}", theme.id, appearance.name()))
            .size(68.0, 68.0)
            .center()
            .radius(34.0)
            .role("button")
            .label(t(app, says, &[("label", label.into())]))
            .checked(picked)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .focus_ring(2.0, -5.0, c.text.alpha(0.6))
            .hover_scale(if picked { 1.0 } else { 1.05 })
            .help(t(app, tip, &[]))
            .child(preview::circle(colors, appearance, 56.0))
            .children(picked.then(|| ring(app, 68.0)))
            .children(picked.then(|| badge(app, appearance, 20.0, 2.0)))
            .on_press(move |app: &mut App, tx: &mut Tx| pick(app, tx, &own, appearance))
    });
    let circles = row().w_full().h(80.0).pt(12.0).gap(10.0).center().children(circles);
    let tip = match theme.only_appearance() {
        None => "Use for both light and dark",
        Some(Appearance::Light) => "Use for light mode only",
        Some(Appearance::Dark) => "Use for dark mode only",
    };
    let own = theme.clone();
    let picked = theme.label.clone();
    let says = t(app, "Use {label} theme", &[("label", picked.as_str().into())]);
    frame(app, &theme.id, circles, &theme.label, says, tip, actions(app, theme, custom, None))
        .on_press(move |app: &mut App, tx: &mut Tx| pick_whole(app, tx, &own))
}

#[allow(clippy::too_many_arguments)]
fn frame(app: &App, id: &str, top: El, name: &str, says: String, tip: &str, actions: El) -> El {
    let c = &app.colors;
    let foot = row()
        .w_full()
        .px(12.0)
        .pt(8.0)
        .pb(12.0)
        .gap(8.0)
        .items_center()
        .child(text(name).font(font::ROW_MEDIUM).color(c.text).truncate().shrink())
        .child(el().grow(1.0))
        .child(actions);
    card(app)
        .key(format!("theme-card-{id}"))
        .hover(c.row_hover)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(says)
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, -1.5, c.focus)
        .help(t(app, tip, &[]))
        .child(top)
        .child(el().grow(1.0))
        .child(foot)
}

fn ring(app: &App, size: f32) -> El {
    el().absolute(0.0, 0.0)
        .size(size, size)
        .radius(size / 2.0)
        .border(2.0, app.colors.focus)
        .transition(t3_ui::motion::pop())
}

fn badge(app: &App, appearance: Appearance, size: f32, inset: f32) -> El {
    let c = &app.colors;
    let mark = if appearance.is_dark() { Icon::Moon } else { Icon::Sun };
    el().pin(None, None, Some(inset), Some(inset))
        .size(size, size)
        .radius(size / 2.0)
        .center()
        .fill(c.canvas)
        .border(1.0, c.border)
        .transition(t3_ui::motion::pop())
        .child(icon(mark, size * 0.6).color(c.text))
}

fn actions(app: &App, theme: &Arc<Theme>, custom: bool, others: Option<&[Arc<Theme>]>) -> El {
    let label = || [("label", theme.label.as_str().into())];
    let button = |mark: Icon, says: &str, tip: &str, name: &str| {
        Button::icon(mark, t(app, says, &label()))
            .key(format!("theme-{name}-{}", theme.id))
            .size(ButtonSize::Xs)
            .tooltip(t(app, tip, &[]))
    };
    let own = theme.clone();
    let duplicate = button(Icon::Copy, "Duplicate {label}", "Duplicate theme", "duplicate")
        .on_press(move |app, tx| {
            let name = t(app, "{label} copy", &[("label", own.label.as_str().into())]);
            let seed = stored_id(&own).map(str::to_owned);
            editor::open(app, tx, Session { seed, name: Some(name), ..Session::default() });
        });
    let buttons = row().gap(4.0).child(duplicate.build(app));
    if !custom {
        return buttons;
    }
    let own = theme.clone();
    let edit =
        button(Icon::PenLine, "Edit {label}", "Edit theme", "edit").on_press(move |app, tx| {
            let editing = Some(own.id.clone());
            editor::open(app, tx, Session { editing, ..Session::default() });
        });
    let own = theme.clone();
    let export = button(Icon::Upload, "Export {label}", "Export theme file", "export")
        .on_press(move |app, tx| export(app, tx, &own));
    let (says, tip) = match others.and_then(|themes| themes[0].collection.as_ref()) {
        Some(collection) => {
            let label = [("collectionLabel", collection.label.as_str().into())];
            (t(app, "Remove themes from {collectionLabel}", &label), "Remove themes")
        }
        None => (t(app, "Remove {label}", &label()), "Remove theme"),
    };
    let remove = Button::icon(Icon::Trash2, says)
        .key(format!("theme-remove-{}", theme.id))
        .size(ButtonSize::Xs)
        .tooltip(t(app, tip, &[]));
    let group = others.map_or_else(|| vec![theme.clone()], <[_]>::to_vec);
    let remove = remove
        .kind(t3_ui::ButtonKind::GhostDanger)
        .on_press(move |app, tx| removal::ask(app, tx, group.clone()));
    buttons.child(edit.build(app)).child(export.build(app)).child(remove.build(app))
}

fn export(app: &mut App, tx: &mut Tx, theme: &Arc<Theme>) {
    let title = t(app, "Export theme file", &[]);
    let file = theme.to_file();
    choose_save_path(tx, &title, &format!("{}.json", theme.id), move |app, path, _| {
        crate::in_background(
            app,
            move || std::fs::write(path, file),
            |app, tx, written| {
                if let Err(error) = written {
                    let title = t(app, "Could not save the file", &[]);
                    toast(app, tx, Toast::error(title).description(error.to_string()));
                }
            },
        );
    });
}

/// Names of a collection's variants without the words they all start with.
fn variant_labels(themes: &[Arc<Theme>]) -> Vec<String> {
    let words: Vec<Vec<&str>> =
        themes.iter().map(|theme| theme.label.split_whitespace().collect()).collect();
    let first = &words[0];
    let same = |at: usize| {
        words.iter().all(|other| {
            other.get(at).is_some_and(|word| word.to_lowercase() == first[at].to_lowercase())
        })
    };
    let shared = (0..first.len()).find(|at| !same(*at)).unwrap_or(first.len().saturating_sub(1));
    let short = |(theme, words): (&Arc<Theme>, &Vec<&str>)| {
        let short = words.get(shared..).unwrap_or_default().join(" ");
        if short.is_empty() { theme.label.clone() } else { short }
    };
    themes.iter().zip(&words).map(short).collect()
}

fn collection(app: &App, themes: &[Arc<Theme>]) -> El {
    let owner = themes[0].collection.as_ref().expect("grouped by their collection");
    let labels = variant_labels(themes);
    let page = app.get::<Page>();
    let in_use = || {
        let used = |theme: &Arc<Theme>| {
            Appearance::BOTH.iter().any(|appearance| is_picked(app, theme, *appearance))
        };
        themes.iter().position(used)
    };
    let picked = page.variants.get(&owner.id).copied().or_else(in_use).unwrap_or_default();
    let theme = &themes[picked.min(themes.len() - 1)];
    let mut top = el().w_full().h(84.0);
    for appearance in Appearance::BOTH {
        top = top.children(variants(app, &owner.id, themes, &labels, appearance));
    }
    let id = owner.id.clone();
    top = top.key(format!("theme-fan-{id}")).on_hover_change(move |app: &mut App, over, tx| {
        let fan = &mut app.get_mut::<Page>().fan;
        if !over && fan.as_ref().is_some_and(|(open, _)| *open == id) {
            *fan = None;
            tx.motion(motion::LAYOUT);
        }
    });
    let says =
        [("collection", owner.label.as_str().into()), ("label", theme.label.as_str().into())];
    let says = t(app, "Use {collection}, {label} variant", &says);
    let tip = "Use the first variants for light and dark";
    let (id, all) = (owner.id.clone(), themes.to_vec());
    let actions = actions(app, theme, true, Some(themes));
    frame(app, &owner.id, top, &owner.label, says, tip, actions).on_press(
        move |app: &mut App, tx: &mut Tx| {
            for appearance in Appearance::BOTH {
                let first = all.iter().find(|theme| theme.colors_for(appearance).is_some());
                if let Some(first) = first {
                    pick(app, tx, first, appearance);
                }
            }
            app.get_mut::<Page>().variants.insert(id.clone(), 0);
        },
    )
}

/// The variant in use for one appearance. The others fan out from it under the pointer.
fn variants(
    app: &App,
    id: &str,
    themes: &[Arc<Theme>],
    labels: &[String],
    appearance: Appearance,
) -> Option<El> {
    let c = &app.colors;
    let options: Vec<usize> =
        (0..themes.len()).filter(|at| themes[*at].colors_for(appearance).is_some()).collect();
    let used = options.iter().find(|at| is_picked(app, &themes[**at], appearance));
    let shown = *used.or_else(|| options.first())?;
    let open =
        app.get::<Page>().fan.as_ref().is_some_and(|(open, of)| open == id && *of == appearance);
    let side = if appearance.is_dark() { 52.0 } else { -52.0 };
    let word = if appearance.is_dark() { t(app, "Dark", &[]) } else { t(app, "Light", &[]) };

    let choose = |at: usize| {
        let (theme, id) = (themes[at].clone(), id.to_owned());
        move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Page>().variants.insert(id.clone(), at);
            pick(app, tx, &theme, appearance);
        }
    };
    let fan = |open: &str| {
        let open = open.to_owned();
        move |app: &mut App, over: bool, tx: &mut Tx| {
            if over {
                app.get_mut::<Page>().fan = Some((open.clone(), appearance));
                tx.motion(motion::LAYOUT);
            }
        }
    };
    let round = |key: String, size: f32, says: String| {
        el().key(key)
            .size(size, size)
            .radius(size / 2.0)
            .center()
            .role("button")
            .label(says)
            .focusable(true)
            .press_on_return()
            .focus_ring(2.0, 1.0, c.text.alpha(0.6))
            .cursor(Cursor::Pointer)
    };
    let colors = |at: usize| themes[at].colors_for(appearance).expect("filtered above");
    let picked = used.is_some();
    let says = if appearance.is_dark() {
        "Use dark variant, currently {label}"
    } else {
        "Use light variant, currently {label}"
    };
    let main = round(
        format!("theme-variant-{id}-{}", appearance.name()),
        56.0,
        t(app, says, &[("label", labels[shown].as_str().into())]),
    )
    .checked(picked)
    .help(format!("{word}: {}", labels[shown]))
    .child(preview::circle(colors(shown), appearance, 56.0))
    .children(picked.then(|| ring(app, 56.0)))
    .children(picked.then(|| badge(app, appearance, 16.0, -2.0)))
    .on_hover_change(fan(id))
    .on_press(choose(shown));

    let count = options.len();
    let more = (count > 1).then(|| {
        row()
            .h(14.0)
            .px(4.0)
            .center()
            .radius(7.0)
            .fill(c.raised)
            .child(text(format!("+{}", count - 1)).font(font::MICRO).color(c.text_muted))
    });
    let label = row()
        .max_w(96.0)
        .gap(4.0)
        .items_center()
        .child(
            text(labels[shown].clone()).font(font::TINY_MEDIUM).color(c.text).truncate().shrink(),
        )
        .children(more);

    let small = options.iter().enumerate().filter(|_| count > 1).map(|(place, at)| {
        let along = place as f32 / (count - 1) as f32 - 0.5;
        let spread = 68.0_f32.max(30.0 * (count - 1) as f32).min(100.0);
        let (x, y) = if open { (along * spread, along.abs() * 10.0) } else { (0.0, 28.0) };
        let on = is_picked(app, &themes[*at], appearance);
        let says = match appearance {
            Appearance::Light => "Use {label} for light mode",
            Appearance::Dark => "Use {label} for dark mode",
        };
        let says = t(app, says, &[("label", labels[*at].as_str().into())]);
        let edge = if on { (2.0, c.focus) } else { (1.0, c.border) };
        let option = round(
            format!("theme-option-{}-{}", appearance.name(), themes[*at].id),
            28.0,
            says.clone(),
        )
        .absolute(34.0 + x, y)
        .help(says)
        .checked(on)
        .fill(c.canvas)
        .child(preview::circle(colors(*at), appearance, 24.0))
        .child(el().absolute(0.0, 0.0).size(28.0, 28.0).radius(14.0).border(edge.0, edge.1))
        .scale(if open { 1.0 } else { 0.55 })
        .opacity(if open { 1.0 } else { 0.0 })
        .on_press(choose(*at));
        if open { option } else { option.inert().a11y_hidden() }
    });
    Some(
        col()
            .key(format!("theme-side-{id}-{}", appearance.name()))
            .absolute_frac(0.5, 0.0)
            .w(96.0)
            .offset(side - 48.0, 0.0)
            .pt(8.0)
            .gap(6.0)
            .items_center()
            .child(main)
            .child(label)
            .children(small),
    )
}

pub(crate) fn mode_word(app: &App, mode: library::Mode) -> String {
    match mode {
        library::Mode::System => t(app, "System", &[]),
        library::Mode::Light => t(app, "Light", &[]),
        library::Mode::Dark => t(app, "Dark", &[]),
    }
}

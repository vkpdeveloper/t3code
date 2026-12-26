use rune::{El, row};
use t3_core::App;
use t3_prefs::{t, t_in};
use t3_settings_appearance::{
    library::{self, Mode},
    theme::{self, Appearance, Theme},
    theme_circle,
};
use t3_ui::Icon;

use crate::item::{Group, Item, Lead};

fn current(app: &App) -> String {
    t_in(app, "the theme or mode in use now", "Current", &[])
}

pub fn themes(app: &App) -> Group {
    let selected = library::owner(app, library::appearance(app));
    let choices = std::iter::once(theme::stock_theme())
        .chain(theme::built_in())
        .chain(library::custom(app))
        .chain(library::published(app));
    let items = choices
        .map(|theme| {
            let choice = theme.clone();
            let mut item = Item::new(
                format!("theme:{}", theme.id),
                &theme.label,
                Lead::Icon(Icon::Palette),
                move |app, tx| library::use_theme(app, tx, &choice),
            )
            .terms(&["theme", "appearance"]);
            item.note = theme.only_appearance().map(|mode| {
                let source = if mode.is_dark() { "For dark mode" } else { "For light mode" };
                t(app, source, &[])
            });
            item.theme = Some(theme.clone());
            item.trail =
                (selected.as_deref().unwrap_or(theme::STOCK) == theme.id).then(|| current(app));
            item
        })
        .collect();
    Group::new("themes", t(app, "Change theme", &[]), items)
}

pub fn swatches(theme: &Theme) -> El {
    row().gap(4.0).children(
        Appearance::BOTH.into_iter().filter_map(|mode| {
            theme.colors_for(mode).map(|colors| theme_circle(colors, mode, 12.0))
        }),
    )
}

pub fn appearance(app: &App) -> Group {
    let items = [
        (Mode::System, "System", Icon::Monitor),
        (Mode::Light, "Light", Icon::Sun),
        (Mode::Dark, "Dark", Icon::Moon),
    ]
    .into_iter()
    .map(|(mode, label, icon)| {
        let mut item = Item::new(
            format!("appearance:{label}"),
            t(app, label, &[]),
            Lead::Icon(icon),
            move |app, tx| library::set_mode(app, tx, mode),
        )
        .terms(&[label, "appearance", "mode"]);
        item.trail = (library::mode(app) == mode).then(|| current(app));
        item
    })
    .collect();
    Group::new("appearance", t(app, "Change appearance", &[]), items)
}

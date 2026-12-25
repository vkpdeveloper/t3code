//! The "Interface" section: contrast, widths, what threads show, and the settings folded away
//! under Advanced.

use rune::{Cursor, El, Spring, Tx, col, el, row, text};
use rune_kit::Slider;
use t3_core::App;
use t3_prefs::client::{
    self, ChatWidth, ClientSettings, EffortDisplay, EnvironmentIdentification, HtmlPreviewWidth,
};
use t3_prefs::{server, t, t_in};
use t3_ui::{
    Select, SelectOption, SettingsRow, SettingsSection, Toggle, disclosure_chevron, font, motion,
    separator,
};

use crate::page::Page;
use crate::{details, row_layout};

pub(crate) const SELECT_WIDTH: f32 = 200.0;

/// A setting's row, with a reset while it is not at its default.
pub(crate) fn setting(
    app: &App,
    id: &str,
    title: &str,
    about: &str,
    changed: bool,
    reset: impl Fn(&mut ClientSettings, &ClientSettings) + 'static,
) -> SettingsRow {
    let row = SettingsRow::new(id, t(app, title, &[])).description(t(app, about, &[]));
    if !changed {
        return row;
    }
    row.on_reset(move |app, tx| {
        client::update(app, tx, |settings| reset(settings, &ClientSettings::default()));
    })
}

pub(crate) fn switch(
    app: &App,
    id: &str,
    label: &str,
    on: bool,
    set: impl Fn(&mut ClientSettings, bool) + 'static,
) -> El {
    Toggle::new(format!("{id}-switch"), t(app, label, &[]), on)
        .on_change(move |app, on, tx| client::update(app, tx, |settings| set(settings, on)))
        .switch(app)
}

/// A choice whose menu can say more than the closed field, such as which one is the default.
fn choice<T: Copy + PartialEq + 'static>(
    app: &App,
    id: &str,
    label: &str,
    options: Vec<(T, String)>,
    current: T,
    set: impl Fn(&mut ClientSettings, T) + 'static,
) -> El {
    let mut select = Select::new(format!("{id}-select"), t(app, label, &[])).width(SELECT_WIDTH);
    for (at, (value, name)) in options.iter().enumerate() {
        select = select.item(SelectOption::new(at.to_string(), name));
        if *value == current {
            select = select.current(at.to_string());
        }
    }
    select
        .on_change(move |app, at, tx| {
            if let Some((value, _)) = at.parse::<usize>().ok().and_then(|at| options.get(at)) {
                client::update(app, tx, |settings| set(settings, *value));
            }
        })
        .build(app)
}

/// A slider with its value beside it.
#[allow(clippy::too_many_arguments)]
fn measure(
    app: &App,
    key: &str,
    label: &str,
    value: u32,
    shown: String,
    chip: f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    set: impl Fn(&mut ClientSettings, u32) + 'static,
) -> El {
    let c = &app.colors;
    let number = row()
        .min_w(chip)
        .h(24.0)
        .px(8.0)
        .items_center()
        .justify_center()
        .radius(6.0)
        .fill(c.raised)
        .child(text(shown.clone()).font(font::MONO).color(c.text));
    let slide = Slider::new(key, value as f32)
        .label(t(app, label, &[]))
        .hide_label()
        .value_text(shown)
        .range(range)
        .step(step)
        .fill()
        .on_change_tx(move |app: &mut App, value: f32, _: bool, tx: &mut Tx| {
            client::update(app, tx, |settings| set(settings, value.round() as u32));
        })
        .build(&app.kit);
    row().w_full().gap(12.0).items_center().child(number).child(el().w(0.0).grow(1.0).child(slide))
}

/// Settings few people change, folded away. They open by themselves when search leads to one.
pub(crate) fn fold(app: &App, key: &'static str, ids: &[&str], rows: Vec<El>) -> El {
    let c = &app.colors;
    let open = app.get::<Page>().unfolded.contains(key)
        || ids.iter().any(|id| t3_settings_general::is_wanted(app, id));
    let label = t(app, "Advanced", &[]);
    let header = row()
        .key(format!("{key}-advanced"))
        .w_full()
        .h(40.0)
        .px(16.0)
        .gap(6.0)
        .items_center()
        .radius(10.0)
        .role("button")
        .label(label.clone())
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .hover_fill(c.row_hover)
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let unfolded = &mut app.get_mut::<Page>().unfolded;
            if open {
                unfolded.remove(key);
            } else {
                unfolded.insert(key);
            }
            tx.animated();
        })
        .child(text(label).font(font::BODY_MEDIUM).color(c.text_muted))
        .child(disclosure_chevron(app, open, 14.0));
    let inside = rows
        .into_iter()
        .fold(col().w_full(), |inside, row| inside.child(separator(app)).child(row));
    col().w_full().child(header).child(motion::expand(format!("{key}-advanced-rows"), open, inside))
}

pub(crate) fn section(app: &App) -> El {
    let now = client::settings(app);
    let default = ClientSettings::default();
    let contrast = now.appearance_contrast;
    let contrast = setting(
        app,
        "setting-appearance-contrast",
        "Contrast",
        "Adjust the contrast of colors and borders across the interface.",
        contrast != default.appearance_contrast,
        |s, d| s.appearance_contrast = d.appearance_contrast,
    )
    .control(el().w(208.0).child(measure(
        app,
        "contrast-slider",
        "Contrast",
        contrast,
        format!("{contrast}%"),
        52.0,
        50.0..=200.0,
        5.0,
        |s, value| s.appearance_contrast = value,
    )));
    let shared = setting(
        app,
        "shared-panel-width",
        "Shared panel width",
        "Use one right panel width in every thread. When off, each thread keeps its own width.",
        now.shared_panel_width != default.shared_panel_width,
        |s, d| s.shared_panel_width = d.shared_panel_width,
    )
    .control(switch(
        app,
        "shared-panel-width",
        "Use the same right panel width in every thread",
        now.shared_panel_width,
        |s, on| s.shared_panel_width = on,
    ));
    let width = |word: &str| t_in(app, "chat width", word, &[]);
    let chat = setting(
        app,
        "chat-width",
        "Chat width",
        "Set how wide messages and the composer can grow on large screens.",
        now.chat_width != default.chat_width,
        |s, d| s.chat_width = d.chat_width,
    )
    .control(choice(
        app,
        "chat-width",
        "Chat width",
        vec![
            (ChatWidth::Comfortable, t(app, "Comfortable (default)", &[])),
            (ChatWidth::Wide, width("Wide")),
            (ChatWidth::Full, width("Full")),
        ],
        now.chat_width,
        |s, value| s.chat_width = value,
    ));
    let html = setting(
        app,
        "html-preview-width",
        "HTML preview width",
        "Let HTML previews in a chat grow wider than its messages, which stay centered.",
        now.html_preview_width != default.html_preview_width,
        |s, d| s.html_preview_width = d.html_preview_width,
    )
    .control(choice(
        app,
        "html-preview-width",
        "HTML preview width",
        vec![
            (HtmlPreviewWidth::Chat, t(app, "Match chat (default)", &[])),
            (HtmlPreviewWidth::Wide, width("Wide")),
            (HtmlPreviewWidth::Full, width("Full")),
        ],
        now.html_preview_width,
        |s, value| s.html_preview_width = value,
    ));
    let effort = setting(
        app,
        "effort-display",
        "Effort display",
        "Show reasoning effort in the composer as its name, such as High, or as bars.",
        now.effort_display != default.effort_display,
        |s, d| s.effort_display = d.effort_display,
    )
    .control(choice(
        app,
        "effort-display",
        "Effort display",
        vec![
            (EffortDisplay::Label, t(app, "Word (default)", &[])),
            (EffortDisplay::Bars, t_in(app, "show effort as bars", "Bars", &[])),
        ],
        now.effort_display,
        |s, value| s.effort_display = value,
    ));
    let math = setting(
        app,
        "math-rendering",
        "Render math",
        "Typeset LaTeX math, such as $x^2$ or \\[x^2\\], in messages and Markdown previews. The composer keeps TeX source editable.",
        now.math_rendering_enabled != default.math_rendering_enabled,
        |s, d| s.math_rendering_enabled = d.math_rendering_enabled,
    )
    .control(switch(app, "math-rendering", "Render math", now.math_rendering_enabled, |s, on| {
        s.math_rendering_enabled = on;
    }));
    let folded = std::iter::once(panel_animations(app)).chain(identification(app)).collect();
    SettingsSection::new(t(app, "Interface", &[]))
        .row(contrast.build(app))
        .row(shared.build(app))
        .row(chat.build(app))
        .row(html.build(app))
        .row(details::row(app))
        .row(row_layout::setting(app))
        .row(effort.build(app))
        .row(math.build(app))
        .row(fold(app, "interface", &["panel-animations", "environment-identification"], folded))
        .build(app)
}

fn panel_animations(app: &App) -> El {
    let duration = client::settings(app).panel_animation_duration_ms;
    let changed = duration != ClientSettings::default().panel_animation_duration_ms;
    let slide = measure(
        app,
        "panel-animation-slider",
        "Panel animation duration",
        duration,
        format!("{duration} ms"),
        64.0,
        0.0..=400.0,
        25.0,
        |s, value| s.panel_animation_duration_ms = value,
    );
    let control = row()
        .gap(12.0)
        .items_center()
        .child(el().w(112.0).child(panels(app, duration)))
        .child(el().w(208.0).child(slide));
    setting(
        app,
        "panel-animations",
        "Panel animations",
        "Set how fast panels open and close.",
        changed,
        |s, d| s.panel_animation_duration_ms = d.panel_animation_duration_ms,
    )
    .control(control)
    .build(app)
}

/// A tiny window whose panels close and open again at the chosen speed.
fn panels(app: &App, duration: u32) -> El {
    let c = &app.colors;
    let open = !app.get::<Page>().panels_closed;
    let size = |size: f32| if open { size } else { 0.0 };
    let line = |width: f32, strength: f32| {
        el().w_frac(width).h(2.0).radius(1.0).fill(c.text_muted.alpha(strength))
    };
    let side = |key: &str, width: f32| {
        el().key(key).w(size(width)).h_full().radius(4.0).clip_x().fill(c.raised)
    };
    let words = col()
        .w_full()
        .h(0.0)
        .grow(1.0)
        .pt(4.0)
        .gap(4.0)
        .child(line(1.0, 0.35))
        .child(line(0.8, 0.28))
        .child(line(0.6, 0.22));
    let drawer =
        el().key("panel-preview-bottom").w_full().h(size(8.0)).clip_y().radius(2.0).fill(c.raised);
    row()
        .key("panel-preview")
        .w_full()
        .h(40.0)
        .padding(4.0)
        .radius(8.0)
        .fill(c.canvas)
        .border(1.0, c.border)
        .cursor(Cursor::Pointer)
        .role("button")
        .label(t(app, "Replay panel animation preview", &[]))
        .focusable(true)
        .press_on_return()
        .focus_ring(1.5, 1.0, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            let page = app.get_mut::<Page>();
            page.panels_closed = !page.panels_closed;
            match duration {
                0 => tx.instant(),
                _ => tx.motion(Spring::new(duration as f32 / 1000.0, 0.0)),
            };
        })
        .child(side("panel-preview-left", 16.0))
        .child(col().w(0.0).grow(1.0).h_full().px(4.0).child(words).child(drawer))
        .child(side("panel-preview-right", 20.0))
}

/// Only builds that are not a release say so, and this app says it with a version pill alone: it
/// draws no artwork, so the other modes read as none.
fn identification(app: &App) -> Option<El> {
    let is_nightly = || {
        let primary = server::primary_environment(app)?;
        let version = server::config(app, &primary)?.get("environment")?.get("serverVersion")?;
        Some(version.as_str()?.contains("nightly"))
    };
    if !cfg!(debug_assertions) && is_nightly() != Some(true) {
        return None;
    }
    let now = client::settings(app).environment_identification_mode;
    let shown = match now {
        EnvironmentIdentification::Pill => EnvironmentIdentification::Pill,
        _ => EnvironmentIdentification::None,
    };
    let options = vec![
        (EnvironmentIdentification::Pill, t(app, "Version pill", &[])),
        (EnvironmentIdentification::None, t(app, "None", &[])),
    ];
    let row = setting(
        app,
        "environment-identification",
        "Environment identification",
        "Choose how Dev and Nightly environments are identified.",
        now == EnvironmentIdentification::Pill,
        |s, d| s.environment_identification_mode = d.environment_identification_mode,
    );
    let control = choice(
        app,
        "environment-identification",
        "Environment identification",
        options,
        shown,
        |s, value| s.environment_identification_mode = value,
    );
    Some(row.control(control).build(app))
}

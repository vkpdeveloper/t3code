//! Agents and the browser, and how pages open, look and record.

mod profiles;
mod setup;
mod steps;

use rune::{Cx, El, Tx, row, text};
use t3_core::App;
use t3_prefs::client::{
    self, BROWSER_ZOOM_STEPS, BrowserAppearance, BrowserLinkTarget, BrowserSearchEngine,
    BrowserViewport, ClientSettings,
};
use t3_prefs::{t, t_in};
use t3_ui::{
    Button, ButtonKind, ButtonSize, FieldSize, Icon, Select, SelectOption, SettingsRow,
    SettingsSection, font,
};

use super::controls::{advanced, text_field};
use super::scoped::{Scoped, choice, device_row, device_switch, field};
use super::{on_open, page};

const SMALLEST: f64 = 240.0;
const LARGEST: f64 = 3840.0;
const LARGEST_AREA: f64 = 3840.0 * 2160.0;
/// What "Responsive" starts from.
const SEED: (f64, f64) = (1280.0, 800.0);
const FILL: &str = "fill";
const RESPONSIVE: &str = "responsive";

const PRESETS: [(&str, &str, f64, f64); 17] = [
    ("iphone-se", "iPhone SE", 375.0, 667.0),
    ("iphone-xr", "iPhone XR", 414.0, 896.0),
    ("iphone-12-pro", "iPhone 12 Pro", 390.0, 844.0),
    ("iphone-14-pro-max", "iPhone 14 Pro Max", 430.0, 932.0),
    ("pixel-7", "Pixel 7", 412.0, 915.0),
    ("samsung-galaxy-s8-plus", "Samsung Galaxy S8+", 360.0, 740.0),
    ("samsung-galaxy-s20-ultra", "Samsung Galaxy S20 Ultra", 412.0, 915.0),
    ("ipad-mini", "iPad Mini", 768.0, 1024.0),
    ("ipad-air", "iPad Air", 820.0, 1180.0),
    ("ipad-pro", "iPad Pro", 1024.0, 1366.0),
    ("surface-pro-7", "Surface Pro 7", 912.0, 1368.0),
    ("surface-duo", "Surface Duo", 540.0, 720.0),
    ("galaxy-z-fold-5", "Galaxy Z Fold 5", 344.0, 882.0),
    ("asus-zenbook-fold", "Asus Zenbook Fold", 853.0, 1280.0),
    ("samsung-galaxy-a51-71", "Samsung Galaxy A51/71", 412.0, 914.0),
    ("nest-hub", "Nest Hub", 1024.0, 600.0),
    ("nest-hub-max", "Nest Hub Max", 1280.0, 800.0),
];

pub fn register(app: &mut App) {
    setup::register(app);
}

pub fn view(app: &App, _: &mut Cx<App>) -> El {
    setup::dialogs(app);
    let settings = client::settings(app);
    let start = on_open("browser", setup::check_mac);
    let access = SettingsSection::new(t(app, "Agent access", &[]))
        .row(agent_access(app).child(start))
        .rows(setup::browser_use(app))
        .rows(setup::computer_use(app));
    let browsing = SettingsSection::new(t(app, "Browsing", &[]))
        .row(profiles::section_row(app))
        .row(link_target(app, settings))
        .row(floating_preview(app, settings))
        .row(search_engine(app, settings))
        .rows(
            (settings.browser_search_engine == BrowserSearchEngine::Custom)
                .then(|| custom_search(app, settings)),
        )
        .row(advanced(
            app,
            "browser-advanced",
            &["browser-default-viewport", "browser-default-zoom", "browser-default-appearance"],
            vec![viewport(app, settings), zoom(app, settings), appearance(app, settings)],
        ));
    let recordings = SettingsSection::new(t(app, "Recordings", &[]))
        .row(frame_rate(app, settings))
        .row(key_presses(app, settings))
        .row(mouse_presses(app, settings));
    page([access.build(app), browsing.build(app).key("browser"), recordings.build(app)])
}

fn agent_access(app: &App) -> El {
    let scoped = Scoped::new(app);
    let about = if scoped.in_project() {
        "Allow agents in this project to use the shared browser. Applies when the agent session \
         next starts."
    } else {
        "Allow agents to use the shared browser. Projects can override it."
    };
    scoped.switch_row(
        app,
        "agent-browser-access",
        "Agent browser access",
        "enableAgentBrowserAccess",
        about,
        field!(enable_agent_browser_access),
    )
}

fn link_target(app: &App, settings: &ClientSettings) -> El {
    let title = "Open links in";
    let options = vec![
        (BrowserLinkTarget::System, t(app, "Your default browser", &[])),
        (BrowserLinkTarget::App, "T3 Code".to_owned()),
    ];
    let current = settings.browser_link_target;
    let id = "browser-link-target";
    let about = "Where links in the chat and terminal open. Hold ⌘ or Ctrl while clicking a link \
                 to open it in your default browser either way.";
    let changed = current != BrowserLinkTarget::default();
    let pick =
        choice(app, id, &t(app, title, &[]), options, Some(&current), 208.0, |app, it, tx| {
            client::update(app, tx, |settings| settings.browser_link_target = it);
        });
    device_row(app, id, title, about, changed, |settings| {
        settings.browser_link_target = BrowserLinkTarget::default();
    })
    .control(pick)
    .build(app)
}

fn floating_preview(app: &App, settings: &ClientSettings) -> El {
    let (id, title) = ("browser-auto-show-floating-preview", "Auto-show floating preview");
    let about = "Show the floating preview when an agent opens a browser or device unless the \
                 agent says otherwise, and when you close the right panel.";
    let on = settings.browser_auto_show_floating_preview;
    let control = device_switch(app, id, title, on, |settings, on| {
        settings.browser_auto_show_floating_preview = on;
    });
    let reset = |settings: &mut ClientSettings| settings.browser_auto_show_floating_preview = true;
    device_row(app, id, title, about, !on, reset).control(control).build(app)
}

fn search_engine(app: &App, settings: &ClientSettings) -> El {
    let (id, title) = ("browser-search-engine", "Search engine");
    let label = |engine: BrowserSearchEngine| match engine {
        BrowserSearchEngine::DuckDuckGo => "DuckDuckGo".to_owned(),
        BrowserSearchEngine::Google => "Google".to_owned(),
        BrowserSearchEngine::Bing => "Bing".to_owned(),
        BrowserSearchEngine::Brave => "Brave Search".to_owned(),
        BrowserSearchEngine::Kagi => "Kagi".to_owned(),
        BrowserSearchEngine::Ecosia => "Ecosia".to_owned(),
        BrowserSearchEngine::Custom => t_in(app, "custom search engine", "Custom", &[]),
    };
    let options = BrowserSearchEngine::ALL.iter().map(|engine| (*engine, label(*engine))).collect();
    let current = settings.browser_search_engine;
    let changed =
        current != BrowserSearchEngine::default() || !settings.browser_custom_search_url.is_empty();
    let pick =
        choice(app, id, &t(app, title, &[]), options, Some(&current), 160.0, |app, it, tx| {
            client::update(app, tx, |settings| settings.browser_search_engine = it);
        });
    let about = "What the address bar searches when you type something that isn't a URL.";
    device_row(app, id, title, about, changed, |settings| {
        settings.browser_search_engine = BrowserSearchEngine::default();
        settings.browser_custom_search_url.clear();
    })
    .control(pick)
    .build(app)
}

fn custom_search(app: &App, settings: &ClientSettings) -> El {
    let title = "Custom search URL";
    let saved = &settings.browser_custom_search_url;
    let field = text_field(
        app,
        "browser-custom-search",
        t(app, title, &[]),
        saved,
        "https://example.com/search?q=%s".to_owned(),
        |app, typed, tx| {
            client::update(app, tx, |settings| {
                settings.browser_custom_search_url = typed.trim().to_owned();
            });
        },
    );
    let about = "Use %s where the search terms go.";
    let mut row = device_row(app, "browser-custom-search-row", title, about, false, |_| {})
        .control(rune::el().w(288.0).child(field));
    if !is_search_url(saved) {
        let words = "Enter an http or https URL containing %s. Searches use DuckDuckGo until then.";
        row = row.status(super::words::faint(app, t(app, words, &[])));
    }
    row.build(app)
}

/// A web address with `%s` after the host, so the terms cannot change where a search goes.
fn is_search_url(template: &str) -> bool {
    let rest = template.strip_prefix("https://").or_else(|| template.strip_prefix("http://"));
    let Some(rest) = rest else { return false };
    let host = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    host > 0 && !rest[..host].contains("%s") && rest[host..].contains("%s")
}

fn size_of(viewport: &BrowserViewport) -> Option<(f64, f64)> {
    match viewport {
        BrowserViewport::Fill => None,
        BrowserViewport::Freeform { width, height }
        | BrowserViewport::Preset { width, height, .. } => Some((*width, *height)),
    }
}

fn viewport(app: &App, settings: &ClientSettings) -> El {
    let (id, title) = ("browser-default-viewport", "Default browser viewport");
    let viewport = &settings.browser_default_viewport;
    let size = size_of(viewport);
    let current = match viewport {
        BrowserViewport::Fill => FILL,
        BrowserViewport::Preset { preset_id, .. } => {
            PRESETS.iter().find(|preset| preset.0 == preset_id).map_or(RESPONSIVE, |it| it.0)
        }
        BrowserViewport::Freeform { .. } => RESPONSIVE,
    };
    let standard = t_in(app, "standard viewport sizes", "Standard", &[]);
    let presets = PRESETS.map(|(id, name, width, height)| {
        SelectOption::new(id, name).detail(format!("{width} × {height}")).group(standard.clone())
    });
    let select = Select::new(format!("{id}-select"), t(app, title, &[]))
        .size(FieldSize::Sm)
        .width(176.0)
        .option(FILL, t(app, "Fill panel", &[]))
        .option(RESPONSIVE, t(app, "Responsive", &[]))
        .items(presets)
        .current(current)
        .on_change(move |app, chosen, tx| {
            let (width, height) = size.unwrap_or(SEED);
            let next = match PRESETS.iter().find(|preset| preset.0 == chosen) {
                Some((id, _, width, height)) => BrowserViewport::Preset {
                    width: *width,
                    height: *height,
                    preset_id: (*id).to_owned(),
                },
                None if chosen == FILL => BrowserViewport::Fill,
                None => BrowserViewport::Freeform { width, height },
            };
            client::update(app, tx, |settings| settings.browser_default_viewport = next);
        });
    let mut control = row().gap(8.0).items_center().flex_wrap().child(select.build(app));
    if let Some((width, height)) = size {
        let c = &app.colors;
        let times = text("×").font(font::SMALL).color(c.text_faint).a11y_hidden();
        control = control.child(
            row()
                .gap(4.0)
                .items_center()
                .child(side(app, "width", "Default viewport width", width, height))
                .child(times)
                .child(side(app, "height", "Default viewport height", height, width))
                .child(rotate(app, viewport)),
        );
    }
    let about = "Tab size for you and agents. Fill fits the panel; other sizes show the device \
                 toolbar.";
    device_row(app, id, title, about, *viewport != BrowserViewport::Fill, |settings| {
        settings.browser_default_viewport = BrowserViewport::Fill;
    })
    .control(control)
    .build(app)
}

/// One side of the page. `other` is the one across from it.
fn side(app: &App, name: &'static str, label: &str, value: f64, other: f64) -> El {
    let save = move |app: &mut App, typed: String, tx: &mut Tx| {
        let Some(typed) = typed.trim().parse::<f64>().ok().filter(|it| it.fract() == 0.0) else {
            return;
        };
        if !(SMALLEST..=LARGEST).contains(&typed) || typed * other > LARGEST_AREA {
            return;
        }
        let (width, height) = if name == "width" { (typed, other) } else { (other, typed) };
        client::update(app, tx, |settings| {
            settings.browser_default_viewport = BrowserViewport::Freeform { width, height };
        });
    };
    let key = format!("browser-viewport-{name}");
    let field = text_field(app, &key, t(app, label, &[]), &value.to_string(), String::new(), save);
    rune::el().w(64.0).child(field)
}

fn rotate(app: &App, viewport: &BrowserViewport) -> El {
    let (width, height) = size_of(viewport).unwrap_or(SEED);
    let label = if height >= width { "Rotate to landscape" } else { "Rotate to portrait" };
    let turned = match viewport.clone() {
        BrowserViewport::Preset { preset_id, .. } => {
            BrowserViewport::Preset { width: height, height: width, preset_id }
        }
        _ => BrowserViewport::Freeform { width: height, height: width },
    };
    Button::icon(Icon::RotateCw, t(app, label, &[]))
        .key("browser-viewport-rotate")
        .kind(ButtonKind::GhostMuted)
        .size(ButtonSize::Sm)
        .tooltip(t(app, "Rotate", &[]))
        .on_press(move |app, tx| {
            let turned = turned.clone();
            client::update(app, tx, |settings| settings.browser_default_viewport = turned);
        })
        .build(app)
}

fn zoom(app: &App, settings: &ClientSettings) -> El {
    let (id, title) = ("browser-default-zoom", "Default browser zoom");
    let label = |zoom: f64| format!("{}%", (zoom * 100.0).round());
    let options = BROWSER_ZOOM_STEPS.map(|zoom| (zoom, label(zoom))).to_vec();
    let current = settings.browser_default_zoom_factor;
    let pick =
        choice(app, id, &t(app, title, &[]), options, Some(&current), 112.0, |app, it, tx| {
            client::update(app, tx, |settings| settings.browser_default_zoom_factor = it);
        });
    let about = "Page zoom applied to new browser tabs.";
    device_row(app, id, title, about, current != 1.0, |settings| {
        settings.browser_default_zoom_factor = 1.0;
    })
    .control(pick)
    .build(app)
}

fn appearance(app: &App, settings: &ClientSettings) -> El {
    let (id, title) = ("browser-default-appearance", "Default browser appearance");
    let options = vec![
        (BrowserAppearance::System, t_in(app, "appearance follows the system", "System", &[])),
        (BrowserAppearance::Light, t_in(app, "appearance", "Light", &[])),
        (BrowserAppearance::Dark, t_in(app, "appearance", "Dark", &[])),
    ];
    let current = settings.browser_default_appearance;
    let pick =
        choice(app, id, &t(app, title, &[]), options, Some(&current), 128.0, |app, it, tx| {
            client::update(app, tx, |settings| settings.browser_default_appearance = it);
        });
    let about = "The color scheme pages are told to prefer. System follows your OS setting.";
    device_row(app, id, title, about, current != BrowserAppearance::System, |settings| {
        settings.browser_default_appearance = BrowserAppearance::System;
    })
    .control(pick)
    .build(app)
}

fn frame_rate(app: &App, settings: &ClientSettings) -> El {
    let (id, title) = ("browser-recording-frame-rate", "Browser recording frame rate");
    let options = [30, 60].map(|rate| (rate, format!("{rate} fps"))).to_vec();
    let current = settings.browser_recording_frame_rate;
    let pick =
        choice(app, id, &t(app, title, &[]), options, Some(&current), 112.0, |app, it, tx| {
            client::update(app, tx, |settings| settings.browser_recording_frame_rate = it);
        });
    let about = "Maximum recording rate. 30 fps saves CPU and storage; 60 fps is smoother.";
    device_row(app, id, title, about, current != 30, |settings| {
        settings.browser_recording_frame_rate = 30;
    })
    .control(pick)
    .build(app)
}

fn recorded(
    app: &App,
    id: &str,
    title: &str,
    about: &str,
    on: bool,
    set: fn(&mut ClientSettings, bool),
) -> El {
    let row: SettingsRow = device_row(app, id, title, about, false, |_| {});
    row.control(device_switch(app, id, title, on, set)).build(app)
}

fn key_presses(app: &App, settings: &ClientSettings) -> El {
    recorded(
        app,
        "browser-recording-key-presses",
        "Show key presses in recordings",
        "Show pressed keys and shortcuts in new recordings. Password fields are excluded.",
        settings.browser_recording_show_key_presses,
        |settings, on| settings.browser_recording_show_key_presses = on,
    )
}

fn mouse_presses(app: &App, settings: &ClientSettings) -> El {
    recorded(
        app,
        "browser-recording-mouse-presses",
        "Show mouse presses in recordings",
        "Highlight mouse presses and held buttons in new recordings.",
        settings.browser_recording_show_mouse_presses,
        |settings, on| settings.browser_recording_show_mouse_presses = on,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_terms_may_not_choose_the_host() {
        assert!(is_search_url("https://example.com/search?q=%s"));
        assert!(!is_search_url("https://%s.example.com/"));
        assert!(!is_search_url("ftp://example.com/%s"));
        assert!(!is_search_url("https://example.com/"));
    }
}

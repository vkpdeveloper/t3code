//! The "Typography" section: families and sizes, each with a sample of what it changes.

use rune::{Color, El, Family, Span, TextStyle, Tx, col, el, rich, row, text};
use rune_kit::ComboboxOption;
use rune_kit::syntax::Highlighter;
use t3_core::App;
use t3_prefs::client::{self, ClientSettings};
use t3_prefs::t;
use t3_settings_general::advanced;
use t3_ui::{
    CONTROL_HEIGHT, FieldSize, SearchSelect, Select, SettingsRow, SettingsSection, Toast, font,
    toast,
};

use crate::interface::{setting, switch};
use crate::{fonts, library};

type Set<T> = fn(&mut App, &mut Tx, T);

struct Face {
    id: &'static str,
    title: &'static str,
    about: &'static str,
    /// Names the size field.
    size_label: &'static str,
    family: String,
    /// What an empty family stands for.
    fallback: String,
    size: u32,
    sizes: std::ops::RangeInclusive<u32>,
    fixed_width: bool,
    changed: bool,
    set_family: Set<String>,
    set_size: Set<u32>,
    reset: fn(&mut App, &mut Tx),
}

pub(crate) fn section(app: &App) -> El {
    let now = client::settings(app);
    let default = ClientSettings::default();
    let separate = fonts::are_separate(app);
    let faces = if separate {
        vec![
            interface(app).row(app, None),
            prompt(app).row(app, Some(prompt_sample(app))),
            code(app, true).row(app, Some(code_sample(app))),
            terminal(app).row(app, Some(terminal_sample(app))),
        ]
    } else {
        let samples = col().w_full().gap(8.0).child(code_sample(app)).child(terminal_sample(app));
        vec![
            interface(app).row(app, Some(prompt_sample(app))),
            code(app, false).row(app, Some(samples)),
        ]
    };
    let wrap = setting(
        app,
        "word-wrap",
        "Word wrap",
        "Wrap long lines in code blocks, diffs, and file previews by default.",
        now.word_wrap != default.word_wrap,
        |s, d| s.word_wrap = d.word_wrap,
    );
    let wrap = wrap.control(switch(
        app,
        "word-wrap",
        "Wrap code, diffs, and file previews by default",
        now.word_wrap,
        |s, on| s.word_wrap = on,
    ));
    let separation = SettingsRow::new("separate-fonts", t(app, "Separate fonts", &[]))
        .description(t(
            app,
            "Set the prompt, code, and terminal fonts separately instead of one monospace font.",
            &[],
        ))
        .control(
            t3_ui::Toggle::new("separate-fonts-switch", t(app, "Separate fonts", &[]), separate)
                .on_change(|app, on, tx| {
                    tx.animated();
                    fonts::set_separate(app, tx, on);
                })
                .switch(app),
        )
        .build(app);
    let smoothing = cfg!(target_os = "macos").then(|| {
        let row = setting(
            app,
            "font-smoothing",
            "Font smoothing",
            "Use thinner grayscale text smoothing instead of the macOS default.",
            now.font_smoothing != default.font_smoothing,
            |s, d| s.font_smoothing = d.font_smoothing,
        );
        let control =
            switch(app, "font-smoothing", "Font smoothing", now.font_smoothing, |s, on| {
                s.font_smoothing = on;
            });
        row.control(control).build(app)
    });
    let folded = std::iter::once(separation).chain(smoothing).collect();
    SettingsSection::new(t(app, "Typography", &[]))
        .rows(faces)
        .row(wrap.build(app))
        .row(advanced(app, "typography", &["separate-fonts", "font-smoothing"], folded))
        .build(app)
}

fn sans_name(app: &App) -> String {
    let chosen = client::settings(app).font_family_sans.trim();
    if chosen.is_empty() { t(app, "System default", &[]) } else { chosen.to_owned() }
}

fn interface(app: &App) -> Face {
    let now = client::settings(app);
    let default = ClientSettings::default();
    Face {
        id: "interface-font",
        title: "Interface font",
        about: "Everything outside code blocks and the terminal.",
        size_label: "Interface font size",
        family: now.font_family_sans.clone(),
        fallback: t(app, "System default", &[]),
        size: now.font_size_interface,
        sizes: 12..=20,
        fixed_width: false,
        changed: now.font_family_sans != default.font_family_sans
            || now.font_size_interface != default.font_size_interface,
        set_family: |app, tx, family| client::update(app, tx, |s| s.font_family_sans = family),
        set_size: |app, tx, size| client::update(app, tx, |s| s.font_size_interface = size),
        reset: |app, tx| {
            client::update(app, tx, |s| {
                let default = ClientSettings::default();
                s.font_family_sans = default.font_family_sans;
                s.font_size_interface = default.font_size_interface;
            });
        },
    }
}

fn prompt(app: &App) -> Face {
    let now = client::settings(app);
    let default = ClientSettings::default();
    Face {
        id: "prompt-font",
        title: "Prompt font",
        about: "Only the box you write prompts in. Mono works well here.",
        size_label: "Prompt font size",
        family: now.font_family_composer.clone(),
        fallback: sans_name(app),
        size: now.font_size_prompt,
        sizes: 12..=20,
        fixed_width: false,
        changed: now.font_family_composer != default.font_family_composer
            || now.font_size_prompt != default.font_size_prompt,
        set_family: |app, tx, family| client::update(app, tx, |s| s.font_family_composer = family),
        set_size: |app, tx, size| client::update(app, tx, |s| s.font_size_prompt = size),
        reset: |app, tx| {
            client::update(app, tx, |s| {
                let default = ClientSettings::default();
                s.font_family_composer = default.font_family_composer;
                s.font_size_prompt = default.font_size_prompt;
            });
        },
    }
}

fn code(app: &App, separate: bool) -> Face {
    let now = client::settings(app);
    let default = ClientSettings::default();
    Face {
        id: "code-font",
        title: if separate { "Code font" } else { "Monospace font" },
        about: if separate {
            "Code blocks, diffs, and file previews."
        } else {
            "Code blocks, diffs, file previews, and the terminal."
        },
        size_label: "Code font size",
        family: now.font_family_code.clone(),
        fallback: t(app, "System monospace", &[]),
        size: now.font_size_code,
        sizes: 10..=18,
        fixed_width: true,
        changed: now.font_family_code != default.font_family_code
            || now.font_size_code != default.font_size_code,
        set_family: |app, tx, family| fonts::change_code(app, tx, |s| s.font_family_code = family),
        set_size: |app, tx, size| fonts::change_code(app, tx, |s| s.font_size_code = size),
        reset: |app, tx| {
            fonts::change_code(app, tx, |s| {
                let default = ClientSettings::default();
                s.font_family_code = default.font_family_code;
                s.font_size_code = default.font_size_code;
            });
        },
    }
}

fn terminal(app: &App) -> Face {
    let now = client::settings(app);
    let default = ClientSettings::default();
    Face {
        id: "terminal-font",
        title: "Terminal font",
        about: "Terminal output, independent from code blocks and diffs.",
        size_label: "Terminal font size",
        family: now.font_family_terminal.clone(),
        fallback: t(app, "System monospace", &[]),
        size: now.font_size_terminal,
        sizes: 8..=20,
        fixed_width: true,
        changed: now.font_family_terminal != default.font_family_terminal
            || now.font_size_terminal != default.font_size_terminal,
        set_family: |app, tx, family| client::update(app, tx, |s| s.font_family_terminal = family),
        set_size: |app, tx, size| client::update(app, tx, |s| s.font_size_terminal = size),
        reset: |app, tx| {
            client::update(app, tx, |s| {
                let default = ClientSettings::default();
                s.font_family_terminal = default.font_family_terminal;
                s.font_size_terminal = default.font_size_terminal;
            });
        },
    }
}

impl Face {
    fn row(self, app: &App, sample: Option<El>) -> El {
        let title = t(app, self.title, &[]);
        let family = row().w(176.0).justify_end().child(self.families(app, &title));
        let set = self.set_size;
        let mut sizes = Select::new(format!("{}-size", self.id), t(app, self.size_label, &[]))
            .size(FieldSize::Sm)
            .width(76.0)
            .current(self.size.to_string());
        for size in self.sizes {
            sizes = sizes.option(size.to_string(), format!("{size} px"));
        }
        let sizes = sizes.on_change(move |app, size, tx| {
            if let Ok(size) = size.parse() {
                set(app, tx, size);
            }
        });
        let row = SettingsRow::new(self.id, title)
            .description(t(app, self.about, &[]))
            .control(row().gap(8.0).items_center().child(family).child(sizes.build(app)));
        let row = if self.changed { row.on_reset(self.reset) } else { row };
        match sample {
            Some(sample) => row.below(sample).build(app),
            None => row.build(app),
        }
    }

    fn families(&self, app: &App, title: &str) -> El {
        let installed = fonts::installed(app);
        let word = t3_prefs::t_in(app, "marks the default font", "default", &[]);
        let mut options = vec![ComboboxOption::new("", self.fallback.clone()).detail(word)];
        let chosen = self.family.trim();
        let missing = |list: &fonts::Installed| !list.contains_key(chosen);
        if !chosen.is_empty() && installed.is_none_or(missing) {
            options.push(ComboboxOption::new(chosen, chosen));
        }
        options.extend(
            installed
                .into_iter()
                .flat_map(|list| list.keys())
                .map(|name| ComboboxOption::new(name.as_str(), name.as_str())),
        );
        let (set, fixed_width) = (self.set_family, self.fixed_width);
        SearchSelect::new(
            format!("{}-family", self.id),
            t(app, "{title} family", &[("title", title.into())]),
        )
        .options(options)
        .current(chosen)
        .search_placeholder(t(app, "Search fonts\u{2026}", &[]))
        .empty(t(app, "No fonts found.", &[]))
        .list_width(288.0)
        .on_change(move |app, name, tx| {
            let is_fixed = fonts::installed(app).and_then(|list| list.get(name)).copied();
            if fixed_width && is_fixed == Some(false) {
                let says = t(app, "\"{font}\" isn't monospace", &[("font", name.into())]);
                let why =
                    "Code and terminal need a fixed-width font, so the current font was kept.";
                let why = t(app, why, &[]);
                toast(app, tx, Toast::error(says).key("font-not-monospace").description(why));
                return;
            }
            set(app, tx, name.to_owned());
        })
        .build(app)
        .h(CONTROL_HEIGHT)
    }
}

fn styled(style: TextStyle, family: &str) -> TextStyle {
    let family = family.trim();
    if family.is_empty() { style } else { style.family(Family::intern(family)) }
}

fn frame(app: &App, fill: Color) -> El {
    let c = &app.colors;
    col().w_full().radius(8.0).clip_rounded(8.0).fill(fill).border(1.0, c.border)
}

fn prompt_sample(app: &App) -> El {
    let c = &app.colors;
    let now = client::settings(app);
    let size = now.font_size_prompt as f32;
    let family = match now.font_family_composer.trim() {
        "" => &now.font_family_sans,
        own => own,
    };
    let style = styled(TextStyle::new(size, 400.0).lh((size * 1.6).round()), family);
    let words = "Use $frontend-design to fix the flaky test in surface.test.ts and align the header with SettingsPanels.tsx before shipping.";
    let link = |name: &str| {
        let start = words.find(name).unwrap_or(0);
        Span::new(start, start + name.len()).color(c.link)
    };
    let links = ["$frontend-design", "surface.test.ts", "SettingsPanels.tsx"].map(link);
    let words = rich(words, links.to_vec()).font(style).color(c.text_strong).wrap();
    frame(app, c.composer)
        .px(12.0)
        .py(8.0)
        .role("img")
        .label(t(app, "Prompt font preview", &[]))
        .child(words)
}

fn code_sample(app: &App) -> El {
    let c = &app.colors;
    let now = client::settings(app);
    let size = now.font_size_code as f32;
    let height = (size * 1.6).round();
    let style = styled(TextStyle::new(size, 400.0).lh(height).mono(), &now.font_family_code);
    let theme = library::syntax_theme(app);
    let line = |mark: &str, number: &str, code: &'static str| {
        let tint = match mark {
            "+" => c.added,
            "-" => c.removed,
            _ => c.added.alpha(0.0),
        };
        let found = Highlighter::builtin().highlight(Some("typescript"), code);
        let is_changed = mark != " ";
        row()
            .w_full()
            .h(height)
            .clip_x()
            .fill(tint.alpha(if is_changed { 0.12 } else { 0.0 }))
            .child(el().w(3.0).h_full().fill(if is_changed { tint } else { tint.alpha(0.0) }))
            .child(row().w(36.0).justify_end().pr(12.0).child(
                text(number).font(style).color(if is_changed { tint } else { c.text_faint }),
            ))
            .child(rich(code, theme.spans(&found, 0)).font(style).color(c.text))
    };
    frame(app, c.code_background)
        .a11y_hidden()
        .child(
            row()
                .w_full()
                .h(36.0)
                .px(12.0)
                .gap(12.0)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], c.code_border)
                .child(text("src/formatUser.ts").font(font::MONO).color(c.text))
                .child(el().grow(1.0))
                .child(text("-1").font(font::MONO).color(c.removed))
                .child(text("+1").font(font::MONO).color(c.added)),
        )
        .child(
            col()
                .w_full()
                .py(6.0)
                .child(line(" ", "1", "export function formatUser(user: User) {"))
                .child(line("-", "2", "  return user.name.toUpperCase();"))
                .child(line("+", "2", "  return `${user.name} <${user.email}>`; // 0O 1lI"))
                .child(line(" ", "3", "}")),
        )
}

fn terminal_sample(app: &App) -> El {
    let c = &app.colors;
    let now = client::settings(app);
    let size = now.font_size_terminal as f32;
    let style = styled(
        TextStyle::new(size, 400.0).lh((size * 1.25).round()).mono(),
        &now.font_family_terminal,
    );
    let prompt = [
        ("\u{2192} ", c.success, true),
        ("t3code ", c.link, true),
        ("git:(", c.accent, true),
        ("main", c.error, true),
        (") ", c.accent, true),
        ("\u{2717} ", c.attention, true),
    ];
    let address = |name: &'static str, url: &'static str| {
        vec![("  \u{2192}  ", c.success, false), (name, c.text_muted, false), (url, c.link, false)]
    };
    let mut started = prompt.to_vec();
    started.push(("vpr dev", c.text, false));
    let lines = vec![
        started,
        vec![],
        vec![
            ("  VITE ", c.success, true),
            ("v7.1.1  ", c.success, false),
            ("ready in ", c.text_muted, false),
            ("1.24s", c.text, true),
        ],
        vec![],
        address("Local:    ", "http://127.0.0.1:5173/"),
        address("Network:  ", "http://192.168.1.24:5173/"),
        vec![],
        vec![
            ("  \u{2713} 85 passed   ", c.success, false),
            ("\u{25b3} 2 warnings   ", c.attention, false),
            ("\u{2717} 0 failed", c.error, false),
        ],
        vec![],
        vec![
            ("  READY ", c.success, true),
            ("watching for changes, press ", c.text_muted, false),
            ("q", c.text, true),
            (" to quit", c.text_muted, false),
        ],
        vec![],
        prompt.to_vec(),
    ];
    let last = lines.len() - 1;
    let mut box_ = frame(app, c.terminal).px(12.0).py(10.0);
    for (at, parts) in lines.into_iter().enumerate() {
        let mut words = String::new();
        let mut spans = Vec::new();
        for (part, color, is_bold) in parts {
            let start = words.len();
            words.push_str(part);
            let span = Span::new(start, words.len()).color(color);
            spans.push(if is_bold { span.weight(700.0) } else { span });
        }
        let cursor = (at == last)
            .then(|| el().w((size * 0.6).round()).h((size * 1.25).round()).fill(c.terminal_cursor));
        let line = rich(words, spans).font(style).color(c.text);
        box_ =
            box_.child(row().w_full().h(style.line_height).clip_x().child(line).children(cursor));
    }
    box_.role("img").label(t(app, "Terminal font preview", &[]))
}

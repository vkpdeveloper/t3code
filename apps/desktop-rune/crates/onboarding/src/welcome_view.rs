//! The welcome page: one computer's agents, then the projects found in their history.

use rune::{Cx, El, Link, LinkPaint, ScrollSpec, Span, TextStyle, Tx, col, el, row, text};
use t3_core::App;
use t3_prefs::server;
use t3_prefs::{t, t_in};
use t3_ui::{Button, ButtonSize, font, motion, open_link, text_button};

use crate::import::{self, Picks};
use crate::welcome::{self, Welcome};
use crate::{account, agents, agents_view, home, import_view, phone};

pub const HEADLINE: TextStyle = TextStyle::new(24.0, 600.0).lh(32.0).tracking(-0.4);
const COLUMN: f32 = 656.0;
const PRIVACY_POLICY: &str = "https://t3.codes/privacy-policy";

/// The column every row's mark sits in, so names line up down the page.
pub fn row_icon(mark: El) -> El {
    el().size(20.0, 20.0).center().a11y_hidden().child(mark)
}

/// One part of the page: its name over its rows, and what acts on all of them.
pub fn band(app: &App, title: String, action: Option<El>, rows: El) -> El {
    let c = &app.colors;
    let title = text(title).font(font::ROW_MEDIUM).color(c.text_faint);
    let head = row()
        .w_full()
        .h(28.0)
        .items_center()
        .child(title.role("heading"))
        .child(el().grow(1.0))
        .children(action);
    col().w_full().gap(4.0).child(head).child(rows)
}

pub fn page(app: &App, cx: &mut Cx<App>) -> El {
    let welcome = app.get::<Welcome>();
    let Some(environment) = &welcome.environment else { return home::page(app, cx) };
    if account::is_asked(app) {
        return account::page(app, cx);
    }
    let settings = agents::loaded_settings(app, environment);
    let groups = agents::group(agents::allowed(app, environment), settings);
    let projects = welcome::projects_open(app);
    let picks = import::picks(app);
    let tall = cx.window_height() >= 720.0;
    let gap = if tall { 24.0 } else { 16.0 };
    let bands =
        col()
            .w_full()
            .mt(gap)
            .gap(gap)
            .child(agents_view::section(app, cx, environment, &groups))
            .children(projects.then(|| import_view::section(app, &picks)).flatten().map(
                |section| el().key("projects").w_full().transition(motion::rise()).child(section),
            ))
            .children(projects.then(|| phone::section(app, environment)).flatten().map(
                |section| el().key("phone").w_full().transition(motion::rise()).child(section),
            ));
    let column = col()
        .w_full()
        .max_w(COLUMN)
        .min_h(cx.window_height())
        .px(24.0)
        .pt(if tall { 80.0 } else { 24.0 })
        .pb(32.0)
        .child(agents_view::headline(app, environment, &groups))
        .child(bands)
        .child(footer(app, groups.ready > 0, projects, &picks).mt(if tall { 32.0 } else { 20.0 }))
        .child(el().grow(1.0).min_h(48.0))
        .child(telemetry(app, environment));
    let page = el()
        .key("welcome")
        .w_full()
        .h_full()
        .fill(app.colors.canvas)
        .scroll(ScrollSpec::default())
        .child(row().w_full().justify_center().child(column));
    if welcome.back.is_some() {
        page.focusable(true).on_escape(|app: &mut App, tx: &mut Tx| welcome::back(app, tx))
    } else {
        page
    }
}

fn footer(app: &App, ready: bool, projects: bool, picks: &Picks) -> El {
    let c = &app.colors;
    let welcome = app.get::<Welcome>();
    let busy = welcome.import.busy;
    let selected = if projects { picks.selected.len() } else { 0 };
    let new = if projects { picks.new } else { 0 };
    let label = if busy {
        t(app, if welcome.import.importing { "Importing…" } else { "Starting…" }, &[])
    } else if new > 0 {
        let count = i64::try_from(new).unwrap_or(i64::MAX);
        let words = "{count, plural, one {Import {count} project and start} other {Import {count} projects and start}}";
        t(app, words, &[("count", count.into())])
    } else if selected > 0 {
        t(app, "Import threads and start", &[])
    } else {
        t_in(app, "verb, finishes setup", "Start", &[])
    };
    let next = (!projects).then(|| {
        text(t(app, "Projects · after your first agent is ready", &[]))
            .font(font::BODY)
            .color(c.text_faint)
            .wrap()
            .transition(motion::swap())
    });
    let quiet = |key: &str, label: String, press: fn(&mut App, &mut Tx)| {
        let button = text_button(app, key, label, press);
        if busy { button.disabled(true).opacity(0.5) } else { button }
    };
    let back = welcome.back.is_some().then(|| {
        let label = t_in(app, "verb, leaves without importing", "Back", &[]);
        quiet("back", label, welcome::back)
    });
    let without = (!ready)
        .then(|| quiet("start-without", t(app, "Start without an agent", &[]), welcome::start));
    let start = Button::new(label)
        .key("start")
        .size(ButtonSize::Md)
        .primary()
        .disabled(!ready || busy)
        .on_press(welcome::start)
        .build(app);
    row()
        .w_full()
        .gap(12.0)
        .items_center()
        .flex_wrap()
        .child(el().grow(1.0).min_w(0.0).children(next))
        .child(row().gap(16.0).items_center().children(back).children(without).child(start))
}

fn telemetry(app: &App, environment: &str) -> El {
    let c = &app.colors;
    let policy = server::config(app, environment).and_then(|config| config.get("managedPolicy"));
    let off = policy.filter(|policy| policy["limits"]["telemetry"] == false).map(|policy| {
        let organization = policy["organization"].as_str().unwrap_or_default();
        let words = "{organization} turned off product usage data.";
        t(app, words, &[("organization", organization.into())])
    });
    let words = match off {
        Some(off) => format!("{off} {}", t(app, "See the privacy policy.", &[])),
        None => t(
            app,
            "T3 Code collects pseudonymous product usage data to improve the app. To change the level or turn it off, open Settings. For details, see the privacy policy.",
            &[],
        ),
    };
    // Translations keep only the sentence, so where the words differ all of it is the link.
    let name = "privacy policy";
    let link = words.rfind(name).map_or(0..words.len(), |at| at..at + name.len());
    text(words)
        .font(font::TINY)
        .color(c.text_faint)
        .wrap()
        .spans(vec![Span::new(link.start, link.end).underline(c.border)])
        .link(Link::new(link, PRIVACY_POLICY).hover(LinkPaint::new().color(c.text_muted)))
        .on_link(|app: &mut App, url: &str, tx: &mut Tx| open_link(app, tx, url))
}

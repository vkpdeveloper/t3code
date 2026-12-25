//! Notices of the software inside T3 Code, as the server publishes them.

use std::rc::Rc;
use std::time::Duration;

use rune::{Cx, El, GrowthSpec, TextEdit, Tx, col, row, text};
use serde::Deserialize;
use t3_core::intent::{Connected, ModalChanged};
use t3_core::{App, Route};
use t3_prefs::{server, t};
use t3_ui::{
    Empty, FieldSize, Icon, SettingsSection, disclosure_chevron, error_state, font, link, motion,
    search_input, settings_card, settings_line,
};

use super::page;

const PAGE: Route = Route::Settings("open-source-licenses");
const ROW: f32 = 57.0;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Notice {
    name: String,
    version: Option<String>,
    license: String,
    bundles: Vec<String>,
    source_url: Option<String>,
    notice_text: String,
}

#[derive(Default)]
enum Notices {
    #[default]
    Loading,
    Failed(String),
    Loaded(Rc<[Notice]>),
}

#[derive(Default)]
struct Licenses {
    notices: Notices,
    query: TextEdit,
    /// The one notice that shows its text.
    open: Option<usize>,
}

pub fn register(app: &mut App) {
    app.insert(Licenses::default());
    app.on::<ModalChanged>(|app, _, ModalChanged(route)| {
        if *route == Some(PAGE) {
            load(app);
        }
    });
    app.on::<Connected>(|app, _, _| {
        if app.shows(&PAGE) {
            load(app);
        }
    });
}

fn load(app: &mut App) {
    if matches!(app.get::<Licenses>().notices, Notices::Loaded(_)) {
        return;
    }
    let server =
        server::primary_environment(app).or_else(|| app.environments.keys().next().cloned());
    let Some(server) = server.and_then(|id| app.environments.get(&id)) else {
        let offline = t(app, "Offline", &[]);
        app.get_mut::<Licenses>().notices = Notices::Failed(offline);
        return;
    };
    let url = format!("{}/third-party-licenses.json", server.http_base.trim_end_matches('/'));
    let Some(handle) = app.handle.clone() else { return };
    app.get_mut::<Licenses>().notices = Notices::Loading;
    let work = move || {
        let read = fetch(&url);
        handle.update(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Licenses>().notices = match read {
                Ok(notices) => Notices::Loaded(notices.into()),
                Err(error) => Notices::Failed(error.to_string()),
            };
            tx.animated();
        });
    };
    if let Err(error) = rune::task::spawn("licenses", work) {
        app.get_mut::<Licenses>().notices = Notices::Failed(error.to_string());
    }
}

fn fetch(url: &str) -> Result<Vec<Notice>, ureq::Error> {
    #[derive(Deserialize)]
    struct Manifest {
        entries: Vec<Notice>,
    }
    let timeout = Some(Duration::from_secs(30));
    let request = ureq::get(url).config().timeout_global(timeout).build();
    // Every notice in full comes to more than the reader's usual limit.
    let mut reply = request.call()?;
    let manifest =
        reply.body_mut().with_config().limit(64 * 1024 * 1024).read_json::<Manifest>()?;
    Ok(manifest.entries)
}

fn bundle(app: &App, id: &str) -> String {
    let name = match id {
        "android" => "Android",
        "assets" => "Assets",
        "desktop" => "Desktop",
        "device-tools" => "Device tools",
        "ios" => "iOS",
        "mobile" => "Mobile",
        "server" => "Server",
        "web" => "Web",
        other => other,
    };
    t(app, name, &[])
}

pub fn view(app: &App, _cx: &mut Cx<App>) -> El {
    let state = app.get::<Licenses>();
    let notices = match &state.notices {
        Notices::Loaded(notices) => notices,
        Notices::Loading => {
            return Empty::new(t(app, "Loading open-source notices…", &[]))
                .icon(Icon::FileText)
                .build(app);
        }
        Notices::Failed(reason) => {
            let title = t(app, "Open-source notices are unavailable", &[]);
            return error_state(app, title, reason, |app, _| load(app));
        }
    };
    let query = state.query.text.trim().to_lowercase();
    let matches = |notice: &Notice| {
        let version = notice.version.as_deref().unwrap_or_default();
        let bundles = notice.bundles.join(" ");
        let all = [&*notice.name, version, &*notice.license, &*bundles].join(" ").to_lowercase();
        query.split_whitespace().all(|word| all.contains(word))
    };
    let shown: Rc<[usize]> = (0..notices.len()).filter(|at| matches(&notices[*at])).collect();
    let total = notices.len() as i64;
    let count = if shown.len() == notices.len() {
        t(app, "{count} notices", &[("count", total.into())])
    } else {
        let counts = [("filtered", (shown.len() as i64).into()), ("total", total.into())];
        t(app, "{filtered} of {total}", &counts)
    };
    let field = search_input(&state.query, t(app, "Search licenses", &[]), FieldSize::Md)
        .on_edit(|app: &mut App| {
            let state = app.get_mut::<Licenses>();
            state.open = None;
            &mut state.query
        })
        .build(&app.kit)
        .key("licenses-search")
        .w_full();
    let list = if shown.is_empty() {
        let none = t(app, "No licenses match that search.", &[]);
        Empty::new(none).icon(Icon::Search).compact().build(app)
    } else {
        rows(notices, shown)
    };
    let count = text(count).font(font::SMALL).color(app.colors.text_faint);
    let section = SettingsSection::new(t(app, "Third-party notices", &[]))
        .action(count)
        .plain()
        .rows([col().w_full().gap(12.0).child(field).child(settings_card(app).child(list))]);
    page([section.build(app)])
}

fn rows(notices: &Rc<[Notice]>, shown: Rc<[usize]>) -> El {
    let (notices, keys) = (Rc::clone(notices), Rc::clone(&shown));
    col().key("licenses-rows").w_full().growth(GrowthSpec::default()).virtual_rows(
        shown.len(),
        ROW,
        move |_: &App, at| keys[at].to_string().into(),
        move |app: &App, at| {
            let line = notice(app, shown[at], &notices[shown[at]]);
            let line = if at == 0 { line } else { col().child(settings_line(app)).child(line) };
            line.w_full()
        },
    )
}

fn notice(app: &App, id: usize, notice: &Notice) -> El {
    let c = &app.colors;
    let open = app.get::<Licenses>().open == Some(id);
    let bundles: Vec<String> = notice.bundles.iter().map(|id| bundle(app, id)).collect();
    let about = format!("{} · {}", notice.license, bundles.join(", "));
    let name = text(&notice.name).font(font::BODY_MEDIUM).color(c.text).truncate().shrink();
    let version = notice.version.as_ref();
    let version = version.map(|v| text(v).font(font::MONO).color(c.text_faint));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(2.0)
        .child(row().w_full().gap(8.0).items_center().child(name).children(version))
        .child(text(about).font(font::SMALL).color(c.text_muted).truncate());
    let head = row()
        .key(format!("license-{id}"))
        .w_full()
        .min_h(ROW - 1.0)
        .px(16.0)
        .py(8.0)
        .gap(12.0)
        .items_center()
        .role("button")
        .label(&notice.name)
        .expanded(open)
        .focusable(true)
        .press_on_return()
        .radius(10.0)
        .cursor(rune::Cursor::Pointer)
        .hover_fill(c.hover())
        .focus_ring(1.5, -1.5, c.focus)
        .on_press(move |app: &mut App, tx: &mut Tx| {
            app.get_mut::<Licenses>().open = (!open).then_some(id);
            tx.animated();
        })
        .child(disclosure_chevron(app, open, 14.0))
        .child(words);
    let mut inside = col().w_full().px(16.0).pb(16.0).gap(12.0);
    if open {
        let source = notice.source_url.as_ref();
        let body = text(&notice.notice_text).font(font::MONO).color(c.text_muted);
        inside = inside
            .children(source.map(|url| row().child(link(app, &t(app, "Project source", &[]), url))))
            .child(body.wrap().selectable(true));
    }
    col().w_full().child(head).child(motion::expand(format!("license-text-{id}"), open, inside))
}

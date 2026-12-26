//! Notices, then settings and the pages without a line above the list.

use rune::{El, Side, Tx, col, el, row, text};
use t3_core::intent::Navigate;
use t3_core::{App, Route};
use t3_prefs::{server, t, t_in, ui_state};
use t3_ui::{Button, ButtonSize, Icon, font, icon};

use crate::{pressure_view, provider_updates, undo, update};

const HIDDEN: &str = "navigation.hidden";

struct Links {
    hidden: Vec<String>,
}

pub fn register(app: &mut App) {
    let hidden = ui_state::get(app, HIDDEN).unwrap_or_default();
    app.insert(Links { hidden });
}

/// Page links the person turned off: any of `pullRequests`, `issues` and `usage`.
pub fn hidden_links(app: &App) -> &[String] {
    &app.get::<Links>().hidden
}

pub fn set_link_hidden(app: &mut App, tx: &mut Tx, link: &str, hidden: bool) {
    let links = &mut app.get_mut::<Links>().hidden;
    links.retain(|known| known != link);
    if hidden {
        links.push(link.to_owned());
    }
    let links = links.clone();
    ui_state::set(app, HIDDEN, &links);
    tx.animated();
}

pub fn view(app: &App) -> El {
    let notices = provider_updates::pill(app).into_iter().chain(t3_server_updates::pill(app));
    let notices: Vec<El> = notices.chain(warning(app)).collect();
    let mut footer = col().w_full().px(10.0).pt(6.0).pb(10.0).gap(6.0);
    if !notices.is_empty() {
        footer = footer.child(col().w_full().gap(8.0).children(notices));
    }
    let account = t3_cloud::sidebar_account(app);
    let buttons = row()
        .w_full()
        .h(28.0)
        .gap(2.0)
        .center_y()
        .children(links(app))
        .child(undo::view(app).unwrap_or_else(|| el().grow(1.0)))
        .children(pressure_view::button(app))
        .children(update::button(app))
        .children(account);
    footer.child(col().w_full().children(update::notice(app)).child(buttons))
}

fn links(app: &App) -> Vec<El> {
    let shows = |link: &str| !hidden_links(app).iter().any(|hidden| hidden == link);
    let any = |has: &dyn Fn(&str) -> bool| app.environments.keys().any(|id| has(id));
    let link = |route: Route, mark: Icon, label: String| {
        Button::icon(mark, label.clone())
            .key(format!("sidebar-{}", label.to_lowercase()))
            .size(ButtonSize::Sm)
            .tooltip_side(Side::Top)
            .on_press(move |app, tx| app.emit(tx, Navigate(route.clone())))
            .build(app)
    };
    let mut links = vec![link(Route::Settings("general"), Icon::Settings, t(app, "Settings", &[]))];
    if has_failed_tools(app) {
        let c = &app.colors;
        let dot = el().absolute(18.0, 3.0).size(8.0, 8.0).radius(4.0).fill(c.attention);
        links = vec![links.remove(0).child(dot.outline(2.0, 0.0, c.canvas))];
    }
    if shows("pullRequests") && any(&|id| server::is_loaded(app, id)) {
        let label = t(app, "Pull requests", &[]);
        links.push(link(Route::Page("pull-requests"), Icon::GitPullRequestArrow, label));
    }
    if shows("issues") && any(&|id| server::capability(app, id, "issues")) {
        let label = t_in(app, "sidebar link to the list of issues", "Issues", &[]);
        links.push(link(Route::Page("issues"), Icon::CircleDot, label));
    }
    if shows("usage") {
        links.push(link(Route::Page("usage"), Icon::ChartNoAxesColumn, t(app, "Usage", &[])));
    }
    if server::any_capability(app, "wrappedHistory") {
        let gift = rune::icon(t3_ui::lucide("gift").unwrap(), 16.0)
            .color(app.colors.text_muted)
            .group_color(app.colors.text);
        let mut button = Button::icon(Icon::Package, t(app, "Wrapped 2026", &[]))
            .lead_el(gift)
            .key("sidebar-wrapped")
            .size(ButtonSize::Sm)
            .tooltip_side(Side::Top)
            .on_press(|app, tx| app.emit(tx, Navigate(Route::Page("wrapped"))))
            .build(app);
        if !ui_state::get::<bool>(app, "t3code:wrapped-2026-opened").unwrap_or(false)
            && app.try_get::<t3_store::Store>().is_some_and(|store| {
                store.shells().any(|(_, shell)| {
                    shell.threads().any(|thread| thread.created_at.0 < 1_797_897_600_000)
                })
            })
        {
            let dot = el().absolute(18.0, 2.0).size(8.0, 8.0).radius(4.0).fill(app.colors.accent);
            button = button.child(dot.outline(2.0, 0.0, app.colors.canvas));
        }
        links.push(button);
    }
    links
}

/// Whether some agent could not start a tool server that is meant to be on.
fn has_failed_tools(app: &App) -> bool {
    app.environments.keys().any(|environment| {
        let off = &server::settings(app, environment).disabled_agent_mcp_servers;
        let on = server::providers(app, environment).iter().filter(|provider| provider.enabled);
        on.filter_map(|provider| provider.rest.get("mcpStartupFailures")?.as_array())
            .flatten()
            .filter_map(|failure| failure["name"].as_str())
            .any(|name| !off.iter().any(|known| known == name))
    })
}

fn warning(app: &App) -> Option<El> {
    let c = &app.colors;
    let (title, words) = app.try_get::<update::AppUpdate>()?.warning.as_ref()?;
    let lines = col()
        .grow(1.0)
        .w(0.0)
        .gap(2.0)
        .child(text(title.clone()).font(font::SMALL_MEDIUM).color(c.text).wrap())
        .child(text(words.clone()).font(font::TINY).color(c.text_muted).wrap());
    Some(
        row()
            .key("sidebar-app-warning")
            .w_full()
            .padding(10.0)
            .gap(8.0)
            .items_start()
            .radius(8.0)
            .fill(c.raised)
            .child(icon(Icon::TriangleAlert, 16.0).color(c.attention))
            .child(lines),
    )
}

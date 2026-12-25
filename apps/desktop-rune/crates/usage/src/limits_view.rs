//! What is left of each subscription: a card per limit, its bar split between the accounts.

use rune::{Cx, El, TextStyle, Tx, col, row, text};
use t3_core::App;
use t3_prefs::{t, t_in, tr};
use t3_ui::{Brand, Tone, agent_icon, brand, font, motion, notice};

use crate::limits::driver_name;
use crate::look::{self, MEDIUM, figure, muted, pace_icon, tabular};
use crate::notices::{CHATGPT_USAGE, ResetStyle, UsageLink, notices, resets_in, usage_links};
use crate::overview::{info, manage};
use crate::pools::{Pool, PoolWindow, remaining};
use crate::segment::{self, Bar};
use crate::state::Usage;
use crate::wire::LimitSource;

pub const DRAWN: &str = "usage-limits";

/// The percentage shown for what is left, as the person chose: left or used.
pub fn displayed(app: &App, left: i64) -> i64 {
    if t3_prefs::client::settings(app).usage_limits_show_used { 100 - left } else { left }
}

/// `12% left` or `88% used`.
pub fn worded(app: &App, left: i64) -> String {
    let shown = displayed(app, left);
    if t3_prefs::client::settings(app).usage_limits_show_used {
        t!(app, "{used}% used", used = shown)
    } else {
        t!(app, "{remaining}% left", remaining = shown)
    }
}

pub fn view(app: &App, cx: &mut Cx<App>, width: f32) -> El {
    let usage = app.get::<Usage>();
    let allowances = &usage.allowances;
    let translator = tr(app);
    let links = usage_links(&translator, &allowances.machines);
    let notices = notices(&translator, &allowances.machines);
    let mut page = col()
        .key(DRAWN)
        .w_full()
        .gap(32.0)
        .on_mount(|app: &mut App, tx: &mut Tx| {
            app.get_mut::<Usage>().drawn.insert(DRAWN);
            tx.animated();
        })
        .on_unmount(|app: &mut App, _: &mut Tx| {
            app.get_mut::<Usage>().drawn.remove(DRAWN);
        });
    if allowances.pools.is_empty()
        && allowances.sources.is_empty()
        && links.is_empty()
        && notices.is_empty()
    {
        let nothing =
            t!(app, "No provider on the selected environments reports subscription limits.");
        let nothing = text(nothing).font(font::BODY).color(app.colors.text_muted);
        return page.child(nothing.w_full().wrap());
    }
    for (index, pool) in allowances.pools.iter().enumerate() {
        let links: Vec<&UsageLink> =
            links.iter().filter(|link| link.driver == pool.driver).collect();
        let section = section(app, cx, pool, &links, width);
        page = page.child(motion::list_item(section, index).key(format!("pool-{}", pool.driver)));
    }
    let unplaced = links
        .iter()
        .filter(|link| !allowances.pools.iter().any(|pool| pool.driver == link.driver))
        .map(|link| elsewhere(app, link));
    page = page
        .children(allowances.sources.iter().map(|(key, source)| quotas(app, key, source)))
        .children(unplaced);
    if !notices.is_empty() {
        page = page.child(notice(app, Tone::Warning, notices.join("\n"), None));
    }
    page
}

fn section(app: &App, cx: &mut Cx<App>, pool: &Pool, links: &[&UsageLink], width: f32) -> El {
    let c = &app.colors;
    let title = row()
        .items_center()
        .gap(8.0)
        .child(agent_icon(app, &pool.driver, 16.0))
        .child(look::heading(app, driver_name(&pool.driver).to_owned()));
    let links = links.iter().enumerate().map(|(index, link)| {
        let key = format!("usage-link-{}-{index}", pool.driver);
        info(app, &key, link.label.clone(), || {
            let about = link.explanation(&tr(app));
            let about = about.map(|about| text(about).font(font::SMALL).color(c.text).wrap());
            col()
                .w_full()
                .gap(6.0)
                .items_start()
                .children(about)
                .child(muted(app, link.accounts.join(", ")).wrap())
                .child(manage(app, format!("{key}-manage"), &link.url).ml(-8.0))
        })
    });
    let mut section =
        col().w_full().gap(12.0).child(row().items_center().gap(4.0).child(title).children(links));
    for window in pool.shown() {
        section = section.child(card(app, cx, pool, window, width));
    }
    section
}

fn card(app: &App, cx: &mut Cx<App>, pool: &Pool, window: &PoolWindow, width: f32) -> El {
    let c = &app.colors;
    let usage = app.get::<Usage>();
    let key = format!("{}-{}-{}", pool.driver, window.kind.as_str(), window.id);
    let (label, about) = pool.describe(window);
    let label = label.map(|label| {
        let label = match label {
            "Overall" => t_in(app, "usage limit covering the whole plan", "Overall", &[]),
            // Names come from the provider; the ones this app gives are translated.
            label => t3_prefs::t(app, label, &[]),
        };
        text(label).font(MEDIUM).color(c.text).wrap()
    });
    let used = t3_prefs::client::settings(app).usage_limits_show_used;
    let unit = match used {
        true => t_in(app, "consumed usage percentage", "used", &[]),
        false => t_in(app, "remaining usage percentage", "left", &[]),
    };
    let number = TextStyle::new(30.0, 600.0).lh(36.0);
    let percent = format!("{}%", displayed(app, window.remaining));
    let headline = row()
        .items_baseline()
        .gap(8.0)
        .child(figure(app, format!("{key}-left"), percent, number, c.text_strong))
        .child(text(unit).font(font::BODY).color(c.text_muted))
        .children(window.pace.map(|pace| pace_icon(app, pace, 14.0)));
    let refill = window.next_refill(usage.now).filter(|_| pool.accounts.len() > 1).map(|refill| {
        let percent = format!("↻ +{}%", refill.restores);
        let left = tr(app).countdown(refill.at - usage.now);
        let left = t_in(
            app,
            "time until a usage window resets",
            "in {duration}",
            &[("duration", left.into())],
        );
        row()
            .gap(4.0)
            .child(text(percent).font(tabular(font::SMALL_MEDIUM)).color(c.text))
            .child(text(left).font(tabular(font::SMALL)).color(c.text_muted))
    });
    let facts = col().gap(4.0).children(label).child(headline).children(refill);
    let beside = width >= 768.0;
    let inside = width.min(1024.0) - 48.0 - 34.0;
    let room = if beside { inside - 200.0 } else { inside };
    let bar = Bar { key: &key, pool, window, width: room }.build(app, cx);
    let body = if beside {
        row()
            .w_full()
            .items_center()
            .gap(24.0)
            .child(facts.w(176.0))
            .child(bar.grow(1.0).min_w(0.0))
    } else {
        col().w_full().gap(12.0).child(facts.w_full()).child(bar.w_full())
    };
    let about = about.map(|about| muted(app, t3_prefs::t(app, about, &[])).wrap());
    col()
        .key(format!("card-{key}"))
        .w_full()
        .padding(16.0)
        .gap(12.0)
        .radius(8.0)
        .border(1.0, c.hairline)
        .child(body)
        .children(about)
        .children(segment::outcomes(app, pool))
}

/// Quotas a web service reports about its own accounts.
fn quotas(app: &App, key: &str, source: &LimitSource) -> El {
    let c = &app.colors;
    let now = app.get::<Usage>().now;
    let accounts = source.quota_accounts.iter().map(|account| {
        let windows = account.windows.iter().map(|window| {
            let left = worded(app, remaining(window));
            let reset = resets_in(&tr(app), window, now, ResetStyle::Full);
            let left = reset.map_or(left.clone(), |reset| format!("{left} · {reset}"));
            let line =
                |content: String| text(content).font(tabular(font::BODY)).color(c.text_muted);
            row()
                .key(window.id.clone())
                .w_full()
                .justify_between()
                .gap(12.0)
                .child(line(window.label.clone()).truncate().shrink())
                .child(line(left))
        });
        col()
            .key(account.id.clone())
            .w_full()
            .gap(4.0)
            .child(text(account.label.clone()).font(MEDIUM).color(c.text))
            .children(windows)
    });
    outlined(app)
        .key(format!("source-{key}"))
        .gap(12.0)
        .child(look::heading(app, source.label.clone()))
        .children(accounts)
}

fn outlined(app: &App) -> El {
    col().w_full().padding(16.0).radius(12.0).border(1.0, app.colors.border)
}

/// An account whose usage only its provider's own page shows.
fn elsewhere(app: &App, link: &UsageLink) -> El {
    let mark = (link.url == CHATGPT_USAGE).then(|| brand(app, Brand::OpenAi, 20.0));
    let about = link.explanation(&tr(app)).map(|about| muted(app, about).wrap().max_w(576.0));
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(4.0)
        .child(look::heading(app, link.label.clone()))
        .child(muted(app, link.accounts.join(", ")).wrap())
        .children(about);
    let key = format!("link-{}-{}", link.driver, link.url);
    outlined(app).key(key.clone()).child(
        row().w_full().items_center().gap(12.0).children(mark).child(words).child(manage(
            app,
            format!("{key}-manage"),
            &link.url,
        )),
    )
}

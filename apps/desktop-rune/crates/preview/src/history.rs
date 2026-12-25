//! Addresses opened before in a project, newest first, for the empty tab.

use serde::{Deserialize, Serialize};
use t3_core::{App, ThreadRef};
use t3_prefs::{now_ms, ui_state};
use t3_store::Store;
use url::{Host, Url};

use crate::address;

const PREFIX: &str = "browser.history.";
const PER_PROJECT: usize = 50;
const PROJECTS: usize = 20;
const URL_LENGTH: usize = 2048;
const TITLE_LENGTH: usize = 512;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Visit {
    pub url: String,
    pub last_visited_at: i64,
    pub title: Option<String>,
}

fn key(app: &App, thread: &ThreadRef) -> Option<String> {
    let project = &app.get::<Store>().thread(thread)?.project_id;
    Some(format!("{PREFIX}{}.{project}", thread.environment))
}

pub fn list(app: &App, thread: &ThreadRef) -> Vec<Visit> {
    key(app, thread).and_then(|key| ui_state::get(app, &key)).unwrap_or_default()
}

pub fn visit(app: &mut App, thread: &ThreadRef, url: &str, title: Option<String>) {
    let Some(key) = key(app, thread) else {
        return;
    };
    let mut visits = list(app, thread);
    let is_new = visits.is_empty();
    if !record(&mut visits, url, title, now_ms()) {
        return;
    }
    if is_new {
        make_room(app);
    }
    ui_state::set(app, &key, &visits);
}

pub fn remove(app: &mut App, thread: &ThreadRef, url: &str) {
    let Some(key) = key(app, thread) else {
        return;
    };
    let mut visits = list(app, thread);
    visits.retain(|visit| visit.url != url);
    if visits.is_empty() {
        ui_state::remove(app, &key);
    } else {
        ui_state::set(app, &key, &visits);
    }
}

/// Forgets the project visited longest ago when another would be one too many.
fn make_room(app: &mut App) {
    let keys: Vec<String> = ui_state::keys(app, PREFIX).map(str::to_owned).collect();
    if keys.len() < PROJECTS {
        return;
    }
    let newest = |key: &String| {
        let visits: Vec<Visit> = ui_state::get(app, key).unwrap_or_default();
        visits.first().map(|visit| visit.last_visited_at)
    };
    if let Some(oldest) = keys.into_iter().min_by_key(newest) {
        ui_state::remove(app, &oldest);
    }
}

fn record(visits: &mut Vec<Visit>, url: &str, title: Option<String>, now: i64) -> bool {
    let url = address::without_credentials(url);
    if url.len() > URL_LENGTH || !url.starts_with("http") {
        return false;
    }
    let same = visits.iter().position(|visit| page(&visit.url) == page(&url));
    let known = same.and_then(|index| visits.remove(index).title);
    let title = title.map(|title| title.chars().take(TITLE_LENGTH).collect()).or(known);
    visits.insert(0, Visit { url, last_visited_at: now, title });
    visits.truncate(PER_PROJECT);
    true
}

/// The same dev server answers to `localhost`, `127.0.0.1` and `0.0.0.0`.
fn page(address: &str) -> String {
    let Ok(mut url) = Url::parse(address) else {
        return address.to_owned();
    };
    let local = match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        _ => false,
    };
    if local {
        let _ = url.set_host(Some("localhost"));
    }
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_listed_once_and_keeps_its_title() {
        let mut visits = Vec::new();
        assert!(record(&mut visits, "http://localhost:5173/", Some("Shop".into()), 1));
        assert!(record(&mut visits, "https://example.com/", None, 2));
        assert!(record(&mut visits, "http://me:secret@127.0.0.1:5173/", None, 3));
        assert!(!record(&mut visits, "about:blank", None, 4));
        let again = Visit {
            url: "http://127.0.0.1:5173/".into(),
            last_visited_at: 3,
            title: Some("Shop".into()),
        };
        assert_eq!(visits[0], again);
        assert_eq!(visits.len(), 2);
    }
}

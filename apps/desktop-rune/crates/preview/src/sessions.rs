//! A thread's browser tabs as the server lists them, kept in order across its events. Follows
//! `apps/web/src/previewStateStore.ts`.

use std::collections::HashSet;
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;
use t3_prefs::client::BrowserViewport;

pub type TabId = Arc<str>;

/// What `runtime` says for a tab this app opened by itself. The server never sends it.
const WEB_VIEW: &str = "web-view";

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub tab_id: TabId,
    pub nav_status: Nav,
    #[serde(default)]
    pub can_go_back: bool,
    #[serde(default)]
    pub can_go_forward: bool,
    #[serde(default)]
    pub viewport: BrowserViewport,
    pub color_scheme: Option<String>,
    pub zoom_factor: Option<f64>,
    pub profile_id: Option<String>,
    pub runtime: Option<String>,
    pub reveal: Option<bool>,
    pub reveal_request: Option<Reveal>,
    pub opener_tab_id: Option<TabId>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Reveal {
    pub id: String,
    #[serde(default)]
    pub force: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(tag = "_tag")]
pub enum Nav {
    #[default]
    Idle,
    Loading {
        url: String,
        #[serde(default)]
        title: String,
    },
    Success {
        url: String,
        #[serde(default)]
        title: String,
    },
    LoadFailed {
        url: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        code: i64,
        #[serde(default)]
        description: String,
        download: Option<Download>,
    },
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Download {
    pub id: Option<String>,
    pub file_name: String,
}

impl Session {
    pub fn url(&self) -> Option<&str> {
        match &self.nav_status {
            Nav::Idle => None,
            Nav::Loading { url, .. } | Nav::Success { url, .. } | Nav::LoadFailed { url, .. } => {
                Some(url)
            }
        }
    }

    pub fn title(&self) -> Option<&str> {
        let (Nav::Loading { title, .. } | Nav::Success { title, .. }) = &self.nav_status else {
            return None;
        };
        Some(title.trim()).filter(|title| !title.is_empty())
    }

    pub fn is_loading(&self) -> bool {
        matches!(self.nav_status, Nav::Loading { .. })
    }

    /// Runs in the server's own browser, which can be shown here. Others live in the Electron app.
    pub fn on_server(&self) -> bool {
        self.runtime.as_deref() == Some("server")
    }

    /// A tab of this app alone, with the page itself in a web view.
    pub fn is_own(&self) -> bool {
        self.runtime.as_deref() == Some(WEB_VIEW)
    }

    /// An agent works in this tab without asking for it to be shown.
    fn is_background(&self) -> bool {
        self.on_server() && self.reveal == Some(false)
    }
}

/// What the view has to do after an event.
#[derive(Debug, Default, PartialEq)]
pub enum Outcome {
    #[default]
    Ignored,
    Changed,
    /// The page moved to this address, which belongs in the history.
    Visited {
        url: String,
        title: Option<String>,
        profile: Option<String>,
    },
    /// The server restarted or events were missed: ask for the list again.
    Stale,
}

#[derive(Default)]
pub struct Tabs {
    sessions: Vec<Session>,
    active: Option<TabId>,
    epoch: Option<String>,
    revision: u64,
    /// Closed here, and still listed by the server until it answers.
    closing: HashSet<TabId>,
    /// A popup's tab can be named before the server lists it.
    wanted: Option<TabId>,
}

impl Tabs {
    pub fn visible(&self) -> impl Iterator<Item = &Session> {
        self.sessions.iter().filter(|s| !s.is_background() && !self.closing.contains(&s.tab_id))
    }

    pub fn active(&self) -> Option<&Session> {
        let id = self.active.as_ref()?;
        self.visible().find(|session| session.tab_id == *id)
    }

    pub fn get(&self, tab: &str) -> Option<&Session> {
        self.sessions.iter().find(|session| &*session.tab_id == tab)
    }

    pub fn select(&mut self, tab: &TabId) {
        if self.visible().any(|session| session.tab_id == *tab) {
            self.active = Some(tab.clone());
        } else {
            self.wanted = Some(tab.clone());
        }
    }

    pub fn list(&mut self, reply: &Value) {
        let epoch = reply["serverEpoch"].as_str().map(str::to_owned);
        let revision = reply["revision"].as_u64().unwrap_or_default();
        if self.epoch != epoch {
            self.sessions.retain(Session::is_own);
            self.closing.clear();
        } else if revision < self.revision {
            return;
        }
        (self.epoch, self.revision) = (epoch, revision);
        let listed = reply["sessions"].as_array().map(Vec::as_slice).unwrap_or_default();
        let sessions = listed.iter().filter_map(|raw| Session::deserialize(raw).ok());
        self.sessions = sessions
            .map(|session| match self.get(&session.tab_id) {
                Some(known) if known.updated_at > session.updated_at => known.clone(),
                _ => session,
            })
            .chain(self.sessions.iter().filter(|session| session.is_own()).cloned())
            .collect();
        self.settle_active();
    }

    /// Adds a tab of this app's own and shows it.
    pub fn open_own(&mut self, session: Session) {
        self.active = Some(session.tab_id.clone());
        self.sessions.push(Session { runtime: Some(WEB_VIEW.into()), ..session });
    }

    pub fn own_mut(&mut self, tab: &str) -> Option<&mut Session> {
        self.sessions.iter_mut().find(|session| session.is_own() && &*session.tab_id == tab)
    }

    /// The answer to a call that opened or changed a tab, which can beat its event here.
    pub fn answered(&mut self, snapshot: &Value, activate: bool) {
        let Ok(session) = Session::deserialize(snapshot) else {
            return;
        };
        let tab = session.tab_id.clone();
        self.put(session);
        if activate {
            self.select(&tab);
        }
    }

    pub fn event(&mut self, event: &Value) -> Outcome {
        let epoch = event["serverEpoch"].as_str();
        if self.epoch.as_deref() != epoch {
            return Outcome::Stale;
        }
        let revision = event["revision"].as_u64().unwrap_or_default();
        if revision < self.revision {
            return Outcome::Ignored;
        }
        self.revision = revision;
        let Some(tab) = event["tabId"].as_str().map(TabId::from) else {
            return Outcome::Ignored;
        };
        match event["type"].as_str() {
            Some("closed") => {
                self.remove(&tab);
                self.closing.remove(&tab);
                Outcome::Changed
            }
            Some("failed") => self.failed(&tab, event),
            Some(kind @ ("opened" | "navigated" | "resized")) => {
                let Ok(session) = Session::deserialize(&event["snapshot"]) else {
                    return Outcome::Ignored;
                };
                let before = self.get(&tab).cloned();
                let shown = kind == "opened" && !session.is_background();
                let asked = session.reveal_request.clone().filter(|request| request.force);
                let asked_again = asked.is_some()
                    && before.as_ref().is_none_or(|before| before.reveal_request != asked);
                self.put(session);
                if shown || asked_again || self.wanted.as_ref() == Some(&tab) {
                    self.wanted = None;
                    self.active = Some(tab.clone());
                }
                self.settle_active();
                self.visit(before.as_ref(), &tab)
            }
            _ => Outcome::Ignored,
        }
    }

    fn visit(&self, before: Option<&Session>, tab: &str) -> Outcome {
        let Some(now) = self.get(tab) else {
            return Outcome::Changed;
        };
        match (&now.nav_status, before.map(|before| &before.nav_status)) {
            (status, Some(before)) if status == before => Outcome::Changed,
            (Nav::Success { url, .. }, _) => Outcome::Visited {
                url: url.clone(),
                title: now.title().map(str::to_owned),
                profile: now.profile_id.clone(),
            },
            _ => Outcome::Changed,
        }
    }

    fn failed(&mut self, tab: &str, event: &Value) -> Outcome {
        let mut status = event.clone();
        status["_tag"] = "LoadFailed".into();
        let (Some(session), Ok(nav)) =
            (self.sessions.iter_mut().find(|s| &*s.tab_id == tab), Nav::deserialize(&status))
        else {
            return Outcome::Ignored;
        };
        session.nav_status = nav;
        for (field, name) in
            [(&mut session.can_go_back, "canGoBack"), (&mut session.can_go_forward, "canGoForward")]
        {
            *field = event[name].as_bool().unwrap_or(*field);
        }
        if let Some(at) = event["createdAt"].as_str() {
            session.updated_at = at.into();
        }
        Outcome::Changed
    }

    fn put(&mut self, session: Session) {
        match self.sessions.iter_mut().find(|known| known.tab_id == session.tab_id) {
            Some(known) if known.updated_at > session.updated_at => {}
            Some(known) => *known = session,
            None => self.sessions.push(session),
        }
    }

    /// Hides a tab until the server confirms it is closed.
    pub fn close(&mut self, tab: &TabId) {
        let next = self.after(tab);
        self.closing.insert(tab.clone());
        if self.active.as_ref() == Some(tab) {
            self.active = next;
        }
    }

    pub fn close_failed(&mut self, tab: &TabId) {
        self.closing.remove(tab);
        self.settle_active();
    }

    pub fn remove(&mut self, tab: &TabId) {
        let next = self.after(tab);
        self.sessions.retain(|session| session.tab_id != *tab);
        if self.active.as_ref() == Some(tab) {
            self.active = next;
        }
    }

    /// The tab to show when `tab` goes: the one that opened it, else the one used last.
    fn after(&self, tab: &TabId) -> Option<TabId> {
        let opener = self.get(tab).and_then(|session| session.opener_tab_id.as_ref());
        let others = || self.visible().filter(|session| session.tab_id != *tab);
        others()
            .find(|session| Some(&session.tab_id) == opener)
            .or_else(|| others().max_by(|a, b| a.updated_at.cmp(&b.updated_at)))
            .map(|session| session.tab_id.clone())
    }

    fn settle_active(&mut self) {
        if self.active().is_none() {
            let latest = self.visible().max_by(|a, b| a.updated_at.cmp(&b.updated_at));
            self.active = latest.map(|session| session.tab_id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn snapshot(tab: &str, at: u32, more: Value) -> Value {
        let mut snapshot = json!({
            "threadId": "t", "tabId": tab, "runtime": "server",
            "navStatus": { "_tag": "Success", "url": format!("http://{tab}.test/"), "title": "" },
            "canGoBack": false, "canGoForward": false, "updatedAt": format!("2026-01-01T00:00:{at:02}Z"),
        });
        for (key, value) in more.as_object().into_iter().flatten() {
            snapshot[key] = value.clone();
        }
        snapshot
    }

    fn event(kind: &str, revision: u64, snapshot: &Value) -> Value {
        json!({
            "type": kind, "tabId": snapshot["tabId"], "serverEpoch": "a", "revision": revision,
            "createdAt": snapshot["updatedAt"], "snapshot": snapshot,
        })
    }

    fn listed(sessions: &[Value]) -> Tabs {
        let mut tabs = Tabs::default();
        tabs.list(&json!({ "sessions": sessions, "serverEpoch": "a", "revision": 5 }));
        tabs
    }

    fn active(tabs: &Tabs) -> Option<&str> {
        tabs.active().map(|session| &*session.tab_id)
    }

    #[test]
    fn events_from_another_server_run_ask_for_the_list_again() {
        let mut tabs = listed(&[]);
        let mut opened = event("opened", 6, &snapshot("one", 1, json!({})));
        opened["serverEpoch"] = "b".into();
        assert_eq!(tabs.event(&opened), Outcome::Stale);
        assert_eq!(
            tabs.event(&event("opened", 4, &snapshot("one", 1, json!({})))),
            Outcome::Ignored
        );
        assert_eq!(active(&tabs), None);
    }

    #[test]
    fn a_closed_tab_stays_hidden_and_gives_way_to_its_opener() {
        let mut tabs = listed(&[
            snapshot("one", 1, json!({})),
            snapshot("two", 9, json!({})),
            snapshot("popup", 10, json!({ "openerTabId": "one" })),
        ]);
        assert_eq!(active(&tabs), Some("popup"));
        tabs.close(&"popup".into());
        assert_eq!(active(&tabs), Some("one"));
        tabs.event(&event("navigated", 6, &snapshot("popup", 11, json!({}))));
        assert_eq!(tabs.visible().count(), 2);
        tabs.close_failed(&"popup".into());
        assert_eq!(tabs.visible().count(), 3);
    }

    #[test]
    fn an_agents_background_tab_shows_once_it_asks() {
        let mut tabs = listed(&[snapshot("one", 1, json!({}))]);
        tabs.event(&event("opened", 6, &snapshot("quiet", 2, json!({ "reveal": false }))));
        assert_eq!((active(&tabs), tabs.visible().count()), (Some("one"), 1));
        let asked = json!({ "reveal": true, "revealRequest": { "id": "r", "force": true } });
        tabs.event(&event("navigated", 7, &snapshot("quiet", 3, asked)));
        assert_eq!(active(&tabs), Some("quiet"));
    }

    #[test]
    fn a_failure_keeps_the_tab_and_a_late_snapshot_does_not_undo_it() {
        let mut tabs = listed(&[snapshot("one", 1, json!({}))]);
        tabs.event(&json!({
            "type": "failed", "tabId": "one", "serverEpoch": "a", "revision": 6,
            "createdAt": "2026-01-01T00:00:05Z", "url": "http://one.test/", "title": "",
            "code": -102, "description": "net::ERR_CONNECTION_REFUSED",
        }));
        tabs.answered(&snapshot("one", 2, json!({})), false);
        assert!(matches!(tabs.active().unwrap().nav_status, Nav::LoadFailed { code: -102, .. }));
    }

    #[test]
    fn a_tab_of_the_apps_own_outlives_the_servers_list() {
        let mut tabs = listed(&[snapshot("one", 1, json!({}))]);
        let mine = Session { tab_id: "mine".into(), ..Session::default() };
        tabs.open_own(Session { updated_at: "2026-01-01T00:00:02Z".into(), ..mine });
        tabs.list(&json!({ "sessions": [], "serverEpoch": "a", "revision": 6 }));
        assert_eq!((active(&tabs), tabs.visible().count()), (Some("mine"), 1));
        tabs.list(&json!({
            "sessions": [snapshot("two", 9, json!({}))], "serverEpoch": "b", "revision": 1,
        }));
        assert_eq!((active(&tabs), tabs.visible().count()), (Some("mine"), 2));
        assert!(tabs.own_mut("two").is_none());
        tabs.remove(&"mine".into());
        assert_eq!(active(&tabs), Some("two"));
    }

    #[test]
    fn a_popup_named_early_is_selected_when_it_arrives() {
        let mut tabs = listed(&[snapshot("one", 1, json!({}))]);
        tabs.select(&"later".into());
        assert_eq!(active(&tabs), Some("one"));
        tabs.event(&event("navigated", 6, &snapshot("later", 2, json!({}))));
        assert_eq!(active(&tabs), Some("later"));
    }
}

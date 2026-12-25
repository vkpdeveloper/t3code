//! What a client may do, in the order and words the permission lists use.

use t3_prefs::Translator;

pub struct Scope {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    /// What handing it out means beyond the description.
    pub warning: Option<&'static str>,
}

const fn scope(id: &'static str, title: &'static str, description: &'static str) -> Scope {
    Scope { id, title, description, warning: None }
}

const fn risky(scope: Scope, warning: &'static str) -> Scope {
    Scope { warning: Some(warning), ..scope }
}

pub static SCOPES: [Scope; 17] = [
    scope(
        "orchestration:read",
        "View environment",
        "Read threads, status, checkpoints, and configuration.",
    ),
    scope("orchestration:operate", "Operate tasks", "Start, update, and stop tasks."),
    scope(
        "settings:write",
        "Change environment settings",
        "Edit environment preferences and keybindings.",
    ),
    scope(
        "providers:manage",
        "Manage providers",
        "Configure, install, sign in to, and update providers and usage sources.",
    ),
    scope(
        "environment:maintain",
        "Maintain environment",
        "Update the server and control environment processes.",
    ),
    scope(
        "preview:operate",
        "Control previews",
        "Open browser previews and host browser automation.",
    ),
    scope(
        "diagnostics:read",
        "View diagnostics and usage",
        "Read process diagnostics, resource history, and usage totals.",
    ),
    scope("terminal:read", "View terminals", "Read existing terminal output and status."),
    risky(
        scope(
            "terminal:operate",
            "Use terminals",
            "Create terminals and send input to running shells.",
        ),
        "Terminal commands can read or change files within the server account’s permissions.",
    ),
    scope(
        "source-control:write",
        "Change source control",
        "Commit, push, manage branches and repositories, and change pull requests.",
    ),
    scope(
        "filesystem:read",
        "Read files",
        "Browse host files, search workspaces, and inspect local changes.",
    ),
    scope("filesystem:write", "Write files", "Edit workspace files and save plans to disk."),
    scope("access:read", "View access", "Inspect pairing links and authorized clients."),
    risky(
        scope("access:write", "Manage access", "Issue and revoke credentials for other clients."),
        "This client can create or revoke access for other devices.",
    ),
    scope("relay:read", "View relay", "Inspect managed relay connectivity."),
    scope("relay:write", "Manage relay", "Update relay preferences or unlink T3 Connect."),
    risky(
        scope(
            "relay:configure",
            "Configure relay (admin)",
            "Set up or replace T3 Connect, including its trusted pairing credential issuer.",
        ),
        "This client can change who can issue pairing credentials.",
    ),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Preset {
    ReadOnly,
    Standard,
}

impl Preset {
    fn has(self, scope: &str) -> bool {
        match self {
            Self::Standard => scope != "relay:configure",
            Self::ReadOnly => {
                ["orchestration:read", "filesystem:read", "diagnostics:read", "terminal:read"]
                    .contains(&scope)
            }
        }
    }

    /// The preset cut to what the session may hand out.
    pub fn scopes(self, held: &[String]) -> Vec<String> {
        let known = SCOPES.iter().map(|scope| scope.id).filter(|scope| self.has(scope));
        known.filter(|scope| has(held, scope)).map(str::to_owned).collect()
    }

    /// The preset `picked` amounts to, if any.
    pub fn matching(picked: &[String], held: &[String]) -> Option<Self> {
        [Self::Standard, Self::ReadOnly].into_iter().find(|preset| {
            let scopes = preset.scopes(held);
            !scopes.is_empty() && same(&scopes, picked)
        })
    }
}

pub fn has(scopes: &[String], scope: &str) -> bool {
    scopes.iter().any(|held| held == scope)
}

pub fn same(left: &[String], right: &[String]) -> bool {
    left.len() == right.len() && left.iter().all(|scope| has(right, scope))
}

/// Using terminals comes with seeing them, so that a shell is never started out of sight.
pub fn toggle(picked: &mut Vec<String>, scope: &str, on: bool) {
    const SEE: &str = "terminal:read";
    const USE: &str = "terminal:operate";
    picked.retain(|other| other != scope && (on || scope != SEE || other != USE));
    if on {
        picked.push(scope.to_owned());
        if scope == USE && !has(picked, SEE) {
            picked.push(SEE.to_owned());
        }
    }
}

/// What a grant amounts to, in a word.
pub fn summary(tr: &Translator, granted: &[String]) -> String {
    let all: Vec<String> = SCOPES.iter().map(|scope| scope.id.to_owned()).collect();
    if all.iter().all(|scope| has(granted, scope)) {
        return tr.t_in("a client with every permission", "Full", &[]);
    }
    let known: Vec<String> = all.iter().filter(|scope| has(granted, scope)).cloned().collect();
    match Preset::matching(&known, &all) {
        Some(Preset::Standard) => tr.t_in("standard permission preset", "Standard", &[]),
        Some(Preset::ReadOnly) => tr.t("Read only", &[]),
        None => tr.t_in("permissions that match no preset", "Custom", &[]),
    }
}

/// A session's grant from `GET /api/auth/session`. Servers from before `permissions` grant the
/// newer scopes through the older ones they grew out of.
pub fn from_session(session: &serde_json::Value) -> Vec<String> {
    let list = |key: &str| -> Option<Vec<String>> {
        let scopes = session.get(key)?.as_array()?;
        Some(scopes.iter().filter_map(|scope| scope.as_str().map(str::to_owned)).collect())
    };
    if session["authenticated"] != true {
        return Vec::new();
    }
    if let Some(permissions) = list("permissions") {
        return permissions;
    }
    let scopes = list("scopes").unwrap_or_default();
    let old_server = session["auth"]["serverUpdateScope"].is_null();
    let parent = |scope: &str| match scope {
        "filesystem:read" | "diagnostics:read" => "orchestration:read",
        "settings:write"
        | "providers:manage"
        | "environment:maintain"
        | "preview:operate"
        | "source-control:write"
        | "filesystem:write" => "orchestration:operate",
        "terminal:read" => "terminal:operate",
        _ => "",
    };
    let granted = |id: &&str| has(&scopes, id) || (old_server && has(&scopes, parent(id)));
    SCOPES.iter().map(|scope| scope.id).filter(granted).map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn all() -> Vec<String> {
        SCOPES.iter().map(|scope| scope.id.to_owned()).collect()
    }

    #[test]
    fn terminals_are_used_only_where_they_are_seen() {
        let mut picked = vec!["orchestration:read".to_owned()];
        toggle(&mut picked, "terminal:operate", true);
        assert_eq!(picked, ["orchestration:read", "terminal:operate", "terminal:read"]);
        toggle(&mut picked, "terminal:read", false);
        assert_eq!(picked, ["orchestration:read"]);
    }

    #[test]
    fn a_preset_is_cut_to_what_the_session_holds() {
        let held = vec!["orchestration:read".to_owned(), "terminal:read".to_owned()];
        assert_eq!(Preset::ReadOnly.scopes(&held), held);
        assert_eq!(Preset::matching(&held, &held), Some(Preset::Standard));
        assert_eq!(
            Preset::matching(&Preset::ReadOnly.scopes(&all()), &all()),
            Some(Preset::ReadOnly)
        );
        assert_eq!(Preset::matching(&held, &all()), None);
        assert_eq!(Preset::matching(&[], &[]), None);
    }

    #[test]
    fn old_servers_grant_newer_scopes_through_their_parents() {
        let old = json!({ "authenticated": true, "scopes": ["orchestration:read"], "auth": {} });
        assert_eq!(
            from_session(&old),
            ["orchestration:read", "diagnostics:read", "filesystem:read"]
        );
        let new = json!({
            "authenticated": true,
            "scopes": ["orchestration:read"],
            "permissions": [],
        });
        assert!(from_session(&new).is_empty());
        assert!(
            from_session(&json!({ "authenticated": false, "scopes": ["access:read"] })).is_empty()
        );
    }
}

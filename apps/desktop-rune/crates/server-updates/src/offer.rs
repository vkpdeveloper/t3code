//! What can be done about a server that is behind.

use serde_json::Value;
use t3_core::App;
use t3_prefs::{server, t};

use crate::version::crosses_track;
use crate::{Behind, behind, servers};

#[derive(Clone, Debug, PartialEq)]
pub enum Offer {
    /// It updates itself when asked. `closes_app` is a server inside a desktop app, which closes
    /// and opens again.
    Update { closes_app: bool },
    /// The same, but this app may not ask, or does not know yet whether it may.
    NotAllowed,
    /// Somebody has to run `command` there. `updates` is false when it only starts a newer copy.
    Command { command: String, updates: bool },
    /// Nothing can be done from here, and this is why.
    Told(String),
}

pub fn offer(app: &App, environment: &str) -> Option<Offer> {
    let behind = behind(app, environment)?;
    let config = server::config(app, environment)?;
    let policy = config.get("managedPolicy");
    if let Some(policy) = policy.filter(|it| it["limits"]["updates"]["mode"] == "off") {
        let organization = policy["organization"].as_str().unwrap_or_default();
        let args = [("organization", organization.into())];
        return Some(Offer::Told(t(app, "{organization} manages T3 Code updates.", &args)));
    }
    let may = servers(app)?.may_update.get(environment).copied().unwrap_or_default();
    let offer = by_capability(&behind, &config.get("environment")?["capabilities"], may);
    Some(match offer {
        Offer::Told(words) => Offer::Told(t(app, &words, &[])),
        offer => offer,
    })
}

fn by_capability(behind: &Behind, can: &Value, may: bool) -> Offer {
    let Some(method) = can["serverSelfUpdate"].as_str() else {
        let (command, updates) = command(&behind.app, &can["serverInstallation"]);
        return Offer::Command { command, updates };
    };
    let closes_app = method == "desktop-managed";
    if closes_app && can["desktopAppUpdate"] != true {
        let words = "Update the desktop app on that machine to update this server.";
        return Offer::Told(words.into());
    }
    if crosses_track(&behind.server, &behind.app) {
        return Offer::Told("Switch tracks in About → Update track".into());
    }
    if may { Offer::Update { closes_app } } else { Offer::NotAllowed }
}

/// What to run on the server's machine, and whether it updates the install there.
fn command(version: &str, install: &Value) -> (String, bool) {
    let quoted = |key: &str| {
        format!("'{}'", install[key].as_str().unwrap_or_default().replace('\'', "'\\''"))
    };
    let runner = match install["kind"].as_str() {
        Some("npm-global") => {
            let prefix = quoted("prefix");
            return (format!("npm install --global --prefix {prefix} t3@{version}"), true);
        }
        Some("t3-launcher") => {
            let (launcher, base) = (quoted("launcher"), quoted("baseDir"));
            return (format!("{launcher} update --base-dir {base} {version}"), true);
        }
        Some("pnpm-dlx") => "pnpm dlx",
        Some("bunx") => "bunx",
        _ => "npx",
    };
    (format!("{runner} t3@{version}"), false)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn offer(can: Value, may: bool) -> Offer {
        by_capability(&Behind { server: "0.1.9".into(), app: "0.2.0".into() }, &can, may)
    }

    #[test]
    fn a_server_that_cannot_update_itself_gets_the_command_for_its_install() {
        let command = |install: Value| match offer(json!({ "serverInstallation": install }), true) {
            Offer::Command { command, updates } => (command, updates),
            other => panic!("{other:?}"),
        };
        assert_eq!(command(json!(null)), ("npx t3@0.2.0".into(), false));
        assert_eq!(
            command(json!({ "kind": "npm-global", "prefix": "/home/o'neil/.npm" })),
            ("npm install --global --prefix '/home/o'\\''neil/.npm' t3@0.2.0".into(), true)
        );
    }

    #[test]
    fn it_is_offered_only_where_it_can_work() {
        let service = json!({ "serverSelfUpdate": "boot-service" });
        assert_eq!(offer(service.clone(), true), Offer::Update { closes_app: false });
        assert_eq!(offer(service.clone(), false), Offer::NotAllowed);
        let desktop = json!({ "serverSelfUpdate": "desktop-managed" });
        assert!(matches!(offer(desktop, true), Offer::Told(_)));
        let desktop = json!({ "serverSelfUpdate": "desktop-managed", "desktopAppUpdate": true });
        assert_eq!(offer(desktop, true), Offer::Update { closes_app: true });
        let nightly = Behind { server: "0.1.9".into(), app: "0.2.0-nightly.20261201.4".into() };
        assert!(matches!(by_capability(&nightly, &service, true), Offer::Told(_)));
    }
}

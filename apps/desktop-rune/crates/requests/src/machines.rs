//! Which machine a link request means, and where that machine can be reached.

use serde_json::Value;
use t3_core::App;
use t3_prefs::server;

/// A machine this app knows, which an environment could be linked to.
#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    pub environment: String,
    pub label: String,
    /// Where other machines reach it, best first.
    pub urls: Vec<String>,
}

/// Every machine but the one that asks.
pub fn known(app: &App, asking: &str) -> Vec<Machine> {
    let others = app.environments.iter().filter(|(id, _)| &***id != asking);
    let machines = others.map(|(id, environment)| {
        let endpoints = server::config(app, id).and_then(|config| config.get("directEndpoints"));
        let direct = endpoints.and_then(Value::as_array).into_iter().flatten();
        let direct = direct.filter_map(|endpoint| endpoint["httpBaseUrl"].as_str());
        let mut urls: Vec<String> = Vec::new();
        for url in direct.chain([environment.http_base.as_str()]) {
            if !is_loopback(url) && !urls.iter().any(|known| known == url) {
                urls.push(url.to_owned());
            }
        }
        Machine { environment: id.to_string(), label: environment.label.clone(), urls }
    });
    let mut machines: Vec<Machine> = machines.collect();
    machines.sort_by(|a, b| (&a.label, &a.environment).cmp(&(&b.label, &b.environment)));
    machines
}

/// Scheme, host and port of an http address, which is where a pairing code would go.
pub fn origin(url: &str) -> Option<String> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let default = match scheme.as_str() {
        "http" => ":80",
        "https" => ":443",
        _ => return None,
    };
    let host = rest.split(['/', '?', '#', '\\']).next()?.to_ascii_lowercase();
    // "https://known.example@elsewhere" goes elsewhere: refuse it rather than show it wrong.
    let odd = |c: char| c == '@' || c == '%' || c.is_whitespace() || c.is_control();
    let host = host.strip_suffix(default).unwrap_or(&host);
    (!host.is_empty() && !host.starts_with(':') && !host.contains(odd))
        .then(|| format!("{scheme}://{host}"))
}

pub fn is_loopback(url: &str) -> bool {
    let Some(origin) = origin(url) else { return true };
    let host = origin.split_once("://").map_or("", |(_, host)| host);
    let name = match host.strip_prefix('[') {
        Some(six) => six.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    name == "localhost"
        || name.ends_with(".localhost")
        || name.starts_with("127.")
        || matches!(name, "::1" | "0.0.0.0" | "::")
}

/// How well a machine's name fits what the agent called it, 0 best. Nothing in common is 4.
fn rank(label: &str, hint: &str) -> u8 {
    let plain = |words: &str| {
        let words = words.trim().to_lowercase();
        let article = ["my ", "our ", "the "].iter().find_map(|it| words.strip_prefix(it));
        article.map_or(words.clone(), |rest| rest.trim().to_owned())
    };
    let (label, hint) = (plain(label), plain(hint));
    if label.is_empty() || hint.is_empty() {
        return 4;
    }
    if label == hint {
        0
    } else if label.starts_with(&hint) {
        1
    } else if label.contains(&hint) {
        2
    } else if hint.split_whitespace().any(|word| word == label) {
        3
    } else {
        4
    }
}

pub fn by_hint(mut machines: Vec<Machine>, hint: Option<&str>) -> Vec<Machine> {
    if let Some(hint) = hint {
        machines.sort_by_key(|machine| rank(&machine.label, hint));
    }
    machines
}

/// What a request is about before the person picks anything.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Machine(String),
    /// An address that is not one known machine's.
    Address(String),
    Unknown,
}

/// `machines` must be sorted with [`by_hint`].
pub fn target(
    machines: &[Machine],
    environment: Option<&str>,
    url: Option<&str>,
    hint: Option<&str>,
) -> Target {
    if let Some(url) = url.map(str::trim).filter(|url| !url.is_empty()) {
        let at = origin(url);
        let here = |machine: &&Machine| {
            at.is_some() && machine.urls.iter().any(|known| origin(known) == at)
        };
        let mut found = machines.iter().filter(here);
        return match (found.next(), found.next()) {
            (Some(machine), None) => Target::Machine(machine.environment.clone()),
            _ => Target::Address(url.to_owned()),
        };
    }
    let named = environment.and_then(|id| machines.iter().find(|it| it.environment == id));
    let guess = || {
        let best = machines.first()?;
        hint.is_some_and(|hint| rank(&best.label, hint) < 4).then_some(best)
    };
    match named.or_else(guess) {
        Some(machine) => Target::Machine(machine.environment.clone()),
        None => Target::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(id: &str, label: &str, url: &str) -> Machine {
        Machine { environment: id.into(), label: label.into(), urls: vec![url.into()] }
    }

    #[test]
    fn an_address_counts_as_a_machine_only_when_it_is_one() {
        let machines = [
            machine("a", "Studio", "https://studio.tail.ts.net/"),
            machine("b", "Shed", "http://10.0.0.4:3773"),
        ];
        let find = |url| target(&machines, Some("b"), Some(url), Some("studio"));
        assert_eq!(find("https://STUDIO.tail.ts.net:443/x"), Target::Machine("a".into()));
        for other in ["https://studio.tail.ts.net.evil.example", "http://studio.tail.ts.net"] {
            assert_eq!(find(other), Target::Address(other.into()));
        }
        assert_eq!(origin("https://studio.tail.ts.net@evil.example"), None);
        assert_eq!(target(&machines, Some("b"), None, Some("studio")), Target::Machine("b".into()));
    }

    #[test]
    fn a_hint_puts_the_closest_name_first() {
        let machines = [
            machine("a", "Old studio", "x"),
            machine("b", "Laptop", "x"),
            machine("c", "Studio", "x"),
        ];
        let sorted = by_hint(machines.to_vec(), Some("my Studio"));
        let ids: Vec<&str> = sorted.iter().map(|it| it.environment.as_str()).collect();
        assert_eq!(ids, ["c", "a", "b"]);
        assert_eq!(target(&sorted, None, None, Some("my Studio")), Target::Machine("c".into()));
        let sorted = by_hint(machines.to_vec(), Some("server"));
        assert_eq!(target(&sorted, None, None, Some("server")), Target::Unknown);
    }

    #[test]
    fn this_machine_is_not_an_address_for_others() {
        for url in ["http://localhost:3773", "http://127.0.0.1", "http://[::1]:80", "nonsense"] {
            assert!(is_loopback(url), "{url}");
        }
        assert!(!is_loopback("http://192.168.1.4:3773"));
    }
}

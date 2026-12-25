//! Finds hosts to offer from `~/.ssh/config` and `known_hosts`, reading them as OpenSSH does.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use super::SshTarget;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SshHostSource {
    Config,
    KnownHosts,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SshHost {
    pub target: SshTarget,
    pub source: SshHostSource,
}

/// Reads files, so call it off the UI thread.
pub fn discover(home: &Path) -> Vec<SshHost> {
    let folder = home.join(".ssh");
    let mut config = Config { home: home.to_owned(), ..Default::default() };
    config.read(&folder.join("config"), &[]);

    let mut found = BTreeMap::new();
    let mut names = HashSet::new();
    let mut destinations = HashSet::new();
    for alias in &config.aliases {
        let hostname = config.hostname(alias);
        let port = config.port(alias);
        for name in [Some(alias), hostname.as_ref()].into_iter().flatten() {
            names.insert(name.to_lowercase());
            destinations.insert((name.to_lowercase(), port));
        }
        let hostname = hostname.unwrap_or_else(|| alias.clone());
        let target = SshTarget { alias: alias.clone(), hostname, username: None, port: None };
        let host = SshHost { target, source: SshHostSource::Config };
        found.insert((alias.to_lowercase(), alias.clone(), None), host);
    }
    let known = std::fs::read_to_string(folder.join("known_hosts")).unwrap_or_default();
    for (hostname, port) in known_hosts(&known) {
        let name = hostname.to_lowercase();
        let covered = match port {
            // `ssh <host>` without a port uses the alias's own.
            None => names.contains(&name),
            Some(_) => {
                destinations.contains(&(name.clone(), port))
                    || destinations.contains(&(name.clone(), None))
            }
        };
        if !covered {
            let target = SshTarget { port, ..SshTarget::new(&hostname) };
            let host = SshHost { target, source: SshHostSource::KnownHosts };
            found.insert((name, hostname, port), host);
        }
    }
    found.into_values().collect()
}

/// Which hosts a block applies to. `None` is a `Match` block, which this reader cannot decide.
type Condition = Option<Vec<String>>;

#[derive(Clone, Copy, PartialEq)]
enum Key {
    Hostname,
    Port,
}

struct Rule {
    conditions: Vec<Condition>,
    /// `None` for a file that could set anything.
    key: Option<Key>,
    value: Option<String>,
}

#[derive(Default)]
struct Config {
    home: PathBuf,
    aliases: Vec<String>,
    rules: Vec<Rule>,
    visited: HashSet<PathBuf>,
}

/// The first rule that applies wins. An undecidable one before it leaves the value unknown.
enum Lookup {
    Unset,
    Unknown,
    Value(String),
}

impl Config {
    fn read(&mut self, path: &Path, outer: &[Condition]) {
        if !self.visited.insert(path.to_owned()) {
            self.rules.push(Rule { conditions: outer.to_vec(), key: None, value: None });
            return;
        }
        let Ok(text) = std::fs::read_to_string(path) else { return };
        let mut condition = Some(vec!["*".to_owned()]);
        for line in text.lines() {
            let Some((directive, args)) = parse_line(line) else { continue };
            let conditions = || {
                let mut all = outer.to_vec();
                all.push(condition.clone());
                all
            };
            match directive.as_str() {
                "host" => {
                    for alias in args.iter().flatten() {
                        if !alias.is_empty() && !is_pattern(alias) && !self.aliases.contains(alias)
                        {
                            self.aliases.push(alias.clone());
                        }
                    }
                    condition = args;
                }
                "match" => condition = None,
                "hostname" | "port" => {
                    let key = if directive == "port" { Key::Port } else { Key::Hostname };
                    let value = args.filter(|args| args.len() == 1).and_then(|mut args| args.pop());
                    let value = value.filter(|value| {
                        key == Key::Hostname || value.parse::<u16>().is_ok_and(|port| port > 0)
                    });
                    self.rules.push(Rule { conditions: conditions(), key: Some(key), value });
                }
                "include" => {
                    let conditions = conditions();
                    let mut unknown = args.is_none();
                    for pattern in args.into_iter().flatten() {
                        let other_home = pattern.starts_with('~') && !pattern.starts_with("~/");
                        if pattern.contains(['%', '[']) || pattern.contains("${") || other_home {
                            unknown = true;
                            continue;
                        }
                        let pattern = match pattern.strip_prefix("~/") {
                            Some(rest) => self.home.join(rest),
                            None => self.home.join(".ssh").join(&pattern),
                        };
                        for path in expand(&pattern) {
                            self.read(&path, &conditions);
                        }
                    }
                    if unknown {
                        self.rules.push(Rule { conditions, key: None, value: None });
                    }
                }
                _ => {}
            }
        }
    }

    fn lookup(&self, alias: &str, key: Key) -> Lookup {
        for rule in &self.rules {
            let other_key = rule.key.is_some_and(|other| other != key);
            let elsewhere =
                rule.conditions.iter().flatten().any(|patterns| !applies(alias, patterns));
            if other_key || elsewhere {
                continue;
            }
            return match &rule.value {
                Some(value) if rule.conditions.iter().all(Option::is_some) => {
                    Lookup::Value(value.clone())
                }
                _ => Lookup::Unknown,
            };
        }
        Lookup::Unset
    }

    fn hostname(&self, alias: &str) -> Option<String> {
        let Lookup::Value(value) = self.lookup(alias, Key::Hostname) else { return None };
        let plain = value.replace("%h", alias);
        (!plain.contains(['%', '$'])).then_some(plain)
    }

    /// `None` when it could be any port.
    fn port(&self, alias: &str) -> Option<u16> {
        match self.lookup(alias, Key::Port) {
            Lookup::Unset => Some(22),
            Lookup::Unknown => None,
            Lookup::Value(port) => port.parse().ok(),
        }
    }
}

/// A keyword, an optional `=`, then arguments with OpenSSH's quoting. The arguments are `None`
/// when a quote never ends.
fn parse_line(line: &str) -> Option<(String, Option<Vec<String>>)> {
    let line = line.trim_matches([' ', '\t', '\r', '\u{c}']);
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let end = line.find([' ', '\t', '=']).unwrap_or(line.len());
    let (directive, rest) = line.split_at(end);
    let rest = rest.trim_start_matches([' ', '\t']);
    let rest = rest.strip_prefix('=').unwrap_or(rest);

    let mut args = Vec::new();
    let mut token = None::<String>;
    let mut quote = None;
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('\\', Some(&next)) if "\"'\\".contains(next) || (quote.is_none() && next == ' ') => {
                token.get_or_insert_default().push(next);
                chars.next();
            }
            _ if quote == Some(c) => quote = None,
            _ if quote.is_some() => token.get_or_insert_default().push(c),
            ('"' | '\'', _) => {
                quote = Some(c);
                token.get_or_insert_default();
            }
            (' ' | '\t', _) => args.extend(token.take()),
            ('#', _) if token.is_none() => break,
            _ => token.get_or_insert_default().push(c),
        }
    }
    args.extend(token);
    Some((directive.to_lowercase(), quote.is_none().then_some(args)))
}

fn is_pattern(host: &str) -> bool {
    host.contains(['*', '?']) || host.starts_with('!')
}

fn applies(alias: &str, patterns: &[String]) -> bool {
    let mut matched = false;
    for pattern in patterns {
        let (negated, pattern) = match pattern.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, pattern.as_str()),
        };
        if glob(pattern.as_bytes(), alias.as_bytes()) {
            if negated {
                return false;
            }
            matched = true;
        }
    }
    matched
}

fn glob(pattern: &[u8], text: &[u8]) -> bool {
    match (pattern.split_first(), text.split_first()) {
        (None, _) => text.is_empty(),
        (Some((b'*', rest)), _) => {
            glob(rest, text) || text.split_first().is_some_and(|(_, tail)| glob(pattern, tail))
        }
        (Some((b'?', rest)), Some((_, tail))) => glob(rest, tail),
        (Some((p, rest)), Some((t, tail))) => p == t && glob(rest, tail),
        (Some(_), None) => false,
    }
}

/// The files an `Include` names, in byte order.
fn expand(pattern: &Path) -> Vec<PathBuf> {
    let has_wildcard = |path: &Path| path.to_string_lossy().contains(['*', '?']);
    let (Some(folder), Some(name)) = (pattern.parent(), pattern.file_name()) else {
        return vec![pattern.to_owned()];
    };
    if !has_wildcard(pattern) {
        return vec![pattern.to_owned()];
    }
    let name = name.to_string_lossy();
    let mut found: Vec<PathBuf> = expand(folder)
        .iter()
        .filter_map(|folder| std::fs::read_dir(folder).ok())
        .flatten()
        .flatten()
        .filter(|entry| {
            let entry = entry.file_name();
            let entry = entry.to_string_lossy();
            (!entry.starts_with('.') || name.starts_with('.'))
                && glob(name.as_bytes(), entry.as_bytes())
        })
        .map(|entry| entry.path())
        .collect();
    found.sort();
    found
}

/// Hashed names and patterns cannot be offered, so they are skipped.
fn known_hosts(text: &str) -> Vec<(String, Option<u16>)> {
    let mut hosts = Vec::new();
    for line in text.lines().map(str::trim) {
        let line = line.strip_prefix("@cert-authority").map_or(line, str::trim_start);
        let Some(field) = line.split_whitespace().next() else { continue };
        if field.starts_with(['#', '|', '@']) {
            continue;
        }
        for raw in field.split(',') {
            let host = match raw.strip_prefix('[').and_then(|raw| raw.split_once("]:")) {
                Some((name, port)) => match port.parse::<u16>() {
                    Ok(port @ 1..) => (name, Some(port)),
                    _ => continue,
                },
                None if raw.matches(':').count() == 1 => {
                    (raw.split(':').next().unwrap_or(raw), None)
                }
                None => (raw, None),
            };
            if !host.0.is_empty() && !is_pattern(host.0) {
                hosts.push((host.0.to_owned(), host.1));
            }
        }
    }
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offers_configured_and_known_hosts_once() {
        let home = std::env::temp_dir().join(format!("t3-ssh-{}", crate::random::hex::<8>()));
        let ssh = home.join(".ssh");
        std::fs::create_dir_all(ssh.join("conf.d")).unwrap();
        std::fs::write(
            ssh.join("config"),
            "Include conf.d/*.conf\n\
             Host studio \"my box\" *.lan !x\n  HostName=%h.example.com # home\n  Port 2222\n\
             Match user me\n  HostName other\n\
             Host late\n  User root\n",
        )
        .unwrap();
        std::fs::write(ssh.join("conf.d/a.conf"), "Host nas\n HostName 10.0.0.2\n").unwrap();
        std::fs::write(
            ssh.join("known_hosts"),
            "studio.example.com ssh-ed25519 A\n\
             [studio.example.com]:2222 ssh-ed25519 A\n\
             [studio.example.com]:99 ssh-ed25519 A\n\
             10.0.0.2,github.com ssh-ed25519 A\n\
             |1|hash= ssh-ed25519 A\n@revoked bad ssh-ed25519 A\n*.lan ssh-rsa A\n",
        )
        .unwrap();
        let hosts = discover(&home);
        std::fs::remove_dir_all(&home).unwrap();
        let shown: Vec<_> = hosts
            .iter()
            .map(|host| {
                (host.target.alias.as_str(), host.target.hostname.as_str(), host.target.port)
            })
            .collect();
        // `late` could match the undecidable block, so its real name stays unknown.
        assert_eq!(
            shown,
            [
                ("github.com", "github.com", None),
                ("late", "late", None),
                ("my box", "my box.example.com", None),
                ("nas", "10.0.0.2", None),
                ("studio", "studio.example.com", None),
                ("studio.example.com", "studio.example.com", Some(99)),
            ]
        );
    }
}

//! The addresses a pairing link can use.

use std::net::IpAddr;

use t3_core::App;
use t3_prefs::Translator;
use t3_prefs::server;

const HOSTED_APP: &str = "https://app.t3.codes";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    Lan,
    Tailnet,
    Vpn,
    Public,
}

/// One way for another device to reach the server, with the pairing link that uses it.
#[derive(Clone, Debug, PartialEq)]
pub struct Way {
    pub origin: String,
    pub label: String,
    pub detail: String,
    pub url: String,
}

/// Addresses that name the machine from elsewhere, the one this app uses first. Loopback ones
/// would send the other device to itself.
pub fn ways(app: &App, environment: &str, credential: &str) -> Vec<Way> {
    let own = app.environments.get(environment).map(|env| (env.http_base.as_str(), None));
    let known = server::config(app, environment).and_then(|config| config.get("directEndpoints"));
    let known = known
        .and_then(|list| list.as_array())
        .into_iter()
        .flatten()
        .filter_map(|known| Some((known["httpBaseUrl"].as_str()?, known["kind"].as_str())));
    resolve(&t3_prefs::tr(app), own.into_iter().chain(known), credential)
}

fn resolve<'a>(
    tr: &Translator,
    addresses: impl Iterator<Item = (&'a str, Option<&'a str>)>,
    credential: &str,
) -> Vec<Way> {
    let mut ways: Vec<Way> = Vec::new();
    for (address, kind) in addresses {
        let Some((origin, host)) = split(address) else { continue };
        if is_only_here(&host) || ways.iter().any(|way| way.origin == origin) {
            continue;
        }
        let secure = origin.starts_with("https:");
        let reach = if kind == Some("tailnet") { Reach::Tailnet } else { reach(&host) };
        let label = match reach {
            Reach::Lan => tr.t("LAN", &[]),
            Reach::Tailnet if secure => "Tailscale HTTPS".to_owned(),
            Reach::Tailnet => "Tailscale".to_owned(),
            Reach::Vpn => "VPN".to_owned(),
            Reach::Public => host,
        };
        let detail = match reach {
            _ if secure => "Opens the hosted app, no install needed",
            Reach::Lan => "Devices on the same network",
            Reach::Tailnet | Reach::Vpn => "Devices on your private network",
            Reach::Public => "Reachable from anywhere",
        };
        // The hosted app is served over HTTPS, so it cannot call a plain HTTP address.
        let url = if secure {
            format!("{HOSTED_APP}/pair?host={}#token={}", encode(&origin), encode(credential))
        } else {
            format!("{origin}/pair#token={}", encode(credential))
        };
        ways.push(Way { origin, label, detail: tr.t(detail, &[]), url });
    }
    ways
}

/// The origin and the bare host of an HTTP address.
fn split(address: &str) -> Option<(String, String)> {
    let (scheme, rest) = address.trim().split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit('@').next()?.to_ascii_lowercase();
    let host = match authority.strip_prefix('[') {
        Some(rest) => rest.split(']').next()?,
        None => authority.split(':').next()?,
    };
    let host = host.trim_end_matches('.').to_owned();
    (!host.is_empty()).then(|| (format!("{scheme}://{authority}"), host))
}

fn address(host: &str) -> Option<IpAddr> {
    host.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

pub fn is_loopback(url: &str) -> bool {
    split(url).is_none_or(|(_, host)| is_only_here(&host))
}

/// Loopback and "every interface" addresses mean the device that opens them.
fn is_only_here(host: &str) -> bool {
    host == "localhost"
        || host.ends_with(".localhost")
        || address(host).is_some_and(|ip| ip.is_loopback() || ip.is_unspecified())
}

fn reach(host: &str) -> Reach {
    if host.ends_with(".ts.net") {
        return Reach::Tailnet;
    }
    match address(host) {
        Some(IpAddr::V4(ip)) => match ip.octets() {
            // Tailscale's range, which other private networks use too.
            [100, 64..=127, ..] => Reach::Vpn,
            _ if ip.is_private() || ip.is_link_local() => Reach::Lan,
            _ => Reach::Public,
        },
        Some(IpAddr::V6(ip)) => match ip.segments() {
            [0xfd7a, 0x115c, 0xa1e0, ..] => Reach::Tailnet,
            _ if ip.is_unique_local() || ip.is_unicast_link_local() => Reach::Lan,
            _ => Reach::Public,
        },
        None if !host.contains('.') || host.ends_with(".local") || host.ends_with(".lan") => {
            Reach::Lan
        }
        None => Reach::Public,
    }
}

fn encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                encoded.push(byte as char);
            }
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_another_device_can_open_are_shared() {
        let tr = Translator::load("en", Default::default());
        let addresses = [
            ("http://127.0.0.1:3773/", None),
            ("http://[::1]:3773", None),
            ("http://0.0.0.0:3773", None),
            ("http://thread.localhost:3773", None),
            ("t3code://app", None),
            ("http://192.168.1.5:3773/", None),
            ("http://192.168.1.5:3773", Some("lan")),
            ("http://100.101.1.2:3773", Some("tailnet")),
            ("http://100.101.1.3:3773", None),
            ("https://box.tail.ts.net/", None),
            ("http://t3.example.com", None),
        ];
        let ways = resolve(&tr, addresses.into_iter(), "ab c");
        let seen: Vec<_> = ways.iter().map(|way| (way.label.as_str(), way.url.as_str())).collect();
        assert_eq!(
            seen,
            [
                ("LAN", "http://192.168.1.5:3773/pair#token=ab%20c"),
                ("Tailscale", "http://100.101.1.2:3773/pair#token=ab%20c"),
                ("VPN", "http://100.101.1.3:3773/pair#token=ab%20c"),
                (
                    "Tailscale HTTPS",
                    "https://app.t3.codes/pair?host=https%3A%2F%2Fbox.tail.ts.net#token=ab%20c"
                ),
                ("t3.example.com", "http://t3.example.com/pair#token=ab%20c"),
            ]
        );
    }
}

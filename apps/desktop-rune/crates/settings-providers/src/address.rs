//! The parts of a web address that settings are checked by.

pub struct Address<'a> {
    /// With the port, when it has one.
    pub host: String,
    pub name: String,
    pub port: Option<&'a str>,
    pub has_login: bool,
    pub has_query: bool,
}

/// `None` for anything but a http or https address with a host.
pub fn parse(url: &str) -> Option<Address<'_>> {
    let (scheme, rest) = url.trim().split_once("://")?;
    if !["http", "https"].iter().any(|known| scheme.eq_ignore_ascii_case(known)) {
        return None;
    }
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (authority, after) = rest.split_at(end);
    let (login, host) =
        authority.rsplit_once('@').map_or((None, authority), |(login, host)| (Some(login), host));
    let (name, port) = match host.rsplit_once(':') {
        Some((name, port)) if !port.ends_with(']') => (name, Some(port)),
        _ => (host, None),
    };
    let port_ok = port.is_none_or(|port| port.is_empty() || port.parse::<u16>().is_ok());
    let name_ok = !name.is_empty() && !name.contains(|c: char| c.is_whitespace() || c == '\\');
    (port_ok && name_ok).then(|| Address {
        host: host.to_ascii_lowercase(),
        name: name.to_ascii_lowercase(),
        port: port.filter(|port| !port.is_empty()),
        has_login: login.is_some(),
        has_query: after.contains(['?', '#']),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_with_a_host_count() {
        let local = parse("http://localhost:11434/v1").unwrap();
        assert_eq!((local.name.as_str(), local.port), ("localhost", Some("11434")));
        assert_eq!(parse("https://Hub.example.ts.net").unwrap().host, "hub.example.ts.net");
        assert!(parse("https://me:pw@host/").unwrap().has_login);
        assert!(parse("https://host/v1?key=1").unwrap().has_query);
        assert_eq!(parse("http://[::1]:80/").unwrap().name, "[::1]");
        for wrong in ["", "localhost:80", "ftp://host", "https://", "http://a:b/"] {
            assert!(parse(wrong).is_none(), "{wrong}");
        }
    }
}

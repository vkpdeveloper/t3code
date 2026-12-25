//! What the address bar makes of typed text: an address to open or a search. Follows
//! `packages/shared/src/preview.ts`.

use std::net::IpAddr;

use t3_prefs::client::{BrowserSearchEngine, ClientSettings};
use url::{Host, Url};

const NON_WEB_SCHEMES: [&str; 14] = [
    "about",
    "blob",
    "chrome",
    "data",
    "file",
    "ftp",
    "javascript",
    "mailto",
    "sms",
    "ssh",
    "tel",
    "view-source",
    "ws",
    "wss",
];

/// The address is one the browser may not open.
#[derive(Debug, PartialEq, Eq)]
pub struct NotWeb;

pub fn search_template(settings: &ClientSettings) -> &str {
    match settings.browser_search_engine {
        BrowserSearchEngine::DuckDuckGo => "https://duckduckgo.com/?q=%s",
        BrowserSearchEngine::Google => "https://www.google.com/search?q=%s",
        BrowserSearchEngine::Bing => "https://www.bing.com/search?q=%s",
        BrowserSearchEngine::Brave => "https://search.brave.com/search?q=%s",
        BrowserSearchEngine::Kagi => "https://kagi.com/search?q=%s",
        BrowserSearchEngine::Ecosia => "https://www.ecosia.org/search?q=%s",
        BrowserSearchEngine::Custom => {
            let custom = settings.browser_custom_search_url.trim();
            if is_template(custom) { custom } else { "https://duckduckgo.com/?q=%s" }
        }
    }
}

fn is_template(template: &str) -> bool {
    let Some((_, rest)) = template.split_once("://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    template.contains("%s") && !authority.contains("%s") && parse_web(template).is_ok()
}

/// The page to open for what was typed.
pub fn resolve(input: &str, template: &str) -> Result<String, NotWeb> {
    let typed = input.trim();
    if typed.is_empty() {
        return Err(NotWeb);
    }
    if typed.contains("://") && scheme(typed).is_some() {
        return normalize(typed);
    }
    let search = || {
        let query: String = url::form_urlencoded::byte_serialize(typed.as_bytes()).collect();
        Ok(template.replace("%s", &query.replace('+', "%20")))
    };
    let address = typed.strip_prefix("//").unwrap_or(typed);
    let authority = address.split(['/', '?', '#']).next().unwrap_or_default();
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, host)| host);
    let (host, port) = split_port(host_port);

    if typed.contains(char::is_whitespace) {
        // "10.0.0.0/8 vs 172.16.0.0/12" is a search, "localhost/a b" is an address.
        let has_path = address.len() > authority.len() && !authority.contains('@');
        let local = is_localhost(host) || (port.is_some() && is_ip(host));
        return if has_path && local { normalize(typed).or_else(|_| search()) } else { search() };
    }
    if let Some(scheme) = scheme(typed) {
        if NON_WEB_SCHEMES.contains(&scheme.as_str()) {
            return Err(NotWeb);
        }
        if port.is_none() {
            // "std::vector" and "re:invent" are text, not schemes.
            return if matches!(scheme.as_str(), "http" | "https") {
                normalize(typed)
            } else {
                search()
            };
        }
    }
    let bare_email = address == authority
        && authority.split_once('@').is_some_and(|(user, _)| !user.contains(':'))
        && port.is_none()
        && !is_localhost(host)
        && !is_ip(host);
    let dotted = host.trim_end_matches('.').split('.').filter(|part| !part.is_empty()).count() > 1
        && !host.starts_with('.');
    if !bare_email && (port.is_some() || is_localhost(host) || is_ip(host) || dotted) {
        return normalize(typed).or_else(|_| search());
    }
    search()
}

/// Loopback addresses open over http, others over https, unless the text names one.
pub fn normalize(typed: &str) -> Result<String, NotWeb> {
    let typed = typed.trim();
    if typed.contains("://") {
        return parse_web(typed).map(String::from);
    }
    let bare = typed.strip_prefix("//").unwrap_or(typed);
    let url = parse_web(&format!("https://{bare}"))?;
    if is_local(&url) {
        return parse_web(&format!("http://{bare}")).map(String::from);
    }
    Ok(url.into())
}

fn parse_web(text: &str) -> Result<Url, NotWeb> {
    let url = Url::parse(text).map_err(|_| NotWeb)?;
    if matches!(url.scheme(), "http" | "https") && url.has_host() { Ok(url) } else { Err(NotWeb) }
}

/// Whether the page is on the machine the browser runs on.
pub fn is_local(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => is_localhost(name),
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_unspecified(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unspecified(),
        None => false,
    }
}

fn is_localhost(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host == "localhost" || host.ends_with(".localhost")
}

fn is_ip(host: &str) -> bool {
    host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>().is_ok()
}

fn split_port(host: &str) -> (&str, Option<u16>) {
    match host.rsplit_once(':') {
        Some((name, port)) if !name.is_empty() && !name.ends_with(':') => match port.parse() {
            Ok(port) if !name.contains(':') || name.ends_with(']') => (name, Some(port)),
            _ => (host, None),
        },
        _ => (host, None),
    }
}

fn scheme(text: &str) -> Option<String> {
    let (name, _) = text.split_once(':')?;
    let mut letters = name.chars();
    let valid = letters.next().is_some_and(|c| c.is_ascii_alphabetic())
        && letters.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    valid.then(|| name.to_ascii_lowercase())
}

/// The address without its user name and password, for places that show or remember it.
pub fn without_credentials(address: &str) -> String {
    let Ok(mut url) = Url::parse(address) else {
        return address.into();
    };
    let _ = url.set_username("");
    let _ = url.set_password(None);
    url.into()
}

/// `host[:port]` of an address, or the address itself when it has none.
pub fn host(address: &str) -> String {
    let parsed = Url::parse(address).ok();
    let host = parsed.as_ref().and_then(|url| {
        let host = url.host_str()?;
        Some(url.port().map_or(host.to_owned(), |port| format!("{host}:{port}")))
    });
    host.unwrap_or_else(|| address.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEARCH: &str = "https://search.test/?q=%s";

    fn open(text: &str) -> String {
        resolve(text, SEARCH).unwrap()
    }

    #[test]
    fn addresses_open_and_words_search() {
        assert_eq!(open("localhost:3000/a"), "http://localhost:3000/a");
        assert_eq!(open("0.0.0.0:80"), "http://0.0.0.0/");
        assert_eq!(open("[::1]:5173"), "http://[::1]:5173/");
        assert_eq!(open("app.localhost"), "http://app.localhost/");
        assert_eq!(open("example.com"), "https://example.com/");
        assert_eq!(open("//example.com/x"), "https://example.com/x");
        assert_eq!(open("devbox:8080"), "https://devbox:8080/");
        assert_eq!(open("http://example.com"), "http://example.com/");
        assert_eq!(open("localhost:3000/a b"), "http://localhost:3000/a%20b");
        for words in ["rust", "std::vector", "re:invent", "me@example.com", "a.b c"] {
            assert!(open(words).starts_with("https://search.test/?q="), "{words}");
        }
        assert_eq!(open("16:9/4:3 ratio"), "https://search.test/?q=16%3A9%2F4%3A3%20ratio");
        assert_eq!(
            open("10.0.0.0/8 vs 172.16.0.0/12"),
            "https://search.test/?q=10.0.0.0%2F8%20vs%20172.16.0.0%2F12"
        );
    }

    #[test]
    fn only_web_pages_open() {
        for address in
            ["file:///etc/passwd", "javascript:alert(1)", "data:text/html,x", "ws://a", ""]
        {
            assert_eq!(resolve(address, SEARCH), Err(NotWeb), "{address}");
        }
    }

    #[test]
    fn a_custom_search_needs_a_place_for_the_words() {
        assert!(is_template("https://find.test/?q=%s"));
        assert!(!is_template("https://find.test/"));
        assert!(!is_template("https://%s.test/"));
        assert!(!is_template("javascript:%s"));
    }

    #[test]
    fn remembered_addresses_hold_no_password() {
        assert_eq!(without_credentials("https://me:pw@a.test/x"), "https://a.test/x");
    }
}

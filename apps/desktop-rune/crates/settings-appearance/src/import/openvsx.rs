//! Open VSX, the public registry the community themes come from. Everything here blocks, so it
//! runs off the UI thread. What it sends is the search text and the names it was answered with.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use ureq::Agent;

use super::package;
use crate::theme::{Problem, Theme, fail};
use crate::vscode;

const HOST: &str = "https://open-vsx.org/";
const KB: u64 = 1024;
const MAX_PACKAGE: u64 = 20 * 1024 * KB;
const MAX_SEARCH: u64 = 512 * KB;
const MAX_JSON: u64 = 256 * KB;
const MAX_ICON: u64 = 1024 * KB;
const MAX_RESULTS: usize = 8;
const LICENSES: [&str; 9] = [
    "0BSD",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "CC0-1.0",
    "ISC",
    "MIT",
    "MPL-2.0",
    "Unlicense",
];

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Sort {
    #[default]
    Downloads,
    Rating,
    Newest,
    Relevance,
}

impl Sort {
    pub const ALL: [Self; 4] = [Self::Downloads, Self::Rating, Self::Newest, Self::Relevance];

    pub fn id(self) -> &'static str {
        match self {
            Self::Downloads => "downloadCount",
            Self::Rating => "rating",
            Self::Newest => "timestamp",
            Self::Relevance => "relevance",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Downloads => "Most downloaded",
            Self::Rating => "Best rated",
            Self::Newest => "Newest",
            Self::Relevance => "Most relevant",
        }
    }
}

/// An extension with colour themes this app may copy.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Extension {
    pub id: String,
    pub collection: String,
    pub name: String,
    pub publisher: String,
    pub description: String,
    pub downloads: u64,
    pub icon: Option<String>,
    pub source: Option<String>,
    pub version: String,
    pub license: String,
    manifest: String,
    checksum: String,
    package: String,
}

fn agent(timeout: Duration) -> Agent {
    let config = Agent::config_builder().https_only(true).timeout_global(Some(timeout));
    config.build().new_agent()
}

/// Downloads at most `limit` bytes.
fn get(
    agent: &Agent,
    url: &str,
    limit: u64,
    failed: &'static str,
    too_large: &'static str,
) -> Result<Vec<u8>, Problem> {
    let problem = |error: ureq::Error| match error {
        ureq::Error::Timeout(_) => Problem::new("Open VSX took too long to respond."),
        ureq::Error::BodyExceedsLimit(_) => Problem::new(too_large),
        _ => Problem::new(failed),
    };
    let mut reply = agent.get(url).call().map_err(problem)?;
    reply.body_mut().with_config().limit(limit).read_to_vec().map_err(problem)
}

pub(super) fn search(
    query: &str,
    sort: Sort,
    stopped: &AtomicBool,
) -> Result<Vec<Extension>, Problem> {
    let agent = agent(Duration::from_secs(10));
    let url = format!(
        "{HOST}api/-/search?query={}&category=Themes&sortBy={}&sortOrder=desc&size=16",
        encoded(query),
        sort.id(),
    );
    let failed = "Open VSX search is unavailable right now.";
    let too_large = "Open VSX returned an unexpectedly large response.";
    let found = get(&agent, &url, MAX_SEARCH, failed, too_large)?;
    let found: Value = serde_json::from_slice(&found)
        .map_err(|_| Problem::new("Open VSX returned an unreadable response."))?;
    let Some(found) = found.get("extensions").and_then(Value::as_array) else {
        return fail("Open VSX returned an unreadable search response.");
    };
    let word = |value: &Value, key| {
        value.get(key).and_then(Value::as_str).filter(|word| !word.is_empty()).map(str::to_owned)
    };
    let names: Vec<_> = found
        .iter()
        .filter_map(|value| Some((word(value, "namespace")?, word(value, "name")?)))
        .take(16)
        .collect();
    let details: Vec<Result<Option<Extension>, Problem>> = std::thread::scope(|scope| {
        let read = |(space, name): &(String, String)| {
            let agent = agent.clone();
            let url = format!("{HOST}api/{}/{}", encoded(space), encoded(name));
            scope.spawn(move || {
                if stopped.load(Ordering::Relaxed) { Ok(None) } else { detail(&agent, &url) }
            })
        };
        let running: Vec<_> = names.iter().map(read).collect();
        let lost = || fail("Open VSX theme details are unavailable.");
        running.into_iter().map(|thread| thread.join().unwrap_or_else(|_| lost())).collect()
    });
    if !names.is_empty() && details.iter().all(Result::is_err) {
        return fail("Open VSX theme details are unavailable right now.");
    }
    Ok(details.into_iter().flatten().flatten().take(MAX_RESULTS).collect())
}

/// `None` for an extension that is readable but cannot be used.
fn detail(agent: &Agent, url: &str) -> Result<Option<Extension>, Problem> {
    let failed = "Open VSX returned unreadable theme details.";
    let about = get(agent, url, MAX_JSON, failed, failed)?;
    let about: Value = serde_json::from_slice(&about).map_err(|_| Problem::new(failed))?;
    let extension = Extension::read(&about).ok_or_else(|| Problem::new(failed))?;
    if !LICENSES.contains(&extension.license.as_str()) {
        return Ok(None);
    }
    let manifest = get(agent, &extension.manifest, MAX_JSON, failed, failed)?;
    let manifest = object(&manifest).ok_or_else(|| Problem::new(failed))?;
    if contributions(&manifest).is_empty() || !has_license(&manifest, &extension.license) {
        return Ok(None);
    }
    let Ok(package) = agent.head(&extension.package).call() else {
        return Ok(None);
    };
    let size = package.headers().get("content-length").and_then(|size| size.to_str().ok());
    let too_large = size.and_then(|size| size.parse::<u64>().ok()).is_some_and(|s| s > MAX_PACKAGE);
    Ok((!too_large).then_some(extension))
}

impl Extension {
    fn read(about: &Value) -> Option<Self> {
        let word = |key: &str| about.get(key).and_then(Value::as_str).unwrap_or_default().trim();
        let files = about.get("files")?;
        let file = |key: &str| {
            files.get(key)?.as_str().filter(|url| url.starts_with(HOST)).map(str::to_owned)
        };
        let (space, name, version) = (word("namespace"), word("name"), word("version"));
        if space.is_empty() || name.is_empty() || version.is_empty() {
            return None;
        }
        let id = format!("{space}.{name}");
        let shown = Some(word("displayName")).filter(|name| !name.is_empty()).unwrap_or(name);
        Some(Self {
            collection: collection_id(&id),
            name: shown.to_owned(),
            publisher: space.to_owned(),
            description: word("description").to_owned(),
            downloads: about.get("downloadCount").and_then(Value::as_f64).unwrap_or(0.0) as u64,
            icon: file("icon"),
            source: ["repository", "homepage", "url"]
                .iter()
                .find_map(|key| source(about.get(key)?)),
            version: version.to_owned(),
            license: word("license").to_owned(),
            manifest: file("manifest")?,
            checksum: file("sha256")?,
            package: file("download")?,
            id,
        })
    }
}

/// A page to send the person to. An address with a user name in it can pass for another site.
fn source(value: &Value) -> Option<String> {
    let url = value.as_str().or_else(|| value.get("url")?.as_str())?.trim();
    let host = url.strip_prefix("https://")?.split(['/', '?', '#', '\\']).next()?;
    let plain = !host.is_empty() && !host.contains('@') && !url.contains(char::is_whitespace);
    plain.then(|| url.to_owned())
}

/// Like `encodeURIComponent`.
fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            out.push(byte.into());
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(super) fn short_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(6).map(|byte| format!("{byte:02x}")).collect()
}

fn collection_id(extension: &str) -> String {
    let id = format!("open-vsx:{}", extension.to_lowercase());
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || ".:-".contains(c);
    if id.len() <= 128 && id.chars().all(allowed) {
        id
    } else {
        format!("open-vsx:{}", short_hash(extension))
    }
}

/// A JSON object, which may have VS Code's comments in it.
pub(super) fn object(bytes: &[u8]) -> Option<Map<String, Value>> {
    let source = vscode::plain_json(&String::from_utf8_lossy(bytes));
    match serde_json::from_str(&source) {
        Ok(Value::Object(object)) => Some(object),
        _ => None,
    }
}

/// The themes a manifest lists.
pub(super) fn contributions(manifest: &Map<String, Value>) -> Vec<&Map<String, Value>> {
    let themes = manifest.get("contributes").and_then(|all| all.get("themes")?.as_array());
    themes.into_iter().flatten().filter_map(Value::as_object).collect()
}

pub(super) fn has_license(manifest: &Map<String, Value>, license: &str) -> bool {
    let own = manifest.get("license").and_then(Value::as_str);
    own.is_some_and(|own| own.trim().eq_ignore_ascii_case(license))
}

/// Downloads an extension, checks it against its checksum and reads its themes.
pub(super) fn themes(extension: &Extension, stopped: &AtomicBool) -> Result<Vec<Theme>, Problem> {
    let agent = agent(Duration::from_secs(180));
    let failed = "That Open VSX extension has no readable manifest.";
    let too_large = "That Open VSX extension manifest is too large.";
    let manifest = get(&agent, &extension.manifest, MAX_JSON, failed, too_large)?;
    let manifest = object(&manifest).ok_or_else(|| Problem::new(failed))?;
    package::check_count(contributions(&manifest).len())?;
    if stopped.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }
    let failed = "That Open VSX theme could not be downloaded.";
    let too_large = "That theme extension is too large to import safely.";
    let bytes = get(&agent, &extension.package, MAX_PACKAGE, failed, too_large)?;
    if stopped.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }
    let failed = "That Open VSX theme has no readable checksum.";
    let too_large = "That Open VSX checksum response is invalid.";
    let checksum = get(&agent, &extension.checksum, 256, failed, too_large)?;
    let checksum = String::from_utf8_lossy(&checksum).to_lowercase();
    let checksum = checksum.split_whitespace().next().unwrap_or_default();
    if checksum.len() != 64 || !checksum.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return fail("That Open VSX theme has an invalid checksum.");
    }
    let actual: String = Sha256::digest(&bytes).iter().map(|byte| format!("{byte:02x}")).collect();
    if actual != checksum {
        return fail("That Open VSX theme failed its integrity check.");
    }
    package::themes(&bytes, extension)
}

/// The extension's icon as `side` by `side` pixels.
pub(super) fn icon(url: &str, side: u32) -> Option<Vec<u8>> {
    let bytes = get(&agent(Duration::from_secs(10)), url, MAX_ICON, "", "").ok()?;
    rune::image::raster_rgba_cover(&bytes, side, rune::ImageLimits::new()).ok()
}

#[cfg(test)]
pub(super) fn sample() -> Extension {
    let about = serde_json::json!({
        "namespace": "Acme", "name": "night", "displayName": "Night", "version": "1.2.0",
        "license": "MIT", "downloadCount": 1200, "repository": {"url": "https://me@evil.test/x"},
        "homepage": "https://example.com/night",
        "files": {
            "manifest": "https://open-vsx.org/m", "sha256": "https://open-vsx.org/s",
            "download": "https://open-vsx.org/d", "icon": "https://elsewhere.test/i.png",
        },
    });
    Extension::read(&about).expect("complete")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_that_are_what_they_seem_are_kept() {
        let night = sample();
        assert_eq!(night.collection, "open-vsx:acme.night");
        assert_eq!(night.source.as_deref(), Some("https://example.com/night"));
        assert_eq!(night.icon, None);
        assert_eq!(encoded("a b/ü"), "a%20b%2F%C3%BC");
        assert!(collection_id("Acme.night_owl").starts_with("open-vsx:"));
        assert!(!collection_id("Acme.night_owl").contains('_'));
    }
}

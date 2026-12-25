//! Where updates come from and which file fits this install. Reads the feeds electron-builder
//! writes: `app-update.yml` next to the app names the place, and a manifest there the files.

use std::cmp::Ordering;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rune_update::feed::compare_semver;
use rune_update::feed::electron_yaml::{
    ElectronFileEntry, ElectronYamlManifest, parse_electron_yaml,
};
use rune_update::transport::{HttpRequest, Transport, UreqTransport};

use super::install::Kind;

const MAX_TEXT: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Track {
    #[default]
    Stable,
    Nightly,
}

impl Track {
    pub(super) fn of(version: &str) -> Self {
        let nightly = version.split_once('-').is_some_and(|(_, rest)| {
            let mut parts = rest.split('.');
            let digits = |part: Option<&str>| {
                part.filter(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
                    .map(str::len)
            };
            matches!(parts.next(), Some("nightly" | "preview"))
                && digits(parts.next()) == Some(8)
                && digits(parts.next()).is_some()
                && parts.next().is_none()
        });
        if nightly { Self::Nightly } else { Self::Stable }
    }

    /// The name in the source strings.
    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Nightly => "Nightly",
        }
    }
}

/// `app-update.yml`, written when the app is packaged.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Source {
    place: Place,
    /// The manifest's name before `-linux.yml`. Packages of this app use their own, so they are
    /// never offered the Electron app's files.
    manifest: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Place {
    GitHub { owner: String, repo: String },
    Url(String),
}

impl Source {
    pub fn parse(yaml: &str) -> Option<Self> {
        let value = |name: &str| {
            yaml.lines().find_map(|line| {
                let (key, value) = line.split_once(':')?;
                let value = value.trim().trim_matches(['"', '\'']);
                (key == name && !value.is_empty()).then(|| value.to_owned())
            })
        };
        let place = match value("provider")?.as_str() {
            "github" => Place::GitHub { owner: value("owner")?, repo: value("repo")? },
            "generic" => Place::Url(value("url")?.trim_end_matches('/').to_owned()),
            _ => return None,
        };
        Some(Self { place, manifest: value("channel") })
    }

    /// The same files from another server.
    pub fn at(self, url: &str) -> Self {
        Self { place: Place::Url(url.trim_end_matches('/').to_owned()), ..self }
    }

    /// Where a person downloads the app by hand.
    pub fn page(&self) -> String {
        match &self.place {
            Place::GitHub { owner, repo } => format!("https://github.com/{owner}/{repo}/releases"),
            Place::Url(url) => url.clone(),
        }
    }

    fn manifest_name(&self, track: Track) -> String {
        let name = match (&self.manifest, track) {
            (Some(name), Track::Stable) => name.clone(),
            (Some(name), Track::Nightly) => format!("{name}-nightly"),
            (None, Track::Stable) => "latest".into(),
            (None, Track::Nightly) => "nightly".into(),
        };
        let system = match (std::env::consts::OS, std::env::consts::ARCH) {
            ("macos", _) => "-mac",
            ("windows", _) => "",
            (_, "aarch64") => "-linux-arm64",
            _ => "-linux",
        };
        format!("{name}{system}.yml")
    }

    /// The newest release on a track, whether or not it is newer than this app.
    pub fn newest(&self, track: Track) -> Result<Release, String> {
        let base = match &self.place {
            Place::Url(url) => url.clone(),
            Place::GitHub { owner, repo } => match track {
                Track::Stable => {
                    format!("https://github.com/{owner}/{repo}/releases/latest/download")
                }
                Track::Nightly => {
                    let feed = text(&format!("https://github.com/{owner}/{repo}/releases.atom"))?;
                    let tag = newest_nightly(&feed).ok_or("No nightly release was found.")?;
                    format!("https://github.com/{owner}/{repo}/releases/download/{tag}")
                }
            },
        };
        let url = format!("{base}/{}", self.manifest_name(track));
        let manifest = parse_electron_yaml(&text(&url)?).map_err(|error| error.to_string())?;
        Ok(Release { url, manifest })
    }
}

/// The tags in GitHub's release feed are newest first by date, which is not always by version.
fn newest_nightly(feed: &str) -> Option<&str> {
    feed.split("/releases/tag/")
        .skip(1)
        .filter_map(|rest| rest.split(['"', '<', '&']).next())
        .filter(|tag| Track::of(tag) == Track::Nightly)
        .max_by(|a, b| compare(a, b))
}

fn compare(a: &str, b: &str) -> Ordering {
    let plain = |version: &str| version.trim_start_matches('v').to_owned();
    compare_semver(&plain(a), &plain(b)).unwrap_or(Ordering::Equal)
}

fn text(url: &str) -> Result<String, String> {
    let request = HttpRequest {
        url: url.into(),
        headers: vec![("cache-control".into(), "no-cache".into())],
        timeout: None,
    };
    let transport = UreqTransport::new().with_timeout(Duration::from_secs(30));
    let response = transport.get(&request).map_err(|error| error.to_string())?;
    if response.status != 200 {
        return Err(format!("The update server answered {}.", response.status));
    }
    let mut text = String::new();
    response.body.take(MAX_TEXT).read_to_string(&mut text).map_err(|error| error.to_string())?;
    Ok(text)
}

#[derive(Clone, Debug)]
pub(super) struct Release {
    pub url: String,
    pub manifest: ElectronYamlManifest,
}

impl Release {
    /// Only a newer build of the track this app follows. An install that updates itself also stays
    /// on the track it was built for.
    pub fn is_offer(&self, track: Track, current: &str, manual: bool) -> bool {
        let version = &self.manifest.version;
        Track::of(version) == track
            && (manual || Track::of(current) == track)
            && compare(version, current) == Ordering::Greater
    }

    /// The file for this kind of install and this processor.
    pub fn file(&self, kind: Kind) -> Option<&ElectronFileEntry> {
        pick(&self.manifest.files, kind, cfg!(target_arch = "aarch64"))
    }
}

fn pick(files: &[ElectronFileEntry], kind: Kind, arm: bool) -> Option<&ElectronFileEntry> {
    let extension = kind.extension()?;
    files.iter().find(|file| {
        let name = file.url.to_ascii_lowercase();
        let is_arm = name.contains("arm64") || name.contains("aarch64");
        name.ends_with(extension) && is_arm == arm
    })
}

/// What an administrator allows.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Policy {
    Open,
    Off(String),
    Limited { source: Option<String>, nightly: bool, message: String },
}

pub(super) fn policy() -> Policy {
    let blocked = |path: &str| {
        Policy::Off(format!(
            "Updates are off because T3 Code cannot use the managed policy at {path}. Contact your administrator."
        ))
    };
    // This build reads the file only. A policy deployed another way turns updates off, since
    // nobody could tell which limits it sets.
    let elsewhere = if cfg!(target_os = "macos") {
        let path = "/Library/Managed Preferences/com.t3tools.t3code.plist";
        Path::new(path).exists().then_some(path)
    } else if cfg!(windows) {
        let key = "HKLM\\SOFTWARE\\Policies\\T3Tools\\T3Code";
        has_registry_key(key).then_some(key)
    } else {
        None
    };
    if let Some(path) = elsewhere {
        return blocked(path);
    }
    let path = if cfg!(target_os = "macos") {
        "/Library/Application Support/T3Code/policy.json"
    } else if cfg!(windows) {
        "C:\\Program Files\\T3Code\\policy.json"
    } else {
        "/etc/t3code/policy.json"
    };
    match std::fs::read(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Policy::Open,
        Err(_) => blocked(path),
        Ok(bytes) => read_policy(&bytes).unwrap_or_else(|| blocked(path)),
    }
}

#[cfg(windows)]
fn has_registry_key(key: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut query = std::process::Command::new("C:\\Windows\\System32\\reg.exe");
    let answer = query.args(["query", key]).creation_flags(NO_WINDOW).output();
    // 1 is "not found". Blocked registry tools count as a policy.
    answer.map_or(true, |answer| answer.status.code() != Some(1))
}

#[cfg(not(windows))]
fn has_registry_key(_: &str) -> bool {
    false
}

/// `None` when the policy cannot be read or takes its limits from another server.
fn read_policy(bytes: &[u8]) -> Option<Policy> {
    let document: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let organization = document.get("organization")?.as_str()?.trim();
    if document.get("schemaVersion")?.as_u64() != Some(1) || document.get("remote").is_some() {
        return None;
    }
    let Some(updates) = document.pointer("/limits/updates") else { return Some(Policy::Open) };
    let message = format!("{organization} manages T3 Code updates.");
    match updates.get("mode")?.as_str()? {
        "off" => Some(Policy::Off(message)),
        "auto" => {
            let source = match updates.get("feedUrl") {
                None => None,
                Some(url) => Some(url.as_str()?.trim().to_owned()),
            };
            let nightly = updates.get("allowNightly").map_or(Some(true), |on| on.as_bool())?;
            Some(Policy::Limited { source, nightly, message })
        }
        _ => None,
    }
}

/// The folder packages put `app-update.yml` and `package-type` in.
pub(super) fn resources() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let dir = exe.parent()?;
    Some(if cfg!(target_os = "macos") { dir.join("../Resources") } else { dir.join("resources") })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(url: &str) -> ElectronFileEntry {
        ElectronFileEntry { url: url.into(), sha512: String::new(), size: Some(1) }
    }

    fn release(version: &str) -> Release {
        let manifest = ElectronYamlManifest { version: version.into(), ..Default::default() };
        Release { url: String::new(), manifest }
    }

    #[test]
    fn an_offer_is_newer_and_on_the_same_track() {
        let (stable, nightly) = (Track::Stable, Track::Nightly);
        assert!(release("0.2.0").is_offer(stable, "0.1.9", false));
        assert!(!release("0.1.9").is_offer(stable, "0.1.9", false));
        assert!(!release("0.1.8").is_offer(stable, "0.1.9", false));
        assert!(!release("0.3.0-nightly.20261201.1").is_offer(stable, "0.1.9", false));
        let newer = release("0.3.0-nightly.20261201.12");
        assert!(newer.is_offer(nightly, "0.3.0-nightly.20261201.9", false));
        // Another track is only told about, never installed over this one.
        assert!(!newer.is_offer(nightly, "0.1.9", false));
        assert!(newer.is_offer(nightly, "0.1.9", true));
    }

    #[test]
    fn the_file_matches_install_and_processor() {
        let files = [
            file("T3-Code-1.0.0-arm64.AppImage"),
            file("T3-Code-1.0.0-x86_64.AppImage"),
            file("T3-Code-1.0.0-amd64.deb"),
        ];
        assert_eq!(pick(&files, Kind::AppImage, false), Some(&files[1]));
        assert_eq!(pick(&files, Kind::AppImage, true), Some(&files[0]));
        assert_eq!(pick(&files, Kind::Deb, false), Some(&files[2]));
        assert_eq!(pick(&files, Kind::Deb, true), None);
        assert_eq!(pick(&files, Kind::Manual, false), None);
    }

    #[test]
    fn the_newest_nightly_is_found_among_other_tags() {
        let link =
            |tag: &str| format!(r#"<link href="https://github.com/a/b/releases/tag/{tag}"/>"#);
        let feed = ["v9.0.0", "v0.3.0-nightly.20261201.9", "v0.3.0-nightly.20261201.12"].map(link);
        assert_eq!(newest_nightly(&feed.concat()), Some("v0.3.0-nightly.20261201.12"));
        assert_eq!(newest_nightly(&link("v9.0.0")), None);
    }

    #[test]
    fn a_policy_that_cannot_be_read_is_refused() {
        let read = |json: &str| read_policy(json.as_bytes());
        let head = r#""schemaVersion":1,"organization":"Acme""#;
        assert_eq!(read(&format!("{{{head}}}")), Some(Policy::Open));
        let off = read(&format!(r#"{{{head},"limits":{{"updates":{{"mode":"off"}}}}}}"#));
        assert_eq!(off, Some(Policy::Off("Acme manages T3 Code updates.".into())));
        assert_eq!(read(&format!(r#"{{{head},"remote":{{"url":"https://x"}}}}"#)), None);
        assert_eq!(read(&format!(r#"{{{head},"limits":{{"updates":{{"mode":"later"}}}}}}"#)), None);
        assert_eq!(read("not json"), None);
    }

    #[test]
    fn a_packaged_source_names_its_own_manifest() {
        let source =
            Source::parse("provider: github\nowner: a\nrepo: 'b'\nchannel: rune\n").unwrap();
        assert!(source.manifest_name(Track::Stable).starts_with("rune"));
        assert!(source.manifest_name(Track::Nightly).starts_with("rune-nightly"));
        assert_eq!(source.page(), "https://github.com/a/b/releases");
        let moved = source.at("https://updates.example/");
        assert_eq!(moved.page(), "https://updates.example");
        assert!(moved.manifest_name(Track::Stable).starts_with("rune"));
        assert_eq!(Source::parse("provider: s3\nbucket: x"), None);
    }
}

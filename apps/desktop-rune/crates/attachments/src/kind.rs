//! Which files are images, how large each may be, and what to say when one is refused.

use std::path::Path;

use t3_core::App;
use t3_prefs::{server, t, tr};

pub const MAX_FILES: usize = 100;
pub const MAX_IMAGE: u64 = 10 * MB;
/// All the images on one message together.
pub const MAX_IMAGES: u64 = 80 * MB;
/// An image this large or smaller is opened and shrunk to fit [`MAX_IMAGE`].
pub const MAX_IMAGE_SOURCE: u64 = 50 * MB;
/// A message states at most this size and carries the real one beside it.
pub const MESSAGE_SIZE_CAP: u64 = 50 * MB;
/// The longest message text the server takes.
pub const MAX_TEXT: usize = 120_000;

const MB: u64 = 1024 * 1024;
const MAX_FILE: u64 = 50 * MB;
const MAX_FILE_DIRECT: u64 = 2048 * MB;
const MAX_NAME: usize = 255;
const MAX_MIME: usize = 100;

#[derive(Debug, PartialEq, Eq)]
pub enum Class {
    /// Decoded and checked before it goes.
    Image,
    File(String),
}

pub fn extension(name: &str) -> String {
    Path::new(name).extension().and_then(|e| e.to_str()).unwrap_or_default().to_ascii_lowercase()
}

pub fn classify(name: &str) -> Class {
    match extension(name).as_str() {
        "gif" | "jfif" | "jpeg" | "jpg" | "png" | "webp" | "heic" | "heif" => Class::Image,
        other => Class::File(mime_for(other).to_owned()),
    }
}

fn mime_for(extension: &str) -> &'static str {
    match extension {
        "svg" => "image/svg+xml",
        "dng" => "image/x-adobe-dng",
        "avif" => "image/avif",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "gz" | "tgz" => "application/gzip",
        "json" => "application/json",
        "xml" => "application/xml",
        "yaml" | "yml" => "application/yaml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "csv" => "text/csv",
        "js" | "mjs" | "cjs" => "text/javascript",
        "md" | "markdown" => "text/markdown",
        "txt" | "log" | "text" => "text/plain",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    }
}

/// Cuts a name to what the server stores, keeping its extension.
pub fn short_name(name: &str) -> String {
    let name = name.trim();
    let name = if name.is_empty() { "file" } else { name };
    // The server counts UTF-16 units.
    let units = |text: &str| text.encode_utf16().count();
    if units(name) <= MAX_NAME {
        return name.to_owned();
    }
    let dot = name.rfind('.').filter(|dot| name.len() - dot <= 16);
    let (stem, end) = dot.map_or((name, ""), |dot| name.split_at(dot));
    let mut room = MAX_NAME - units(end);
    let stem: String = stem
        .chars()
        .take_while(|c| {
            let fits = c.len_utf16() <= room;
            room = room.saturating_sub(c.len_utf16());
            fits
        })
        .collect();
    stem + end
}

pub fn short_mime(mime: &str) -> String {
    let fits = !mime.is_empty() && mime.len() <= MAX_MIME;
    if fits { mime.to_owned() } else { "application/octet-stream".to_owned() }
}

/// What this connection takes for files that are not images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileLimit {
    /// The server is too old to take files.
    Unsupported,
    Up {
        max: u64,
        /// Larger than `max` when a local connection to the same server would take more.
        direct: u64,
    },
}

impl FileLimit {
    pub fn of(app: &App, environment: &str) -> Self {
        // Until the server has said what it takes, the smallest limit any of them has applies.
        let Some(config) = server::config(app, environment) else {
            return Self::Up { max: MAX_FILE, direct: MAX_FILE };
        };
        let base = app.environments.get(environment).map_or("", |e| e.http_base.as_str());
        let files =
            &config.get("environment").unwrap_or_default()["capabilities"]["fileAttachments"];
        match files["maxUploadBytes"].as_u64() {
            Some(most) => Self::from(most, files["tailscalePeer"] == true || is_direct(base)),
            None => Self::Unsupported,
        }
    }

    fn from(advertised: u64, reaches_directly: bool) -> Self {
        let direct = advertised.min(MAX_FILE_DIRECT);
        let max = if reaches_directly { direct } else { advertised.min(MAX_FILE) };
        Self::Up { max, direct }
    }
}

/// Whether the server is on this machine, this network or this tailnet, not behind a relay.
fn is_direct(http_base: &str) -> bool {
    let rest = http_base.split_once("://").map_or(http_base, |(_, rest)| rest);
    let host = rest.split('/').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(v6) => v6.split(']').next().unwrap_or_default(),
        None => host.split(':').next().unwrap_or_default(),
    };
    if let Ok(ip) = host.parse::<std::net::Ipv4Addr>() {
        let [a, b, ..] = ip.octets();
        let tailscale = a == 100 && (64..128).contains(&b);
        return ip.is_loopback() || ip.is_private() || ip.is_link_local() || tailscale;
    }
    if let Ok(ip) = host.parse::<std::net::Ipv6Addr>() {
        return ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local();
    }
    let host = host.to_ascii_lowercase();
    host == "localhost" || [".localhost", ".local", ".ts.net"].iter().any(|end| host.ends_with(end))
}

/// Why a file was not attached.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Unreadable,
    NotAnImage,
    UnsupportedImage,
    ImageTooLarge,
    NoFiles,
    TooLarge(FileLimit),
}

impl Refusal {
    pub fn text(self, app: &App, name: &str) -> String {
        let name = ("name", name.into());
        let source = match self {
            Self::Unreadable => "'{name}' is empty or could not be read.",
            Self::NotAnImage => "'{name}' could not be read as an image.",
            Self::UnsupportedImage => {
                "'{name}' is not a supported image type. Attach GIF, HEIC, HEIF, JPEG, PNG, or WebP images."
            }
            Self::ImageTooLarge => "'{name}' is too large to attach, even after compression.",
            Self::NoFiles | Self::TooLarge(FileLimit::Unsupported) => {
                "This server does not support file attachments."
            }
            Self::TooLarge(FileLimit::Up { max, direct }) if direct > max => {
                let limits = [
                    name,
                    ("limit", ((max / MB) as i64).into()),
                    ("directLimit", tr(app).decimal(direct as f64 / (1024 * MB) as f64, 0).into()),
                ];
                return t(
                    app,
                    "'{name}' exceeds the {limit} MB attachment limit on this connection. Connect over LAN or Tailscale to attach files up to {directLimit} GB.",
                    &limits,
                );
            }
            Self::TooLarge(FileLimit::Up { max, .. }) => {
                let size = ("size", size_label(app, max).into());
                return t(app, "'{name}' exceeds the {size} attachment limit.", &[name, size]);
            }
        };
        t(app, source, &[name])
    }
}

/// `12 KB`, `1.5 MB`, `2 GB`.
pub fn size_label(app: &App, bytes: u64) -> String {
    let scaled = |unit: u64, name: &str| {
        let value = bytes as f64 / unit as f64;
        let digits = usize::from(!bytes.is_multiple_of(unit));
        format!("{} {name}", tr(app).decimal(value, digits))
    };
    match bytes {
        0 => t(app, "0 bytes", &[]),
        _ if bytes < MB => format!("{} KB", tr(app).count(bytes.div_ceil(1024) as i64)),
        _ if bytes < 1024 * MB => scaled(MB, "MB"),
        _ => scaled(1024 * MB, "GB"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_are_told_from_files() {
        assert_eq!(classify("Photo.JPG"), Class::Image);
        assert_eq!(classify("IMG_1.heic"), Class::Image);
        assert_eq!(classify("logo.svg"), Class::File("image/svg+xml".into()));
        assert_eq!(classify("Makefile"), Class::File("application/octet-stream".into()));
    }

    #[test]
    fn long_names_keep_their_extension() {
        let short = short_name(&format!("{}.png", "é".repeat(400)));
        assert_eq!(short.encode_utf16().count(), 255);
        assert!(short.ends_with("é.png"));
        assert_eq!(short_name("  "), "file");
    }

    #[test]
    fn only_near_servers_take_large_files() {
        for near in [
            "http://127.0.0.1:3773",
            "http://192.168.1.4:3773/",
            "http://100.101.2.3",
            "https://box.tail1.ts.net",
            "http://[::1]:80",
        ] {
            assert!(is_direct(near), "{near}");
        }
        for far in ["https://example.com", "http://100.20.1.1", "https://8.8.8.8:443"] {
            assert!(!is_direct(far), "{far}");
        }
        let far = FileLimit::from(4096 * MB, false);
        assert_eq!(far, FileLimit::Up { max: 50 * MB, direct: 2048 * MB });
        assert_eq!(FileLimit::from(20 * MB, true), FileLimit::Up { max: 20 * MB, direct: 20 * MB });
    }
}

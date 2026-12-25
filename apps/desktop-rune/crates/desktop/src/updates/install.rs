//! Puts a downloaded update in place, for the kinds of install that can take one.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use rune_update::feed::electron_yaml::decode_base64_sha512;
use rune_update::feed::resolve_asset_url;
use rune_update::model::Checksum;
use rune_update::transport::{HttpRequest, Transport, UreqTransport, copy_verified};

#[cfg(target_os = "macos")]
use super::bundle::Bundle;
use super::feed::{self, Release};

/// How this copy was installed. Only a package that can replace itself does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    AppImage,
    Deb,
    Windows,
    Mac,
    Manual,
}

impl Kind {
    pub fn find() -> Self {
        if cfg!(target_os = "linux") && app_image().is_some() {
            return Self::AppImage;
        }
        let marker = feed::resources().map(|dir| dir.join("package-type"));
        let package = marker.and_then(|path| fs::read_to_string(path).ok()).unwrap_or_default();
        match package.trim() {
            "deb" if cfg!(target_os = "linux") => Self::Deb,
            "nsis" if cfg!(windows) => Self::Windows,
            "mac" if cfg!(target_os = "macos") => Self::Mac,
            _ => Self::Manual,
        }
    }

    pub fn extension(self) -> Option<&'static str> {
        match self {
            Self::AppImage => Some(".appimage"),
            Self::Deb => Some(".deb"),
            Self::Windows => Some(".exe"),
            Self::Mac => Some(".zip"),
            Self::Manual => None,
        }
    }
}

/// The AppImage this process runs from. Programs started by an AppImage inherit its variables, so
/// this app has to be inside the mounted folder too.
fn app_image() -> Option<PathBuf> {
    let image = PathBuf::from(std::env::var_os("APPIMAGE")?);
    let mounted = PathBuf::from(std::env::var_os("APPDIR")?).canonicalize().ok()?;
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    (exe.starts_with(mounted) && image.is_file()).then_some(image)
}

#[derive(Clone, Debug)]
pub(super) struct Download {
    pub path: PathBuf,
    pub version: String,
    size: u64,
    checksum: Checksum,
}

impl Download {
    /// The file can be deleted or changed between the download and the press on Restart.
    pub fn is_intact(&self) -> bool {
        let Ok(file) = File::open(&self.path) else { return false };
        let read = copy_verified(file, &mut io::sink(), self.size, self.checksum, |_, _| {});
        read.is_ok()
    }
}

/// An AppImage is staged beside the one it replaces, since a rename only works on one disk.
fn staging(kind: Kind) -> Result<PathBuf, String> {
    if kind == Kind::AppImage {
        let image = app_image().ok_or("T3 Code no longer runs from its AppImage.")?;
        let name = image.file_name().unwrap_or_default().to_string_lossy();
        return Ok(image.with_file_name(format!(".{name}.next")));
    }
    #[cfg(target_os = "macos")]
    if kind == Kind::Mac {
        return Bundle::own().ok_or("T3 Code no longer runs from its app.")?.staging();
    }
    let dir = t3_prefs::state_dir().join("rune-updates");
    fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
    Ok(dir.join(format!("update{}", kind.extension().unwrap_or_default())))
}

/// Downloads and verifies. Nothing is left behind unless every byte matched the manifest.
pub(super) fn download(
    release: &Release,
    kind: Kind,
    progress: impl FnMut(u64, u64),
) -> Result<Download, String> {
    let file = release.file(kind).ok_or("The release has no file for this computer.")?;
    let size = file.size.ok_or("The release does not say how large its file is.")?;
    let checksum = decode_base64_sha512(&file.sha512).map_err(|error| error.to_string())?;
    let url = resolve_asset_url(&release.url, &file.url, true).map_err(|e| e.to_string())?;
    let path = staging(kind)?;
    let request = HttpRequest { url, headers: Vec::new(), timeout: None };
    let transport = UreqTransport::new().with_timeout(Duration::from_secs(60 * 60));
    let response = transport.get(&request).map_err(|error| error.to_string())?;
    if response.status != 200 {
        return Err(format!("The update server answered {}.", response.status));
    }
    let saved =
        save(response.body, &path, size, checksum, progress).and_then(|()| check(&path, kind));
    if let Err(error) = saved {
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    Ok(Download { path, version: release.manifest.version.clone(), size, checksum })
}

fn save(
    body: impl Read,
    path: &Path,
    size: u64,
    checksum: Checksum,
    progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    // A link left at this path must not send the download somewhere else.
    let _ = fs::remove_file(path);
    let text = |error: io::Error| error.to_string();
    let mut file = File::options().write(true).create_new(true).open(path).map_err(text)?;
    copy_verified(body, &mut file, size, checksum, progress).map_err(|error| error.to_string())?;
    file.flush().and_then(|()| file.sync_all()).map_err(text)
}

#[cfg(target_os = "linux")]
fn check(path: &Path, kind: Kind) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if kind != Kind::AppImage {
        return Ok(());
    }
    rune_update::linux::appimage::validate_appimage_header(path)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|error| error.to_string())
}

#[cfg(not(target_os = "linux"))]
fn check(_: &Path, _: Kind) -> Result<(), String> {
    Ok(())
}

pub(super) enum Next {
    Relaunch,
    /// The installer starts the new version itself.
    Quit,
}

/// Runs off the UI thread: a deb asks for a password first.
pub(super) fn install(download: &Download, kind: Kind) -> Result<Next, String> {
    let path = &download.path;
    match kind {
        Kind::AppImage => {
            let image = app_image().ok_or("T3 Code no longer runs from its AppImage.")?;
            fs::rename(path, image).map_err(|error| error.to_string())?;
            Ok(Next::Relaunch)
        }
        Kind::Deb => {
            let done = Command::new("pkexec").args(["dpkg", "-i"]).arg(path).output();
            let done = done.map_err(|error| format!("Could not ask for permission: {error}"))?;
            if !done.status.success() {
                let reason = String::from_utf8_lossy(&done.stderr);
                return Err(reason.lines().last().unwrap_or("The install was cancelled.").into());
            }
            let _ = fs::remove_file(path);
            Ok(Next::Relaunch)
        }
        Kind::Windows => {
            let run = Command::new(path).args(["/S", "--force-run", "--updated"]).spawn();
            run.map(|_| Next::Quit).map_err(|error| error.to_string())
        }
        #[cfg(target_os = "macos")]
        Kind::Mac => {
            let bundle = Bundle::own().ok_or("T3 Code no longer runs from its app.")?;
            bundle.install(path, &download.version).map(|()| Next::Relaunch)
        }
        #[cfg(not(target_os = "macos"))]
        Kind::Mac => Err("This copy can\u{2019}t install updates.".into()),
        Kind::Manual => Err("This copy can\u{2019}t install updates.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updates::feed::{Source, Track};
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    const FILE: &str = "a new version";
    const SHA512: &str =
        "78xSwAGBIa/ZythBv0r4OLewd103ZRv8CoMljuNMXTsbbiw6tqdrq59XCv013ehTIvJRt1O7Ju6edxTjcgfyow==";

    /// Serves a manifest and `file` on this computer, and returns the address.
    fn serve(file: &'static str) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for mut stream in listener.incoming().map_while(Result::ok) {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                let _ = lines.map_while(Result::ok).find(String::is_empty);
                let body = if first.contains(".yml") {
                    let arch = if cfg!(target_arch = "aarch64") { "arm64" } else { "amd64" };
                    format!(
                        "version: 9.0.0\nfiles:\n  - url: app-{arch}.deb\n    sha512: {SHA512}\n    size: {}\n",
                        FILE.len()
                    )
                } else {
                    file.to_owned()
                };
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len()
                );
                stream.write_all((head + &body).as_bytes()).unwrap();
            }
        });
        url
    }

    #[test]
    fn only_the_file_the_manifest_names_is_kept() {
        let get = |file| {
            let source = Source::parse(&format!("provider: generic\nurl: {}", serve(file)));
            let release = source.unwrap().newest(Track::Stable).unwrap();
            assert_eq!(release.manifest.version, "9.0.0");
            download(&release, Kind::Deb, |_, _| {})
        };
        let good = get(FILE).unwrap();
        assert!(good.is_intact());
        fs::write(&good.path, "A new version").unwrap();
        assert!(!good.is_intact());

        assert!(get("a bad version").is_err());
        assert!(!good.path.exists());
    }
}

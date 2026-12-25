//! Cisco's H.264 decoder. Its patent licence only covers the file Cisco serves, fetched by each
//! computer for itself and never shipped with the app, that a person can switch off beside
//! [`CREDIT`] and [`LICENSE`].

use std::fs;
use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use openh264::OpenH264API;
use t3_core::App;
use t3_prefs::ui_state;

pub const CREDIT: &str = "OpenH264 Video Codec provided by Cisco Systems, Inc.";
pub const LICENSE: &str = include_str!("openh264-license.txt");

const SETTING: &str = "device.openh264";
/// The version `openh264-sys2` is built against. It checks the file's SHA-256 when loading.
const VERSION: &str = "2.7.0";
const LARGEST: u64 = 16 << 20;

pub fn is_enabled(app: &App) -> bool {
    ui_state::get(app, SETTING).unwrap_or(true)
}

/// Switching it off also ends the video on screen and deletes the file.
pub fn set_enabled(app: &mut App, enabled: bool) {
    ui_state::set(app, SETTING, &enabled);
    if !enabled {
        crate::live::codec_off(app);
        if let Some(file) = file() {
            let _ = fs::remove_file(path(&file));
        }
    }
}

fn file() -> Option<String> {
    let platform = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => "linux64.8.so",
        ("linux", "aarch64") => "linux-arm64.8.so",
        ("macos", "aarch64") => "mac-arm64.dylib",
        ("macos", "x86_64") => "mac-x64.dylib",
        ("windows", "x86_64") => return Some(format!("openh264-{VERSION}-win64.dll")),
        ("windows", "aarch64") => return Some(format!("openh264-{VERSION}-win-arm64.dll")),
        _ => return None,
    };
    Some(format!("libopenh264-{VERSION}-{platform}"))
}

fn path(file: &str) -> PathBuf {
    t3_prefs::state_dir().join("openh264").join(file)
}

/// Loads the decoder, downloading it first if it is missing or damaged. Blocks.
pub fn load() -> Result<OpenH264API, String> {
    let file = file().ok_or("Cisco has no video decoder for this computer.")?;
    let path = path(&file);
    if let Ok(api) = OpenH264API::from_blob_path(&path) {
        return Ok(api);
    }
    let failed = |why: String| format!("The video decoder could not be downloaded: {why}");
    let library = download(&file).map_err(failed)?;
    // Written whole under another name, so a second window never loads half a file.
    let part = path.with_extension(format!("{}.part", std::process::id()));
    fs::create_dir_all(path.parent().expect("it is in a folder"))
        .and_then(|()| fs::write(&part, library))
        .and_then(|()| fs::rename(&part, &path))
        .map_err(|error| failed(error.to_string()))?;
    OpenH264API::from_blob_path(&path).map_err(|error| {
        let _ = fs::remove_file(&path);
        failed(error.to_string())
    })
}

fn download(file: &str) -> Result<Vec<u8>, String> {
    let url = format!("https://ciscobinary.openh264.org/{file}.bz2");
    let agent = crate::net::agent(Duration::from_secs(20));
    let answer = agent.get(url).call().map_err(|error| error.to_string())?;
    if !answer.status().is_success() {
        return Err(format!("Cisco's server answered {}.", answer.status().as_u16()));
    }
    let mut library = Vec::new();
    bzip2::read::BzDecoder::new(answer.into_body().into_reader())
        .take(LARGEST)
        .read_to_end(&mut library)
        .map_err(|error| error.to_string())?;
    Ok(library)
}

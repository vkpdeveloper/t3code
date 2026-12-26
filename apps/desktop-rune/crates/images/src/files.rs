//! The slow half: reading, fetching and shrinking pictures on worker threads.

use std::fs;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{Duration, SystemTime};

use rune::image::{ImageLimits, SvgRasterOptions};
use rune::{AppHandle, Tx};
use t3_core::App;

use crate::{Source, find_icon, settle, show};

/// Covers the largest size a picture is drawn at, on a dense display. A power of two, so halving it
/// lands exactly on 32 and 16, the sizes most of them are drawn at.
const SIDE: u32 = 128;
const LIMIT: u64 = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(20);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);

pub enum Job {
    /// Shows the copy on disk, then finds out whether there is a newer one.
    Open(Source),
    Fetch {
        source: Source,
        address: String,
        version: u64,
    },
    Remove(Source),
}

#[derive(Debug, PartialEq)]
pub struct Loaded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub version: u64,
}

pub fn run(handle: &AppHandle<App>, job: Job) {
    match job {
        Job::Open(source) => {
            static TIDY: Once = Once::new();
            TIDY.call_once(|| tidy(&folder()));
            let file = file(&source);
            let saved = fs::read(&file).ok().and_then(|bytes| unpack(&bytes));
            match &source {
                Source::Person(_) if saved.is_some() && !is_older(&file, 7 * DAY) => {
                    done(handle, source, saved);
                }
                Source::Person(address) => {
                    let new = fetch(address, 0);
                    if let Some(new) = &new {
                        save(&file, new);
                    }
                    done(handle, source, new.or(saved));
                }
                Source::Project { .. } => handle.update(move |app: &mut App, tx: &mut Tx| {
                    show(app, tx, &source, saved);
                    find_icon(app, source);
                }),
            }
        }
        Job::Fetch { source, address, version } => {
            let new = fetch(&address, version);
            if let Some(new) = &new {
                save(&file(&source), new);
            }
            done(handle, source, new);
        }
        Job::Remove(source) => drop(fs::remove_file(file(&source))),
    }
}

fn done(handle: &AppHandle<App>, source: Source, loaded: Option<Loaded>) {
    handle.update(move |app: &mut App, tx: &mut Tx| settle(app, tx, &source, loaded));
}

/// Only names files, so another answer after a toolchain update costs one more read.
pub fn hash(of: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    of.hash(&mut hasher);
    hasher.finish()
}

fn folder() -> PathBuf {
    t3_prefs::state_dir().join("picture-cache")
}

fn file(source: &Source) -> PathBuf {
    folder().join(format!("{:016x}", hash((SIDE, source))))
}

fn is_older(file: &Path, age: Duration) -> bool {
    let changed = fs::metadata(file).and_then(|about| about.modified());
    let old = changed.ok().and_then(|at| SystemTime::now().duration_since(at).ok());
    old.is_some_and(|old| old > age)
}

/// Pictures nobody has fetched for a month.
fn tidy(folder: &Path) {
    let Ok(files) = fs::read_dir(folder) else { return };
    for file in files.flatten().map(|file| file.path()).filter(|file| is_older(file, 30 * DAY)) {
        let _ = fs::remove_file(file);
    }
}

fn save(file: &Path, loaded: &Loaded) {
    let _ = fs::create_dir_all(folder());
    // Written beside and moved over, so another window never reads half a picture.
    let half = file.with_extension(format!("{:x}", hash(std::thread::current().id())));
    if fs::write(&half, pack(loaded)).is_ok() {
        let _ = fs::rename(half, file);
    }
}

fn pack(loaded: &Loaded) -> Vec<u8> {
    let mut bytes = loaded.version.to_le_bytes().to_vec();
    bytes.extend(loaded.width.to_le_bytes());
    bytes.extend(loaded.height.to_le_bytes());
    bytes.extend(&loaded.rgba);
    bytes
}

fn unpack(bytes: &[u8]) -> Option<Loaded> {
    let (version, rest) = bytes.split_first_chunk()?;
    let (width, rest) = rest.split_first_chunk()?;
    let (height, rgba) = rest.split_first_chunk()?;
    let (width, height) = (u32::from_le_bytes(*width), u32::from_le_bytes(*height));
    let fits = width.max(height) <= SIDE && rgba.len() == (width * height * 4) as usize;
    let version = u64::from_le_bytes(*version);
    (fits && !rgba.is_empty()).then(|| Loaded { width, height, rgba: rgba.to_vec(), version })
}

fn fetch(address: &str, version: u64) -> Option<Loaded> {
    let request = ureq::get(address).config().timeout_global(Some(TIMEOUT)).build();
    let body = request.call().ok()?.into_body();
    let bytes = body.into_with_config().limit(LIMIT).read_to_vec().ok()?;
    let (width, height, rgba) = rune::raster_rgba_contain(&bytes, SIDE, SIDE, ImageLimits::new())
        .or_else(|_| {
            let options = SvgRasterOptions::new(SIDE);
            rune::svg_rgba_with_options(&bytes, &options)
        })
        .ok()?;
    Some(Loaded { width, height, rgba, version })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_picture_reads_back_and_a_broken_one_does_not() {
        let picture = Loaded { width: 2, height: 1, rgba: vec![7; 8], version: 9 };
        let bytes = pack(&picture);
        assert_eq!(unpack(&bytes), Some(picture));
        assert_eq!(unpack(&bytes[..bytes.len() - 1]), None);
        assert_eq!(unpack(b"short"), None);
    }
}

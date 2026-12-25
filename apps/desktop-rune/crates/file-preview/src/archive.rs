//! Lists ZIP and TAR archives and reads one member at a time.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::sync::Arc;

use flate2::read::MultiGzDecoder;
use zip::ZipArchive;
use zip::result::ZipError;

pub const MAX_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_MEMBER: u64 = 10 * 1024 * 1024;
const MAX_ENTRIES: usize = 2048;
const MAX_RATIO: u64 = 200;

pub const UNREADABLE: &str = "This is not a readable ZIP archive.";
const DAMAGED: &str = "An archive entry is too large or damaged.";
const EXPANDED: &str = "The expanded archive exceeds the preview size or compression ratio limit.";
const TOO_MANY: &str = "This archive contains more than 2,048 entries.";

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// `true` after a wrong one.
    Password(bool),
    Message(&'static str),
}

#[derive(Clone)]
pub struct Archive {
    pub entries: Arc<[Entry]>,
    bytes: Arc<[u8]>,
    zip: bool,
}

pub struct Entry {
    pub path: String,
    pub size: u64,
    pub directory: bool,
    /// Milliseconds since 1970. ZIP keeps a date without a zone, held here as noon UTC so that it
    /// reads as the same day nearly everywhere.
    pub modified: Option<i64>,
    /// Where the member starts: its index in a ZIP, its first byte in a TAR.
    at: u64,
    encrypted: bool,
}

/// One line of a folder's listing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub name: String,
    pub directory: bool,
    pub size: u64,
    pub modified: Option<i64>,
    pub entry: usize,
}

impl Archive {
    pub fn open(name: &str, bytes: Arc<[u8]>) -> Result<Self, Error> {
        let lower = name.to_ascii_lowercase();
        let named = |endings: &[&str]| endings.iter().any(|ending| lower.ends_with(ending));
        if named(&[".zip", ".jar"])
            || bytes.starts_with(b"PK\x03\x04")
            || bytes.starts_with(b"PK\x05\x06")
        {
            return Self::zip(bytes);
        }
        if !named(&[".gz", ".tgz"]) && !bytes.starts_with(b"\x1f\x8b") {
            return Self::tar(bytes);
        }
        let expanded: Arc<[u8]> = gunzip(&bytes)?.into();
        let inner = name.get(..name.len().saturating_sub(3)).filter(|_| named(&[".gz"]));
        let inner = inner.filter(|inner| !inner.is_empty()).unwrap_or("contents");
        if named(&[".tar.gz", ".tgz"]) || starts_with_tar_header(&expanded) {
            return Self::tar(expanded);
        }
        let entry = Entry {
            path: inner.to_owned(),
            size: expanded.len() as u64,
            directory: false,
            modified: None,
            at: 0,
            encrypted: false,
        };
        Ok(Self { entries: Arc::new([entry]), bytes: expanded, zip: false })
    }

    fn zip(bytes: Arc<[u8]>) -> Result<Self, Error> {
        let mut archive = ZipArchive::new(Cursor::new(bytes.clone())).map_err(unreadable)?;
        if archive.len() > MAX_ENTRIES {
            return Err(Error::Message(TOO_MANY));
        }
        let mut entries = Vec::with_capacity(archive.len());
        for index in 0..archive.len() {
            let file = archive.by_index_raw(index).map_err(unreadable)?;
            // An unset date reads as 1979 or as month zero.
            let modified = file.last_modified().filter(|date| date.month() > 0 && date.day() > 0);
            let modified = modified.map(|date| {
                let (year, month, day) = (date.year(), date.month(), date.day());
                format!("{year:04}-{month:02}-{day:02}T12:00:00.000Z")
            });
            entries.push(Entry {
                path: file.name().unwrap_or_default().into_owned(),
                size: file.size(),
                directory: file.is_dir(),
                modified: modified.and_then(|date| t3_prefs::parse_time(&date)),
                at: index as u64,
                encrypted: file.encrypted(),
            });
        }
        Self::listed(entries, bytes, true)
    }

    fn tar(bytes: Arc<[u8]>) -> Result<Self, Error> {
        let mut archive = tar::Archive::new(Cursor::new(bytes.clone()));
        let mut members: BTreeMap<String, (usize, Entry)> = BTreeMap::new();
        let damaged = |_| Error::Message("The TAR header is damaged.");
        for (order, file) in archive.entries().map_err(damaged)?.enumerate() {
            if order >= MAX_ENTRIES {
                return Err(Error::Message(TOO_MANY));
            }
            let file = file.map_err(damaged)?;
            let path = String::from_utf8_lossy(&file.path_bytes()).into_owned();
            let kind = file.header().entry_type();
            let directory = kind.is_dir() || path.ends_with('/');
            if !directory && !kind.is_file() && !kind.is_contiguous() {
                members.remove(&path);
                continue;
            }
            let entry = Entry {
                size: file.size(),
                directory,
                modified: file.header().mtime().ok().map(|at| at as i64 * 1000),
                at: file.raw_file_position(),
                encrypted: false,
                path: path.clone(),
            };
            // Appended members replace earlier ones with the same path, as extraction does.
            members.insert(path, (order, entry));
        }
        let mut members: Vec<_> = members.into_values().collect();
        members.sort_by_key(|(order, _)| *order);
        Self::listed(members.into_iter().map(|(_, entry)| entry).collect(), bytes, false)
    }

    fn listed(entries: Vec<Entry>, bytes: Arc<[u8]>, zip: bool) -> Result<Self, Error> {
        if entries.is_empty() && !zip {
            return Err(Error::Message("This archive has no readable entries."));
        }
        Ok(Self { entries: entries.into(), bytes, zip })
    }

    /// The folders and files directly inside `folder`, which is empty or ends in a slash.
    pub fn rows(&self, folder: &str) -> Vec<Row> {
        let mut rows: BTreeMap<(bool, String, usize), Row> = BTreeMap::new();
        for (index, entry) in self.entries.iter().enumerate() {
            let parts = entry.path.split('/').filter(|part| !part.is_empty() && *part != ".");
            let mut path = parts.collect::<Vec<_>>().join("/");
            if entry.directory && !path.is_empty() {
                path.push('/');
            }
            let Some(rest) = path.strip_prefix(folder).filter(|rest| !rest.is_empty()) else {
                continue;
            };
            let (name, below) = rest.split_once('/').map_or((rest, None), |(a, b)| (a, Some(b)));
            let directory = below.is_some();
            let itself = below.is_none_or(str::is_empty);
            // `/a.txt` and `a.txt` are two members, so files are told apart by their index.
            let key = (!directory, name.to_owned(), if directory { 0 } else { index });
            let row = rows.entry(key).or_insert_with(|| Row {
                name: name.to_owned(),
                directory,
                size: 0,
                modified: None,
                entry: index,
            });
            row.size += entry.size;
            if itself {
                row.modified = entry.modified;
            }
        }
        let mut rows: Vec<Row> = rows.into_values().collect();
        rows.sort_by_cached_key(|row| (!row.directory, row.name.to_lowercase()));
        rows
    }

    pub fn read(&self, entry: usize, password: Option<&str>) -> Result<Vec<u8>, Error> {
        let entry =
            self.entries.get(entry).ok_or(Error::Message("This archive entry is unavailable."))?;
        if entry.size > MAX_MEMBER {
            return Err(Error::Message("Entry previews are limited to 10 MB."));
        }
        if !self.zip {
            let from = entry.at as usize;
            let bytes = self.bytes.get(from..from + entry.size as usize);
            return bytes.map(<[u8]>::to_vec).ok_or(Error::Message(DAMAGED));
        }
        let mut archive = ZipArchive::new(Cursor::new(self.bytes.clone())).map_err(unreadable)?;
        let index = entry.at as usize;
        let file = match (entry.encrypted, password) {
            (true, None) => return Err(Error::Password(false)),
            (true, Some(password)) => archive.by_index_decrypt(index, password.as_bytes()),
            (false, _) => archive.by_index(index),
        };
        let file = file.map_err(|error| match error {
            ZipError::InvalidPassword => Error::Password(true),
            _ => Error::Message("This file uses encryption that the preview cannot open."),
        })?;
        let mut bytes = Vec::new();
        // The stated size is the archive's claim, so the limit holds while it expands.
        match file.take(MAX_MEMBER + 1).read_to_end(&mut bytes) {
            Ok(_) if bytes.len() as u64 > MAX_MEMBER => Err(Error::Message(EXPANDED)),
            Ok(_) => Ok(bytes),
            // Old ZIP encryption accepts one wrong password in 256 and then fails the checksum.
            Err(_) if entry.encrypted => Err(Error::Password(true)),
            Err(_) => Err(Error::Message(DAMAGED)),
        }
    }
}

fn unreadable(_: ZipError) -> Error {
    Error::Message(UNREADABLE)
}

fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, Error> {
    let length = bytes.len() as u64;
    let limit = MAX_BYTES.max(length).min(length * MAX_RATIO);
    let mut expanded = Vec::new();
    let read = MultiGzDecoder::new(bytes).take(limit + 1).read_to_end(&mut expanded);
    match read {
        Ok(_) if expanded.len() as u64 > limit => Err(Error::Message(EXPANDED)),
        Ok(_) => Ok(expanded),
        Err(_) => Err(Error::Message("Could not preview this file.")),
    }
}

fn starts_with_tar_header(bytes: &[u8]) -> bool {
    let Some(block) = bytes.get(..512) else { return false };
    let header = tar::Header::from_byte_slice(block);
    let sum: u32 = block[..148].iter().chain(&block[156..]).map(|byte| u32::from(*byte)).sum();
    header.cksum().is_ok_and(|stored| stored == sum + 8 * 32)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn tarball(files: &[(&str, &str)]) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        for (path, text) in files {
            let mut header = tar::Header::new_gnu();
            header.set_size(text.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(1_700_000_000);
            header.set_cksum();
            builder.append_data(&mut header, path, text.as_bytes()).unwrap();
        }
        builder.into_inner().unwrap()
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    fn names(archive: &Archive, folder: &str) -> Vec<String> {
        archive.rows(folder).into_iter().map(|row| row.name).collect()
    }

    #[test]
    fn a_gzipped_tar_lists_folders_first_and_its_last_copy_wins() {
        let files =
            [("./b.txt", "old"), ("src/z/deep.rs", "fn"), ("A.txt", "a"), ("./b.txt", "new!")];
        // A plain `.gz` name still opens as a TAR when its first header holds.
        let archive = Archive::open("backup.gz", gzip(&tarball(&files)).into()).unwrap();
        assert_eq!(names(&archive, ""), ["src", "A.txt", "b.txt"]);
        assert_eq!(names(&archive, "src/"), ["z"]);
        let row = archive.rows("").remove(2);
        assert_eq!((row.size, row.modified), (4, Some(1_700_000_000_000)));
        assert_eq!(archive.read(row.entry, None).unwrap(), b"new!");
    }

    #[test]
    fn a_lone_gzip_member_is_its_own_archive() {
        let archive = Archive::open("notes.txt.gz", gzip(b"hello").into()).unwrap();
        assert_eq!(names(&archive, ""), ["notes.txt"]);
        assert_eq!(archive.read(0, None).unwrap(), b"hello");
    }

    #[test]
    fn a_locked_zip_lists_and_asks_for_its_password() {
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("open.txt", options).unwrap();
        writer.write_all(b"open").unwrap();
        let locked = options.with_aes_encryption(zip::AesMode::Aes256, "sesame");
        writer.start_file("dir/secret.txt", locked).unwrap();
        writer.write_all(b"secret").unwrap();
        let bytes = writer.finish().unwrap().into_inner();

        let archive = Archive::open("a.zip", bytes.into()).unwrap();
        assert_eq!(names(&archive, ""), ["dir", "open.txt"]);
        assert_eq!(archive.read(0, None).unwrap(), b"open");
        assert_eq!(archive.read(1, None), Err(Error::Password(false)));
        assert_eq!(archive.read(1, Some("wrong")), Err(Error::Password(true)));
        assert_eq!(archive.read(1, Some("sesame")).unwrap(), b"secret");
    }

    #[test]
    fn bytes_that_are_no_archive_say_so() {
        let open = |name| Archive::open(name, vec![1u8; 600].into()).err();
        assert_eq!(open("a.zip"), Some(Error::Message(UNREADABLE)));
        assert!(matches!(open("a.tar"), Some(Error::Message(_))));
    }
}

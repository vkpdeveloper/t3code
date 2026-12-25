//! The zip archives Office files, OpenDocument files and ebooks are.

use std::collections::HashMap;
use std::io::{self, Cursor, Read};
use std::sync::Arc;

use zip::ZipArchive;

use super::{BROKEN, PROTECTED, xml};
use crate::picture::{Budget, Picture};
use crate::state::Failure;

const ENTRIES: usize = 20_000;
/// Everything in the archive, unpacked.
const EXPANDED: u64 = 512 << 20;
/// One part of it.
const PART: u64 = 128 << 20;

pub struct Package {
    zip: ZipArchive<Cursor<Arc<[u8]>>>,
}

/// Where a part points, by the id it uses for it.
pub type Relations = HashMap<String, Relation>;

pub struct Relation {
    pub kind: String,
    /// A path in the package, or an address outside it.
    pub target: String,
}

impl Package {
    /// Opens an archive after unpacking it once into nothing, since the sizes it states for
    /// itself cannot be trusted.
    pub fn open(bytes: &Arc<[u8]>) -> Result<Self, Failure> {
        // The container Office wraps around files it encrypts.
        if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
            return Err(PROTECTED.into());
        }
        let zip = ZipArchive::new(Cursor::new(bytes.clone()));
        let mut zip = zip.map_err(|_| Failure::from(BROKEN))?;
        if zip.len() > ENTRIES {
            return Err("This file contains too many archive entries to preview.".into());
        }
        let mut left = EXPANDED;
        for index in 0..zip.len() {
            let Ok(entry) = zip.by_index(index) else {
                continue;
            };
            left -= io::copy(&mut entry.take(left), &mut io::sink()).unwrap_or(0);
            if left == 0 {
                return Err("The expanded document is too large to preview safely.".into());
            }
        }
        Ok(Self { zip })
    }

    pub fn bytes(&mut self, path: &str) -> Option<Vec<u8>> {
        let entry = self.zip.by_name(path.trim_start_matches('/')).ok()?;
        let mut bytes = Vec::new();
        entry.take(PART).read_to_end(&mut bytes).ok()?;
        Some(bytes)
    }

    pub fn text(&mut self, path: &str) -> Option<String> {
        let bytes = self.bytes(path)?;
        let text = crate::text::decode(&bytes).ok()?;
        Some(text.into_owned())
    }

    pub fn relations(&mut self, part: &str) -> Relations {
        let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
        let path = if folder.is_empty() {
            format!("_rels/{name}.rels")
        } else {
            format!("{folder}/_rels/{name}.rels")
        };
        let Some(source) = self.text(&path) else {
            return Relations::new();
        };
        let root = xml::parse(&source).unwrap_or_default();
        let relation = |element: &xml::Element<'_>| {
            let target = element.get("Target")?;
            let outside = element.get("TargetMode") == Some("External");
            let kind = element.get("Type").unwrap_or_default().rsplit('/').next()?.to_owned();
            let target = if outside { target.to_owned() } else { resolve(folder, target) };
            Some((element.get("Id")?.to_owned(), Relation { kind, target }))
        };
        root.all("Relationship").filter_map(relation).collect()
    }
}

/// A path written from inside `folder`, from the package's root.
pub fn resolve(folder: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    let base = if path.starts_with('/') { "" } else { folder };
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

/// A picture shown in several places is decoded once.
#[derive(Default)]
pub struct Pictures {
    budget: Budget,
    read: HashMap<String, Option<Picture>>,
}

impl Pictures {
    pub fn read(&mut self, package: &mut Package, path: String) -> Option<Picture> {
        let budget = &mut self.budget;
        let read = |path: &String| budget.read(&package.bytes(path)?);
        self.read.entry(path).or_insert_with_key(read).clone()
    }
}

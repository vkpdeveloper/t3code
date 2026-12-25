//! Links drawn over a page. Only web addresses and places in the same file are kept.

use std::collections::HashMap;

use hayro::hayro_interpret::TransformExt;
use hayro::hayro_syntax::Pdf;
use hayro::hayro_syntax::object::{Array, Dict, Name, ObjectIdentifier, String as PdfString};
use hayro::hayro_syntax::page::Page;
use hayro::kurbo::{Point, Rect};

const LINKS: usize = 2000;
const NAMES: usize = 50_000;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    Web(String),
    Page(usize),
}

#[derive(Clone, Debug)]
pub struct Link {
    /// `x, y, width, height` in page points from the top left.
    pub area: [f32; 4],
    pub target: Target,
}

/// Where the file's own links lead.
pub struct Places {
    pages: HashMap<ObjectIdentifier, usize>,
    named: HashMap<Vec<u8>, usize>,
}

impl Places {
    pub fn of(pdf: &Pdf) -> Self {
        let ids = pdf.pages().iter().enumerate();
        let pages = ids.filter_map(|(index, page)| Some((page.raw().obj_id()?, index))).collect();
        let mut places = Self { pages, named: HashMap::new() };
        let Some(root) = pdf.xref().get::<Dict<'_>>(pdf.xref().root_id()) else {
            return places;
        };
        if let Some(old) = root.get::<Dict<'_>>("Dests") {
            for name in old.keys() {
                if let Some(page) = places.destination(&old, name.as_str()) {
                    places.named.insert(name.as_str().as_bytes().to_vec(), page);
                }
            }
        }
        if let Some(tree) = root.get::<Dict<'_>>("Names").and_then(|names| names.get("Dests")) {
            places.names(&tree, 0);
        }
        places
    }

    fn names(&mut self, node: &Dict<'_>, depth: usize) {
        if depth > 16 || self.named.len() > NAMES {
            return;
        }
        if let Some(pairs) = node.get::<Array<'_>>("Names") {
            let mut pairs = pairs.flex_iter();
            while let Some(name) = pairs.next::<PdfString<'_>>() {
                let page = match pairs.next::<Array<'_>>() {
                    Some(place) => self.first_page(&place),
                    None => pairs
                        .next::<Dict<'_>>()
                        .and_then(|dict| self.first_page(&dict.get::<Array<'_>>("D")?)),
                };
                if let Some(page) = page {
                    self.named.insert(name.as_bytes().to_vec(), page);
                }
            }
        }
        if let Some(kids) = node.get::<Array<'_>>("Kids") {
            for kid in kids.iter::<Dict<'_>>() {
                self.names(&kid, depth + 1);
            }
        }
    }

    fn first_page(&self, place: &Array<'_>) -> Option<usize> {
        let page = place.raw_iter().next()?.as_obj_ref()?;
        self.pages.get(&page.into()).copied()
    }

    /// `dict[key]` as an explicit place, one wrapped in a dictionary, or a name for either.
    fn destination(&self, dict: &Dict<'_>, key: &str) -> Option<usize> {
        if let Some(place) = dict.get::<Array<'_>>(key) {
            return self.first_page(&place);
        }
        if let Some(wrapped) = dict.get::<Dict<'_>>(key) {
            return self.first_page(&wrapped.get::<Array<'_>>("D")?);
        }
        if let Some(name) = dict.get::<PdfString<'_>>(key) {
            return self.named.get(name.as_bytes()).copied();
        }
        let name = dict.get::<Name<'_>>(key)?;
        self.named.get(name.as_str().as_bytes()).copied()
    }

    pub fn links(&self, page: &Page<'_>) -> Vec<Link> {
        let Some(notes) = page.raw().get::<Array<'_>>("Annots") else {
            return Vec::new();
        };
        let upright = page.initial_transform(true).to_kurbo();
        let links = notes.iter::<Dict<'_>>().take(LINKS).filter_map(|note| {
            if note.get::<Name<'_>>("Subtype")?.as_str() != "Link" {
                return None;
            }
            let corners: Vec<f32> = note.get::<Array<'_>>("Rect")?.iter::<f32>().collect();
            let &[x0, y0, x1, y1] = corners.as_slice() else {
                return None;
            };
            let corner = |x: f32, y: f32| upright * Point::new(f64::from(x), f64::from(y));
            let area = Rect::from_points(corner(x0, y0), corner(x1, y1));
            let area = [area.x0, area.y0, area.width(), area.height()].map(|value| value as f32);
            Some(Link { area, target: self.target(&note)? })
        });
        links.collect()
    }

    fn target(&self, note: &Dict<'_>) -> Option<Target> {
        let Some(action) = note.get::<Dict<'_>>("A") else {
            return self.destination(note, "Dest").map(Target::Page);
        };
        match action.get::<Name<'_>>("S")?.as_str() {
            "URI" => {
                let address = action.get::<PdfString<'_>>("URI")?;
                let address = std::str::from_utf8(address.as_bytes()).ok()?.trim();
                crate::text::is_web(address).then(|| Target::Web(address.to_owned()))
            }
            "GoTo" => self.destination(&action, "D").map(Target::Page),
            _ => None,
        }
    }
}

//! Spreadsheets, Word and OpenDocument text, slides, and ebooks.

use std::sync::Arc;

use rune::{Cx, El, col};
use t3_core::App;

use crate::state::{Entry, Failure, Id};

mod chart;
mod epub;
mod number;
mod open_document;
mod package;
mod paged;
mod rtf;
pub mod sheet;
mod sheet_charts;
mod sheet_layout;
mod sheet_open;
mod slides;
mod word;
mod xml;

pub use chart::Chart;

const BROKEN: &str = "This file is damaged or is not a valid Office document.";
const CUT: &str = "Preview limited. Save it or open it in another app to read the full document.";

const PROTECTED: &str =
    "This file is protected with a password. Open it in another app to read it.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Xlsx,
    Xlsb,
    Xls,
    Ods,
    Docx,
    Odt,
    Rtf,
    Pptx,
    Odp,
    Epub,
}

impl Format {
    pub fn of(extension: &str) -> Option<Self> {
        Some(match extension {
            "xlsx" | "xlsm" | "xltx" | "xltm" => Self::Xlsx,
            "xlsb" => Self::Xlsb,
            "xls" => Self::Xls,
            "ods" => Self::Ods,
            "docx" | "docm" | "dotx" | "dotm" => Self::Docx,
            "odt" | "ott" => Self::Odt,
            "rtf" => Self::Rtf,
            "odp" | "otp" => Self::Odp,
            "pptx" | "pptm" | "potx" | "potm" | "ppsx" | "ppsm" => Self::Pptx,
            "epub" => Self::Epub,
            _ => return None,
        })
    }
}

pub enum Document {
    Sheets(sheet::Book),
    Text(word::Text),
    Slides(slides::Deck),
    Book(epub::Book),
}

impl Document {
    fn fit(&self) -> Option<&paged::Fit> {
        match self {
            Self::Text(text) => Some(&text.fit),
            Self::Slides(deck) => Some(&deck.fit),
            Self::Sheets(_) | Self::Book(_) => None,
        }
    }

    fn fit_mut(&mut self) -> Option<&mut paged::Fit> {
        match self {
            Self::Text(text) => Some(&mut text.fit),
            Self::Slides(deck) => Some(&mut deck.fit),
            Self::Sheets(_) | Self::Book(_) => None,
        }
    }
}

pub fn open(format: Format, bytes: &Arc<[u8]>) -> Result<Document, Failure> {
    match format {
        Format::Xlsx | Format::Xlsb | Format::Xls | Format::Ods => {
            sheet_open::open(format, bytes).map(Document::Sheets)
        }
        Format::Docx => word::open(bytes).map(Document::Text),
        Format::Odt => open_document::open_text(bytes).map(Document::Text),
        Format::Rtf => rtf::open(bytes).map(Document::Text),
        Format::Odp => open_document::open_slides(bytes).map(Document::Slides),
        Format::Pptx => slides::open(bytes).map(Document::Slides),
        Format::Epub => epub::open(bytes).map(Document::Book),
    }
}

pub fn view(app: &App, cx: &mut Cx<App>, id: Id, entry: &Entry, doc: &Document) -> El {
    let page = col().key(format!("document-{id}")).w_full().h_full().min_h(0.0);
    match doc {
        Document::Sheets(book) => sheet::view(app, id, entry, book, page),
        Document::Text(text) => word::view(app, id, entry, text, page),
        Document::Slides(deck) => slides::view(app, id, entry, deck, page),
        Document::Book(book) => epub::view(app, cx, id, entry, book, page),
    }
}

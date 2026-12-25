//! Parquet files, read into one packed run of text.

use std::borrow::Cow;
use std::fmt::Write;
use std::io::Read;
use std::ops::Range;
use std::sync::Arc;

use bytes::Bytes;
use parquet::basic::{Compression, LogicalType, TimeUnit};
use parquet::bloom_filter::Sbbf;
use parquet::column::page::{Page, PageMetadata, PageReader};
use parquet::errors::{ParquetError, Result as Parquet};
use parquet::file::metadata::RowGroupMetaData;
use parquet::file::reader::{FileReader, RowGroupReader, SerializedFileReader};
use parquet::file::serialized_reader::SerializedPageReader;
use parquet::record::Field;
use parquet::record::reader::RowIter;
use parquet::schema::types::Type;

use super::{COLUMNS, CUT_COLUMNS, ROWS, Rows};
use crate::state::{BROKEN, Failure};

const TEXT: usize = 256 << 20;
const CELLS: usize = 40_000_000;
/// One page of a column, unpacked.
const PAGE: u64 = 64 << 20;
const CUT_ROWS: &str = "Preview limited. Save it or open it in another app to read all of it.";

pub struct Packed {
    columns: Vec<String>,
    text: String,
    /// Where each cell ends, row by row.
    ends: Vec<u32>,
    rows: usize,
    pub notice: Option<&'static str>,
}

impl Packed {
    pub fn open(bytes: &Arc<[u8]>) -> Result<Self, Failure> {
        let broken = |_: ParquetError| Failure::from(BROKEN);
        let bytes = Bytes::from_owner(bytes.clone());
        let file = SerializedFileReader::new(bytes.clone()).map_err(broken)?;
        let fields = file.metadata().file_metadata().schema().get_fields();
        let nanoseconds: Vec<_> = fields.iter().map(|field| is_nanoseconds(field)).collect();
        let columns: Vec<_> =
            fields.iter().take(COLUMNS).map(|field| field.name().to_owned()).collect();
        let mut packed = Self {
            text: String::new(),
            ends: Vec::new(),
            rows: 0,
            notice: (fields.len() > COLUMNS).then_some(CUT_COLUMNS),
            columns,
        };
        for index in 0..file.num_row_groups() {
            let inner = file.get_row_group(index).map_err(broken)?;
            for column in inner.metadata().columns() {
                if matches!(column.compression(), Compression::BROTLI(_) | Compression::LZO) {
                    return Err("This file's compression is not supported.".into());
                }
            }
            let group = Unpacked { inner, bytes: bytes.clone() };
            for row in RowIter::from_row_group(None, &group).map_err(broken)? {
                let row = row.map_err(broken)?;
                if packed.text.len() > TEXT || packed.ends.len() > CELLS || packed.rows == ROWS {
                    packed.notice = Some(CUT_ROWS);
                    return Ok(packed);
                }
                let fields = row.into_columns().into_iter().take(COLUMNS);
                for ((_, field), nanoseconds) in fields.zip(&nanoseconds) {
                    packed.push(&field, *nanoseconds);
                }
                packed.rows += 1;
                packed.ends.resize(packed.rows * packed.columns.len(), packed.text.len() as u32);
            }
        }
        Ok(packed)
    }

    fn push(&mut self, field: &Field, nanoseconds: bool) {
        let text = &mut self.text;
        // Writing to a string cannot fail.
        let _ = match field {
            Field::Null => Ok(()),
            Field::Str(value) => text.write_str(value),
            Field::Bytes(value) => match value.as_utf8() {
                Ok(value) => text.write_str(value),
                Err(_) => value.data().iter().take(64).try_for_each(|b| write!(text, "{b:02x}")),
            },
            Field::Float(value) => write!(text, "{value:?}"),
            Field::Double(value) => write!(text, "{value:?}"),
            Field::Long(value) if nanoseconds => {
                write!(text, "{}", Field::TimestampMicros(value / 1000))
            }
            other => write!(text, "{other}"),
        };
        self.ends.push(text.len() as u32);
    }
}

fn is_nanoseconds(field: &Type) -> bool {
    let logical = field.get_basic_info().logical_type_ref();
    matches!(logical, Some(LogicalType::Timestamp(time)) if time.unit == TimeUnit::NANOS)
}

impl Rows for Packed {
    fn count(&self) -> usize {
        self.rows
    }

    fn columns(&self) -> &[String] {
        &self.columns
    }

    fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cow<'_, str>> {
        let first = row * self.columns.len();
        let end = |cell: usize| self.ends[cell] as usize;
        let start = |cell: usize| if cell == 0 { 0 } else { end(cell - 1) };
        cols.map(|col| self.text[start(first + col)..end(first + col)].into()).collect()
    }
}

/// Unpacks Zstandard and gzip pages here, where their size can be limited.
struct Unpacked<'a> {
    inner: Box<dyn RowGroupReader + 'a>,
    bytes: Bytes,
}

impl RowGroupReader for Unpacked<'_> {
    fn metadata(&self) -> &RowGroupMetaData {
        self.inner.metadata()
    }

    fn num_columns(&self) -> usize {
        self.inner.num_columns()
    }

    fn get_column_page_reader(&self, index: usize) -> Parquet<Box<dyn PageReader>> {
        let column = self.metadata().column(index);
        let gzip = match column.compression() {
            Compression::ZSTD(_) => false,
            Compression::GZIP(_) => true,
            _ => return self.inner.get_column_page_reader(index),
        };
        let builder = column.clone().into_builder();
        let raw = builder.set_compression(Compression::UNCOMPRESSED).build()?;
        let rows = usize::try_from(self.metadata().num_rows())?;
        let pages = SerializedPageReader::new(Arc::new(self.bytes.clone()), &raw, rows, None)?;
        Ok(Box::new(Pages { pages, gzip }))
    }

    fn get_column_bloom_filter(&self, _: usize) -> Option<&Sbbf> {
        None
    }

    fn get_row_iter(&self, projection: Option<Type>) -> Parquet<RowIter<'_>> {
        RowIter::from_row_group(projection, self)
    }
}

struct Pages {
    pages: SerializedPageReader<Bytes>,
    gzip: bool,
}

impl Pages {
    /// Unpacks what follows the first `plain` bytes.
    fn unpack(&self, bytes: &Bytes, plain: usize) -> Parquet<Bytes> {
        let failed = |error: &dyn std::fmt::Display| ParquetError::General(error.to_string());
        let packed = bytes.get(plain..).ok_or_else(|| failed(&"a page is cut short"))?;
        if packed.is_empty() {
            return Ok(bytes.clone());
        }
        let mut unpacked = bytes[..plain].to_vec();
        let read = if self.gzip {
            flate2::read::MultiGzDecoder::new(packed).take(PAGE).read_to_end(&mut unpacked)
        } else {
            let decoder = ruzstd::decoding::StreamingDecoder::new(packed);
            decoder.map_err(|error| failed(&error))?.take(PAGE).read_to_end(&mut unpacked)
        };
        match read {
            Ok(size) if (size as u64) < PAGE => Ok(unpacked.into()),
            Ok(_) => Err(failed(&"a page is too large")),
            Err(error) => Err(failed(&error)),
        }
    }
}

impl Iterator for Pages {
    type Item = Parquet<Page>;

    fn next(&mut self) -> Option<Self::Item> {
        self.get_next_page().transpose()
    }
}

impl PageReader for Pages {
    fn get_next_page(&mut self) -> Parquet<Option<Page>> {
        let Some(mut page) = self.pages.get_next_page()? else {
            return Ok(None);
        };
        match &mut page {
            Page::DataPage { buf, .. } | Page::DictionaryPage { buf, .. } => {
                *buf = self.unpack(buf, 0)?;
            }
            Page::DataPageV2 {
                buf,
                def_levels_byte_len,
                rep_levels_byte_len,
                is_compressed: true,
                ..
            } => {
                let levels = *def_levels_byte_len as usize + *rep_levels_byte_len as usize;
                *buf = self.unpack(buf, levels)?;
            }
            Page::DataPageV2 { .. } => {}
        }
        Ok(Some(page))
    }

    fn peek_next_page(&mut self) -> Parquet<Option<PageMetadata>> {
        self.pages.peek_next_page()
    }

    fn skip_next_page(&mut self) -> Parquet<()> {
        self.pages.skip_next_page()
    }
}

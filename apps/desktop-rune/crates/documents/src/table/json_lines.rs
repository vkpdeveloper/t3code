//! One JSON object to a line, with a column for every key any of them has.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use serde_json::Value;

use super::delimited::Text;
use super::{COLUMNS, LONG_RECORD, RECORD, ROWS, Rows, TOO_MANY_ROWS};
use crate::state::Failure;

/// Holds lines that are not objects.
const PLAIN: &str = "value";

pub struct JsonLines {
    text: Text,
    lines: Vec<Range<u32>>,
    columns: Vec<String>,
    pub cut: bool,
}

/// An object's keys and values in the order they are written.
struct Fields<V>(Vec<(String, V)>);

impl<'de, V: Deserialize<'de>> Deserialize<'de> for Fields<V> {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Object<V>(std::marker::PhantomData<V>);
        impl<'de, V: Deserialize<'de>> Visitor<'de> for Object<V> {
            type Value = Fields<V>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Fields(fields))
            }
        }
        from.deserialize_map(Object(std::marker::PhantomData))
    }
}

impl JsonLines {
    pub fn open(bytes: &Arc<[u8]>) -> Result<Self, Failure> {
        let text = Text::read(bytes)?;
        let bytes = text.bytes();
        let mut lines = Vec::new();
        let mut columns: Vec<String> = Vec::new();
        let mut known = HashMap::new();
        let mut cut = false;
        let mut at = 0;
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            let start = at;
            at += line.len();
            if line.len() > RECORD {
                return Err(LONG_RECORD.into());
            }
            let line = line.trim_ascii();
            if line.is_empty() {
                continue;
            }
            if lines.len() == ROWS {
                return Err(TOO_MANY_ROWS.into());
            }
            lines.push(start as u32..at as u32);
            let fields = match serde_json::from_slice::<Fields<IgnoredAny>>(line) {
                Ok(Fields(fields)) => fields,
                Err(_) => vec![(PLAIN.to_owned(), IgnoredAny)],
            };
            for (name, _) in fields {
                if known.contains_key(&name) {
                    continue;
                }
                if columns.len() == COLUMNS {
                    cut = true;
                    break;
                }
                known.insert(name.clone(), ());
                columns.push(name);
            }
        }
        Ok(Self { lines, columns, cut, text })
    }
}

fn plain(value: Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(text) => text,
        other => other.to_string(),
    }
}

impl Rows for JsonLines {
    fn count(&self) -> usize {
        self.lines.len()
    }

    fn columns(&self) -> &[String] {
        &self.columns
    }

    fn cells(&self, row: usize, cols: Range<usize>) -> Vec<Cow<'_, str>> {
        let line = &self.lines[row];
        let line = self.text.bytes()[line.start as usize..line.end as usize].trim_ascii();
        let mut fields = match serde_json::from_slice::<Fields<Value>>(line) {
            Ok(Fields(fields)) => fields,
            Err(_) => {
                let value = serde_json::from_slice(line)
                    .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(line).into_owned()));
                vec![(PLAIN.to_owned(), value)]
            }
        };
        let columns = self.columns[cols].iter();
        columns
            .map(|name| {
                let field = fields.iter_mut().rfind(|(key, _)| key == name);
                field.map_or(Cow::Borrowed(""), |(_, value)| plain(value.take()).into())
            })
            .collect()
    }

    fn whole(&self) -> Option<Cow<'_, str>> {
        Some(String::from_utf8_lossy(self.text.bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gathers_columns_in_the_order_they_appear() {
        let text = "{\"b\":1,\"a\":\"x\"}\n\n{\"a\":null,\"c\":[1,{\"d\":2}]}\n[3]\nnot json\n";
        let table = JsonLines::open(&Arc::from(text.as_bytes())).unwrap();
        assert_eq!(table.columns, ["b", "a", "c", "value"]);
        assert_eq!(table.cells(0, 0..4), ["1", "x", "", ""]);
        assert_eq!(table.cells(1, 1..3), ["", "[1,{\"d\":2}]"]);
        assert_eq!(table.cells(2, 3..4), ["[3]"]);
        assert_eq!(table.cells(3, 3..4), ["not json"]);
    }
}

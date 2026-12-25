//! Reads tables from a SQLite file held in memory, so the file itself is never opened or locked.

use std::io::Read;
use std::sync::Arc;

use rusqlite::types::ValueRef;
use rusqlite::{Connection, MAIN_DB};

pub const PAGE: u64 = 50;
const COLUMNS: usize = 50;
const TABLES: usize = 100;

const UNREADABLE: &str = "Could not preview this file.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    pub count: u64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Cell {
    Text(String),
    /// Only its size: the bytes are left out.
    Blob(u64),
}

#[derive(Default)]
pub struct Rows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<Cell>>,
}

/// Opens the database for each question. That keeps it off the UI thread without a connection to
/// share, and SQLite reads only the pages it needs.
fn connect(bytes: &[u8]) -> rusqlite::Result<Connection> {
    let mut connection = Connection::open_in_memory()?;
    // Bytes 18 and 19 say the database writes ahead to a second file, which memory cannot have.
    let (start, rest) = bytes.split_at(bytes.len().min(18));
    let source = start.chain(&[1, 1][..]).chain(rest.get(2..).unwrap_or_default());
    connection.deserialize_read_exact(MAIN_DB, source, bytes.len(), true)?;
    connection.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")?;
    Ok(connection)
}

pub fn tables(bytes: &Arc<[u8]>) -> Result<Vec<Table>, &'static str> {
    let read = || -> rusqlite::Result<Vec<Table>> {
        let connection = connect(bytes)?;
        let mut names = connection.prepare(
            "SELECT name FROM sqlite_schema WHERE type='table' AND substr(name, 1, 7) != 'sqlite_' \
             AND sql NOT LIKE 'CREATE VIRTUAL TABLE%' ORDER BY name LIMIT 101",
        )?;
        let names = names.query_map([], |row| row.get::<_, String>(0))?;
        let tables = names.map(|name| {
            let name = name?;
            Ok(Table { count: count(&connection, &name)?, name })
        });
        tables.collect()
    };
    let tables = read().map_err(|_| UNREADABLE)?;
    if tables.len() > TABLES {
        return Err("Database previews are limited to 100 tables.");
    }
    Ok(tables)
}

fn count(connection: &Connection, table: &str) -> rusqlite::Result<u64> {
    let ask = |hint: &str| {
        let sql = format!("SELECT count(*) FROM {}{hint}", quote(table));
        connection.query_row(&sql, [], |row| row.get::<_, i64>(0)).map(|count| count.max(0) as u64)
    };
    // Only the app that wrote the file has its own collations, so skip the indexes that need one.
    ask("").or_else(|_| ask(" NOT INDEXED"))
}

pub fn rows(bytes: &Arc<[u8]>, table: &str, page: u64) -> Result<Rows, &'static str> {
    let read = || -> rusqlite::Result<Rows> {
        let connection = connect(bytes)?;
        let mut info = connection.prepare(&format!("PRAGMA table_xinfo({})", quote(table)))?;
        // 1 marks a virtual table's hidden columns.
        let columns =
            info.query_map([], |row| Ok((row.get::<_, String>(1)?, row.get::<_, i64>(6)?)))?;
        let columns: Vec<String> = columns
            .filter_map(Result::ok)
            .filter(|(_, hidden)| *hidden != 1)
            .map(|(name, _)| name)
            .take(COLUMNS)
            .collect();
        let fields: Vec<String> = columns
            .iter()
            .map(|name| quote(name))
            .map(|field| {
                format!(
                    "CASE WHEN typeof({field}) = 'blob' THEN length({field}) \
                 ELSE substr(CAST({field} AS TEXT), 1, 1024) END"
                )
            })
            .collect();
        if fields.is_empty() {
            return Ok(Rows::default());
        }
        let sql = format!(
            "SELECT {} FROM {} LIMIT {PAGE} OFFSET {}",
            fields.join(","),
            quote(table),
            page * PAGE
        );
        let mut statement = connection.prepare(&sql)?;
        let rows = statement.query_map([], |row| {
            (0..fields.len()).map(|at| row.get_ref(at).map(cell)).collect::<Result<Vec<_>, _>>()
        })?;
        let rows = rows.collect::<Result<_, _>>()?;
        Ok(Rows { columns, rows })
    };
    read().map_err(|_| "This table is unavailable.")
}

fn cell(value: ValueRef<'_>) -> Cell {
    match value {
        ValueRef::Integer(size) => Cell::Blob(size.max(0) as u64),
        ValueRef::Text(text) => Cell::Text(String::from_utf8_lossy(text).into_owned()),
        _ => Cell::Text("NULL".into()),
    }
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_through_a_table_without_its_blobs() {
        let mut connection = Connection::open_in_memory().unwrap();
        let sql = "CREATE TABLE \"odd \"\"name\" (id INTEGER, note TEXT, raw BLOB);
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60)
            INSERT INTO \"odd \"\"name\" SELECT i, NULL, x'010203' FROM n;
            CREATE TABLE empty (a);";
        connection.execute_batch(sql).unwrap();
        let mut bytes = connection.serialize(MAIN_DB).unwrap().to_vec();
        bytes[18..20].copy_from_slice(&[2, 2]);
        let bytes: Arc<[u8]> = bytes.into();

        let found = tables(&bytes).unwrap();
        let summary: Vec<_> = found.iter().map(|it| (it.name.as_str(), it.count)).collect();
        assert_eq!(summary, [("empty", 0), ("odd \"name", 60)]);
        let page = rows(&bytes, "odd \"name", 1).unwrap();
        assert_eq!(page.columns, ["id", "note", "raw"]);
        assert_eq!(page.rows.len(), 10);
        let first = [Cell::Text("51".into()), Cell::Text("NULL".into()), Cell::Blob(3)];
        assert_eq!(page.rows[0], first);
        assert_eq!(rows(&bytes, "empty", 0).unwrap().rows.len(), 0);
        assert!(tables(&vec![7u8; 4096].into()).is_err());
    }
}

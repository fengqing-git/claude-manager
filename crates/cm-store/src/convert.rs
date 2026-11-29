//! Conversions between SQLite values and domain types. Timestamps are Unix milliseconds.

use std::error::Error;

use jiff::Timestamp;
use rusqlite::Row;
use rusqlite::types::{FromSql, Type};

/// Reads a column and converts it, reporting conversion failures with their cause.
pub(crate) fn converted<T, U, E>(
    row: &Row<'_>,
    column: &str,
    convert: impl FnOnce(T) -> Result<U, E>,
) -> rusqlite::Result<U>
where
    T: FromSql,
    E: Error + Send + Sync + 'static,
{
    let value: T = row.get(column)?;
    convert(value).map_err(|source| {
        let index = row.as_ref().column_index(column).unwrap_or_default();
        let kind = row
            .get_ref(index)
            .map_or(Type::Null, |value| value.data_type());
        rusqlite::Error::FromSqlConversionFailure(index, kind, Box::new(source))
    })
}

/// Reads a text column and parses it.
pub(crate) fn parsed<T, E>(
    row: &Row<'_>,
    column: &str,
    parse: impl FnOnce(&str) -> Result<T, E>,
) -> rusqlite::Result<T>
where
    E: Error + Send + Sync + 'static,
{
    converted(row, column, |text: String| parse(&text))
}

/// Like [`parsed`] for a nullable column.
pub(crate) fn parsed_optional<T, E>(
    row: &Row<'_>,
    column: &str,
    parse: impl FnOnce(&str) -> Result<T, E>,
) -> rusqlite::Result<Option<T>>
where
    E: Error + Send + Sync + 'static,
{
    converted(row, column, |text: Option<String>| {
        text.map(|text| parse(&text)).transpose()
    })
}

pub(crate) fn timestamp(row: &Row<'_>, column: &str) -> rusqlite::Result<Timestamp> {
    converted(row, column, Timestamp::from_millisecond)
}

/// Like [`timestamp`] for a nullable column.
pub(crate) fn optional_timestamp(
    row: &Row<'_>,
    column: &str,
) -> rusqlite::Result<Option<Timestamp>> {
    converted(row, column, |millis: Option<i64>| {
        millis.map(Timestamp::from_millisecond).transpose()
    })
}

pub(crate) fn millis(timestamp: Timestamp) -> i64 {
    timestamp.as_millisecond()
}

/// `timestamp` as it reads back: whole milliseconds.
pub(crate) fn to_millis(timestamp: Timestamp) -> Timestamp {
    Timestamp::from_millisecond(timestamp.as_millisecond()).unwrap_or(timestamp)
}

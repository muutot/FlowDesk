//! Optional lossless UTC-day archives inside the activity SQLite database.
//! Nothing creates this schema unless the archive operation is explicitly run.
use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use flate2::{bufread::GzDecoder, write::GzEncoder, Compression};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::analytics::Bucket;
use flowdesk_common::date::parse_canonical_date;


mod format;
mod store;
mod transfer;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use format::*;
#[allow(unused_imports)]
use store::*;
#[allow(unused_imports)]
use transfer::*;

pub use store::ArchiveOutcome;
pub use store::utc_day;

pub(crate) use format::read_bucket;
pub(crate) use store::{
    archive_one_day, decode_archive_day, rehydrate_days, table_exists,
    validate_archive_headers, ArchiveHeader,
};
pub(crate) use transfer::{coverage_start, visit_range};

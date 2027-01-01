//! Local minute-level activity journal. Never stores typed text or window titles.
use crate::data::EventKind;
use chrono::{Local, NaiveDate, TimeZone, Timelike};
use flowdesk_common::date::parse_canonical_date;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{ser::SerializeSeq, Deserialize, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::Arc;


mod model;
mod buffer;
mod summary;
mod store;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use model::*;
#[allow(unused_imports)]
use buffer::*;
#[allow(unused_imports)]
use summary::*;
#[allow(unused_imports)]
use store::*;

pub use model::Bucket;
pub use model::ActivityPoint;
pub use model::AppActivity;
pub use model::Session;
pub use model::ActivityReport;
pub use model::validate_range;
pub use model::{previous_period, MAX_COMPARE_DAYS};
pub use model::merge_pending;
pub use model::summarize;
pub use model::ActivityBase;
pub use model::ActivityArchiveSummary;
pub use buffer::ActivityBuffer;
pub use store::ActivityStore;
pub use store::ActivitySnapshot;

//! Optional lossless UTC-day archives inside the activity SQLite database.
//! Nothing creates this schema unless the archive operation is explicitly run.
use std::collections::BTreeSet;
use std::io::{Cursor, Read, Write};

use flate2::{bufread::GzDecoder, write::GzEncoder, Compression};
use rusqlite::{params, Connection, OptionalExtension, Transaction};
use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer};

use crate::analytics::Bucket;

const SECONDS_PER_DAY: i64 = 86_400;
const ARCHIVE_VERSION: i64 = 1;
const MAX_ROWS: usize = 100_000;
const MAX_COMPRESSED_BYTES: usize = 8 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 32 * 1024 * 1024;
const MAX_APP_BYTES: usize = 4096;
const MAX_ACTIVE_MASK: u64 = (1_u64 << 60) - 1;

#[derive(Debug)]
pub(crate) struct ArchiveOutcome {
    pub utc_day: i64,
    pub rows: usize,
    pub compressed_bytes: usize,
    pub uncompressed_bytes: usize,
}

pub(crate) fn utc_day(minute: i64) -> i64 {
    minute.div_euclid(SECONDS_PER_DAY)
}

pub(crate) fn table_exists(conn: &Connection) -> Result<bool, String> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='activity_archive')",
        [],
        |row| row.get(0),
    )
    .map_err(|e| format!("检查活动归档表失败：{e}"))
}

fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS activity_archive (
            utc_day INTEGER PRIMARY KEY, version INTEGER NOT NULL,
            min_date TEXT NOT NULL, max_date TEXT NOT NULL,
            row_count INTEGER NOT NULL, payload BLOB NOT NULL);
         CREATE INDEX IF NOT EXISTS activity_archive_dates ON activity_archive(min_date,max_date);",
    )
    .map_err(|e| format!("创建活动归档表失败：{e}"))
}

struct LimitedWriter<W> {
    inner: W,
    written: usize,
    limit: usize,
}
impl<W: Write> Write for LimitedWriter<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if bytes.len() > self.limit.saturating_sub(self.written) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "活动归档超过大小限制",
            ));
        }
        let n = self.inner.write(bytes)?;
        self.written += n;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.flush()
    }
}

fn validate_rows(rows: &[Bucket], day: i64) -> Result<(String, String), String> {
    if rows.is_empty() || rows.len() > MAX_ROWS {
        return Err("活动归档记录数量无效".into());
    }
    let mut previous: Option<(i64, &str)> = None;
    let mut min_date = rows[0].date.as_str();
    let mut max_date = min_date;
    for row in rows {
        if row.minute < 0 || row.minute % 60 != 0 || utc_day(row.minute) != day {
            return Err("活动归档包含无效或跨日分钟".into());
        }
        if row.date.len() != 10 || chrono::NaiveDate::parse_from_str(&row.date, "%Y-%m-%d").is_err()
        {
            return Err("活动归档日期无效".into());
        }
        if row.app.len() > MAX_APP_BYTES
            || row.keys > i64::MAX as u64
            || row.clicks > i64::MAX as u64
            || row.scrolls > i64::MAX as u64
            || row.active_mask > MAX_ACTIVE_MASK
        {
            return Err("活动归档字段超过范围".into());
        }
        let key = (row.minute, row.app.as_str());
        if previous.is_some_and(|last| last >= key) {
            return Err("活动归档分钟和应用未严格排序或重复".into());
        }
        previous = Some(key);
        min_date = min_date.min(row.date.as_str());
        max_date = max_date.max(row.date.as_str());
    }
    Ok((min_date.into(), max_date.into()))
}

fn pack(rows: &[Bucket], day: i64) -> Result<(Vec<u8>, usize, String, String), String> {
    let (min_date, max_date) = validate_rows(rows, day)?;
    let output = LimitedWriter {
        inner: Vec::new(),
        written: 0,
        limit: MAX_COMPRESSED_BYTES,
    };
    let encoder = GzEncoder::new(output, Compression::fast());
    let mut input = LimitedWriter {
        inner: encoder,
        written: 0,
        limit: MAX_DECODED_BYTES,
    };
    serde_json::to_writer(&mut input, rows).map_err(|e| format!("编码活动归档失败：{e}"))?;
    let uncompressed = input.written;
    let output = input
        .inner
        .finish()
        .map_err(|e| format!("压缩活动归档失败：{e}"))?;
    Ok((output.inner, uncompressed, min_date, max_date))
}

struct BoundedRows(Vec<Bucket>);
impl<'de> Deserialize<'de> for BoundedRows {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RowsVisitor;
        impl<'de> Visitor<'de> for RowsVisitor {
            type Value = BoundedRows;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("a bounded array of activity records")
            }
            fn visit_seq<A: SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<Self::Value, A::Error> {
                let mut rows = Vec::new();
                while let Some(row) = sequence.next_element::<Bucket>()? {
                    if rows.len() == MAX_ROWS {
                        return Err(de::Error::custom("活动归档记录过多"));
                    }
                    rows.push(row);
                }
                Ok(BoundedRows(rows))
            }
        }
        deserializer.deserialize_seq(RowsVisitor)
    }
}

fn unpack(
    payload: &[u8],
    day: i64,
    count: i64,
    min_date: &str,
    max_date: &str,
) -> Result<Vec<Bucket>, String> {
    if payload.is_empty()
        || payload.len() > MAX_COMPRESSED_BYTES
        || count <= 0
        || count > MAX_ROWS as i64
    {
        return Err("活动归档大小或记录数量无效".into());
    }
    let mut decoder = GzDecoder::new(Cursor::new(payload));
    let mut decoded = Vec::new();
    decoder
        .by_ref()
        .take((MAX_DECODED_BYTES + 1) as u64)
        .read_to_end(&mut decoded)
        .map_err(|e| format!("解压活动归档失败：{e}"))?;
    if decoded.len() > MAX_DECODED_BYTES {
        return Err("活动归档解压后超过大小限制".into());
    }
    if decoder.get_ref().position() != payload.len() as u64 {
        return Err("活动归档包含多余压缩内容".into());
    }
    let rows = serde_json::from_slice::<BoundedRows>(&decoded)
        .map_err(|e| format!("解析活动归档失败：{e}"))?
        .0;
    if rows.len() != count as usize {
        return Err("活动归档记录数量与元数据不符".into());
    }
    let bounds = validate_rows(&rows, day)?;
    if bounds.0 != min_date || bounds.1 != max_date {
        return Err("活动归档日期与元数据不符".into());
    }
    Ok(rows)
}

pub(crate) fn read_bucket(row: &rusqlite::Row<'_>) -> rusqlite::Result<Bucket> {
    let nonnegative = |index| -> rusqlite::Result<u64> {
        u64::try_from(row.get::<_, i64>(index)?).map_err(|_| rusqlite::Error::InvalidQuery)
    };
    Ok(Bucket {
        minute: row.get(0)?,
        date: row.get(1)?,
        app: row.get(2)?,
        keys: nonnegative(3)?,
        clicks: nonnegative(4)?,
        scrolls: nonnegative(5)?,
        active_mask: nonnegative(6)?,
    })
}

/// Move at most one complete UTC day older than cutoff_utc_day. Caller must
/// explicitly enable this operation; querying never initializes its table.
pub(crate) fn archive_one_day(
    conn: &mut Connection,
    cutoff_utc_day: i64,
) -> Result<Option<ArchiveOutcome>, String> {
    let cutoff = cutoff_utc_day
        .checked_mul(SECONDS_PER_DAY)
        .ok_or("活动归档截止日期溢出")?;
    init(conn)?;
    let tx = conn
        .transaction()
        .map_err(|e| format!("开启活动归档事务失败：{e}"))?;
    let first: Option<i64> = tx.query_row(
        "SELECT minute FROM minute_activity WHERE minute >= 0 AND minute < ?1 ORDER BY minute LIMIT 1",
        [cutoff], |row| row.get(0),
    ).optional().map_err(|e| format!("选择活动归档日期失败：{e}"))?;
    let Some(first) = first else { return Ok(None) };
    let day = utc_day(first);
    let end = (day + 1)
        .checked_mul(SECONDS_PER_DAY)
        .ok_or("活动归档日期溢出")?;
    let exists: bool = tx
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM activity_archive WHERE utc_day=?1)",
            [day],
            |r| r.get(0),
        )
        .map_err(|e| e.to_string())?;
    if exists {
        return Err("活动归档日期同时存在原始记录，拒绝覆盖归档".into());
    }
    let rows = {
        let mut query = tx
            .prepare(
                "SELECT minute,CASE WHEN length(CAST(date AS BLOB))=10 THEN date END,
             CASE WHEN length(CAST(app AS BLOB))<=?4 THEN app END,keys,clicks,scrolls,active_mask
             FROM minute_activity WHERE minute >= ?1 AND minute < ?2 ORDER BY minute,app LIMIT ?3",
            )
            .map_err(|e| e.to_string())?;
        let cursor = query
            .query_map(
                params![
                    day * SECONDS_PER_DAY,
                    end,
                    (MAX_ROWS + 1) as i64,
                    MAX_APP_BYTES as i64
                ],
                read_bucket,
            )
            .map_err(|e| e.to_string())?;
        let mut rows = Vec::new();
        let mut encoded_budget = 0_usize;
        for row in cursor {
            let row = row.map_err(|e| format!("读取活动归档原始记录失败：{e}"))?;
            // JSON escaping expands a byte by at most six bytes. Bound the
            // input Vec as well as the encoded/decoded compressed payload.
            encoded_budget = encoded_budget.saturating_add(row.app.len().saturating_mul(6) + 256);
            if encoded_budget > MAX_DECODED_BYTES || rows.len() == MAX_ROWS {
                return Err("活动归档单日记录超过大小或数量限制".into());
            }
            rows.push(row);
        }
        rows
    };
    let (payload, uncompressed_bytes, min_date, max_date) = pack(&rows, day)?;
    tx.execute(
        "INSERT INTO activity_archive(utc_day,version,min_date,max_date,row_count,payload) VALUES(?1,?2,?3,?4,?5,?6)",
        params![day, ARCHIVE_VERSION, min_date, max_date, rows.len() as i64, payload],
    ).map_err(|e| format!("保存活动归档失败：{e}"))?;
    tx.execute(
        "DELETE FROM minute_activity WHERE minute >= ?1 AND minute < ?2",
        params![day * SECONDS_PER_DAY, end],
    )
    .map_err(|e| format!("迁移活动归档原始记录失败：{e}"))?;
    let outcome = ArchiveOutcome {
        utc_day: day,
        rows: rows.len(),
        compressed_bytes: payload.len(),
        uncompressed_bytes,
    };
    tx.commit().map_err(|e| format!("提交活动归档失败：{e}"))?;
    Ok(Some(outcome))
}

fn read_archive_header(row: &rusqlite::Row<'_>) -> Result<(i64, String, String, i64), String> {
    let day: i64 = row.get(0).map_err(|e| e.to_string())?;
    let version: i64 = row.get(1).map_err(|e| e.to_string())?;
    if version != ARCHIVE_VERSION {
        return Err("活动归档版本不受支持".into());
    }
    if day < 0
        || day
            .checked_add(1)
            .and_then(|end| end.checked_mul(SECONDS_PER_DAY))
            .is_none()
    {
        return Err("活动归档 UTC 日期无效".into());
    }
    // Every caller selects these fields through a byte-length CASE. Invalid
    // or oversized strings become NULL without being copied into Rust.
    let min_date: Option<String> = row.get(2).map_err(|e| e.to_string())?;
    let max_date: Option<String> = row.get(3).map_err(|e| e.to_string())?;
    let min_date = min_date.ok_or("活动归档最早日期长度无效")?;
    let max_date = max_date.ok_or("活动归档最晚日期长度无效")?;
    if chrono::NaiveDate::parse_from_str(&min_date, "%Y-%m-%d").is_err()
        || chrono::NaiveDate::parse_from_str(&max_date, "%Y-%m-%d").is_err()
        || min_date > max_date
    {
        return Err("活动归档日期元数据无效".into());
    }
    let count: i64 = row.get(4).map_err(|e| e.to_string())?;
    if count <= 0 || count > MAX_ROWS as i64 {
        return Err("活动归档记录数量无效".into());
    }
    Ok((day, min_date, max_date, count))
}

/// Validated metadata for one archived UTC day. `payload_len` lets report
/// caches detect a payload replaced in place without decompressing it first.
#[derive(Clone, Debug)]
pub(crate) struct ArchiveHeader {
    pub utc_day: i64,
    pub version: i64,
    pub min_date: String,
    pub max_date: String,
    pub row_count: i64,
    pub payload_len: i64,
}

/// Validate all headers before trusting their dates to select payloads and
/// return the metadata needed to decode only the requested days. No compressed
/// data is read in this scan.
pub(crate) fn validate_archive_headers(
    conn: &Connection,
) -> Result<(Option<String>, Vec<ArchiveHeader>), String> {
    let mut query = conn
        .prepare(
            "SELECT utc_day,version,
         CASE WHEN length(CAST(min_date AS BLOB))=10 THEN min_date ELSE NULL END,
         CASE WHEN length(CAST(max_date AS BLOB))=10 THEN max_date ELSE NULL END,row_count,
         COALESCE(length(payload),-1)
         FROM activity_archive ORDER BY utc_day",
        )
        .map_err(|e| e.to_string())?;
    let mut cursor = query.query([]).map_err(|e| e.to_string())?;
    let mut earliest: Option<String> = None;
    let mut headers = Vec::new();
    while let Some(row) = cursor.next().map_err(|e| e.to_string())? {
        let (utc_day, min_date, max_date, row_count) = read_archive_header(row)?;
        let version: i64 = row.get(1).map_err(|e| e.to_string())?;
        let payload_len: i64 = row.get(5).map_err(|e| e.to_string())?;
        if earliest.as_ref().is_none_or(|date| min_date < *date) {
            earliest = Some(min_date.clone());
        }
        headers.push(ArchiveHeader {
            utc_day,
            version,
            min_date,
            max_date,
            row_count,
            payload_len,
        });
    }
    Ok((earliest, headers))
}

fn validate_headers(conn: &Connection) -> Result<Option<String>, String> {
    Ok(validate_archive_headers(conn)?.0)
}

/// Decode one already validated archive day for report rollups.
pub(crate) fn decode_archive_day(
    conn: &Connection,
    header: &ArchiveHeader,
) -> Result<Vec<Bucket>, String> {
    let payload: Option<Vec<u8>> = conn
        .query_row(
            "SELECT CASE WHEN length(payload)<=?2 THEN payload ELSE NULL END
             FROM activity_archive WHERE utc_day=?1",
            params![header.utc_day, MAX_COMPRESSED_BYTES as i64],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| e.to_string())?
        .flatten();
    let payload =
        payload.ok_or("活动归档在读取期间发生变化或压缩数据超过大小限制")?;
    unpack(
        &payload,
        header.utc_day,
        header.row_count,
        &header.min_date,
        &header.max_date,
    )
}

fn decode_archive_row(row: &rusqlite::Row<'_>) -> Result<(i64, Vec<Bucket>), String> {
    let (day, min_date, max_date, count) = read_archive_header(row)?;
    let payload: Option<Vec<u8>> = row.get(5).map_err(|e| e.to_string())?;
    let payload = payload.ok_or("活动归档压缩数据超过大小限制")?;
    Ok((day, unpack(&payload, day, count, &min_date, &max_date)?))
}

/// Reopen touched archived days before a flush or overwrite import, using the
/// caller's transaction so an ensuing write failure restores the archive.
pub(crate) fn rehydrate_days(
    tx: &Transaction<'_>,
    days: impl IntoIterator<Item = i64>,
) -> Result<(), String> {
    if !table_exists(tx)? {
        return Ok(());
    }
    for day in days.into_iter().collect::<BTreeSet<_>>() {
        let mut query = tx.prepare(
            "SELECT utc_day,version,
             CASE WHEN length(CAST(min_date AS BLOB))=10 THEN min_date ELSE NULL END,
             CASE WHEN length(CAST(max_date AS BLOB))=10 THEN max_date ELSE NULL END,row_count,
             CASE WHEN length(payload)<=?2 THEN payload ELSE NULL END FROM activity_archive WHERE utc_day=?1"
        ).map_err(|e| e.to_string())?;
        let mut cursor = query
            .query(params![day, MAX_COMPRESSED_BYTES as i64])
            .map_err(|e| e.to_string())?;
        let decoded = match cursor.next().map_err(|e| e.to_string())? {
            Some(row) => Some(decode_archive_row(row)?.1),
            None => None,
        };
        drop(cursor);
        drop(query);
        let Some(rows) = decoded else { continue };
        let mut insert = tx
            .prepare_cached("INSERT INTO minute_activity VALUES(?1,?2,?3,?4,?5,?6,?7)")
            .map_err(|e| e.to_string())?;
        for row in rows {
            insert
                .execute(params![
                    row.minute,
                    row.date,
                    row.app,
                    row.keys as i64,
                    row.clicks as i64,
                    row.scrolls as i64,
                    row.active_mask as i64
                ])
                .map_err(|e| format!("还原活动归档失败：{e}"))?;
        }
        drop(insert);
        tx.execute("DELETE FROM activity_archive WHERE utc_day=?1", [day])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Read in minute/app order while holding at most one decoded archived day.
pub(crate) fn visit_range(
    conn: &Connection,
    start: &str,
    end: &str,
    mut visit: impl FnMut(Bucket) -> Result<(), String>,
) -> Result<(), String> {
    let has_archive = table_exists(conn)?;
    if has_archive {
        validate_headers(conn)?;
    }
    let mut raw_query = conn.prepare(
        "SELECT minute,date,app,keys,clicks,scrolls,active_mask FROM minute_activity WHERE date BETWEEN ?1 AND ?2 ORDER BY minute,app"
    ).map_err(|e| e.to_string())?;
    let mut raw = raw_query
        .query_map(params![start, end], read_bucket)
        .map_err(|e| e.to_string())?;
    let mut next_raw = raw.next().transpose().map_err(|e| e.to_string())?;
    if has_archive {
        let mut query = conn.prepare(
            "SELECT utc_day,version,
             CASE WHEN length(CAST(min_date AS BLOB))=10 THEN min_date ELSE NULL END,
             CASE WHEN length(CAST(max_date AS BLOB))=10 THEN max_date ELSE NULL END,row_count,
             CASE WHEN length(payload)<=?3 THEN payload ELSE NULL END FROM activity_archive WHERE min_date<=?2 AND max_date>=?1 ORDER BY utc_day"
        ).map_err(|e| e.to_string())?;
        let mut archived = query
            .query(params![start, end, MAX_COMPRESSED_BYTES as i64])
            .map_err(|e| e.to_string())?;
        while let Some(block) = archived.next().map_err(|e| e.to_string())? {
            let (_, rows) = decode_archive_row(block)?;
            for row in rows
                .into_iter()
                .filter(|r| r.date.as_str() >= start && r.date.as_str() <= end)
            {
                let key = (row.minute, row.app.as_str());
                while next_raw
                    .as_ref()
                    .is_some_and(|r| (r.minute, r.app.as_str()) < key)
                {
                    visit(next_raw.take().unwrap())?;
                    next_raw = raw.next().transpose().map_err(|e| e.to_string())?;
                }
                if next_raw
                    .as_ref()
                    .is_some_and(|r| (r.minute, r.app.as_str()) == key)
                {
                    return Err("活动归档与原始分钟记录重复".into());
                }
                visit(row)?;
            }
        }
    }
    while let Some(row) = next_raw {
        visit(row)?;
        next_raw = raw.next().transpose().map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub(crate) fn coverage_start(conn: &Connection) -> Result<Option<String>, String> {
    let archived = if table_exists(conn)? {
        validate_headers(conn)?
    } else {
        None
    };
    let raw: Option<String> = conn
        .query_row("SELECT MIN(date) FROM minute_activity", [], |row| {
            row.get(0)
        })
        .map_err(|e| e.to_string())?;
    Ok(match (raw, archived) {
        (Some(raw), Some(archived)) => Some(raw.min(archived)),
        (raw, archived) => raw.or(archived),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch("CREATE TABLE minute_activity(minute INTEGER,date TEXT,app TEXT,keys INTEGER,clicks INTEGER,scrolls INTEGER,active_mask INTEGER,PRIMARY KEY(minute,app));").unwrap();
        conn
    }
    fn bucket(minute: i64, date: &str, app: &str) -> Bucket {
        Bucket {
            minute,
            date: date.into(),
            app: app.into(),
            keys: 3,
            clicks: 2,
            scrolls: 1,
            active_mask: (1 << 59) | 3,
        }
    }
    fn insert(conn: &Connection, rows: &[Bucket]) {
        for row in rows {
            conn.execute(
                "INSERT INTO minute_activity VALUES(?1,?2,?3,?4,?5,?6,?7)",
                params![
                    row.minute,
                    row.date,
                    row.app,
                    row.keys as i64,
                    row.clicks as i64,
                    row.scrolls as i64,
                    row.active_mask as i64
                ],
            )
            .unwrap();
        }
    }
    fn all(conn: &Connection, start: &str, end: &str) -> Result<Vec<Bucket>, String> {
        let mut rows = Vec::new();
        visit_range(conn, start, end, |row| {
            rows.push(row);
            Ok(())
        })?;
        Ok(rows)
    }
    fn equal(actual: &[Bucket], expected: &[Bucket]) {
        assert_eq!(
            serde_json::to_value(actual).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
    }

    #[test]
    fn disabled_read_does_not_create_archive_schema() {
        let conn = store();
        let rows = vec![bucket(0, "1970-01-01", "编辑器.exe")];
        insert(&conn, &rows);
        equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
        assert!(!table_exists(&conn).unwrap());
        assert_eq!(
            coverage_start(&conn).unwrap().as_deref(),
            Some("1970-01-01")
        );
    }

    #[test]
    fn one_day_archive_preserves_local_dates_order_and_complete_fields() {
        let mut conn = store();
        let rows = vec![
            bucket(0, "1969-12-31", "a.exe"),
            bucket(0, "1970-01-01", "b.exe"),
            bucket(86340, "1970-01-02", "a.exe"),
            bucket(86400, "1970-01-02", "recent.exe"),
        ];
        insert(&conn, &rows);
        let result = archive_one_day(&mut conn, 1).unwrap().unwrap();
        assert_eq!((result.utc_day, result.rows), (0, 3));
        assert!(result.compressed_bytes < result.uncompressed_bytes);
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM minute_activity", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
        equal(
            &all(&conn, "1970-01-01", "1970-01-01").unwrap(),
            &rows[1..2],
        );
        assert_eq!(
            coverage_start(&conn).unwrap().as_deref(),
            Some("1969-12-31")
        );
        assert!(archive_one_day(&mut conn, 1).unwrap().is_none());
    }

    #[test]
    fn archive_processes_at_most_one_old_day() {
        let mut conn = store();
        insert(
            &conn,
            &[
                bucket(0, "1970-01-01", "a"),
                bucket(86400, "1970-01-02", "b"),
                bucket(172800, "1970-01-03", "c"),
            ],
        );
        assert_eq!(archive_one_day(&mut conn, 2).unwrap().unwrap().utc_day, 0);
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(archive_one_day(&mut conn, 2).unwrap().unwrap().utc_day, 1);
        assert!(archive_one_day(&mut conn, 2).unwrap().is_none());
    }

    #[test]
    fn rehydrate_and_later_failed_write_roll_back_to_archive() {
        let mut conn = store();
        let rows = vec![bucket(0, "1970-01-01", "a"), bucket(60, "1970-01-01", "b")];
        insert(&conn, &rows);
        archive_one_day(&mut conn, 1).unwrap();
        {
            let tx = conn.transaction().unwrap();
            rehydrate_days(&tx, [0, 0]).unwrap();
            assert!(tx
                .execute(
                    "INSERT INTO minute_activity VALUES(0,'1970-01-01','a',1,1,1,1)",
                    []
                )
                .is_err());
        }
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM minute_activity", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        let tx = conn.transaction().unwrap();
        rehydrate_days(&tx, [0]).unwrap();
        tx.commit().unwrap();
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
    }

    #[test]
    fn failed_migration_preserves_raw_rows_and_archive_payload() {
        let mut conn = store();
        let rows = vec![bucket(0, "1970-01-01", "a")];
        insert(&conn, &rows);
        conn.execute_batch("CREATE TRIGGER reject_delete BEFORE DELETE ON minute_activity BEGIN SELECT RAISE(ABORT,'reject migration'); END;").unwrap();
        assert!(archive_one_day(&mut conn, 1).is_err());
        equal(&all(&conn, "0001-01-01", "9999-12-31").unwrap(), &rows);
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        conn.execute_batch("DROP TRIGGER reject_delete").unwrap();
        archive_one_day(&mut conn, 1).unwrap();
        conn.execute(
            "UPDATE activity_archive SET payload=?1",
            [b"corrupt".as_slice()],
        )
        .unwrap();
        assert!(all(&conn, "0001-01-01", "9999-12-31").is_err());
        {
            let tx = conn.transaction().unwrap();
            assert!(rehydrate_days(&tx, [0]).is_err());
        }
        assert_eq!(
            conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }

    #[test]
    fn metadata_dates_are_bounded_and_checked_before_range_filtering() {
        for (field, value) in [
            ("min_date", "x".repeat(1024 * 1024)),
            ("max_date", "x".repeat(1024 * 1024)),
            ("min_date", "2026-99-99".into()),
            ("max_date", "2026-99-99".into()),
            ("min_date", "1970-01-02".into()),
        ] {
            let mut conn = store();
            insert(&conn, &[bucket(0, "1970-01-01", "a")]);
            archive_one_day(&mut conn, 1).unwrap();
            conn.execute(&format!("UPDATE activity_archive SET {field}=?1"), [&value])
                .unwrap();
            // The requested range cannot hit this UTC day's original dates.
            // Invalid headers must still be reported rather than skipped.
            assert!(
                all(&conn, "2026-12-14", "2026-12-14").is_err(),
                "{field} must be validated before filtering"
            );
            assert!(coverage_start(&conn).is_err());
            {
                let tx = conn.transaction().unwrap();
                assert!(rehydrate_days(&tx, [0]).is_err());
            }
            assert_eq!(
                conn.query_row("SELECT COUNT(*) FROM activity_archive", [], |r| r
                    .get::<_, i64>(0))
                    .unwrap(),
                1
            );
        }
    }

    #[test]
    fn header_day_version_and_count_are_checked_before_range_filtering() {
        for update in [
            "UPDATE activity_archive SET utc_day=-1",
            "UPDATE activity_archive SET version=2",
            "UPDATE activity_archive SET row_count=0",
            "UPDATE activity_archive SET row_count=100001",
        ] {
            let mut conn = store();
            insert(&conn, &[bucket(0, "1970-01-01", "a")]);
            archive_one_day(&mut conn, 1).unwrap();
            conn.execute_batch(update).unwrap();
            assert!(all(&conn, "2026-12-14", "2026-12-14").is_err());
            assert!(coverage_start(&conn).is_err());
        }
    }

    #[test]
    fn decoder_rejects_corruption_metadata_duplicates_and_size_bombs() {
        let rows = vec![bucket(0, "1970-01-01", "a")];
        let (payload, _, min, max) = pack(&rows, 0).unwrap();
        assert!(unpack(&payload, 0, 2, &min, &max).is_err());
        assert!(unpack(&payload, 1, 1, &min, &max).is_err());
        assert!(unpack(&payload, 0, 1, "1970-01-02", &max).is_err());
        let mut trailing = payload.clone();
        trailing.extend_from_slice(b"extra");
        assert!(unpack(&trailing, 0, 1, &min, &max).is_err());
        let mut damaged = payload;
        let index = damaged.len() - 1;
        damaged[index] ^= 1;
        assert!(unpack(&damaged, 0, 1, &min, &max).is_err());
        assert!(pack(&[rows[0].clone(), rows[0].clone()], 0).is_err());
        let mut compressor = GzEncoder::new(Vec::new(), Compression::fast());
        let chunk = vec![b'x'; 1024 * 1024];
        for _ in 0..33 {
            compressor.write_all(&chunk).unwrap();
        }
        let bomb = compressor.finish().unwrap();
        assert!(unpack(&bomb, 0, 1, &min, &max)
            .unwrap_err()
            .contains("超过大小限制"));
    }
}

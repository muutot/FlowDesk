use super::*;

#[derive(Debug)]
pub struct ArchiveOutcome {
    pub utc_day: i64,
    pub rows: usize,
    pub compressed_bytes: usize,
    pub uncompressed_bytes: usize,
}

pub fn utc_day(minute: i64) -> i64 {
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

pub(super) fn init(conn: &Connection) -> Result<(), String> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS activity_archive (
            utc_day INTEGER PRIMARY KEY, version INTEGER NOT NULL,
            min_date TEXT NOT NULL, max_date TEXT NOT NULL,
            row_count INTEGER NOT NULL, payload BLOB NOT NULL);
         CREATE INDEX IF NOT EXISTS activity_archive_dates ON activity_archive(min_date,max_date);",
    )
    .map_err(|e| format!("创建活动归档表失败：{e}"))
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

pub(super) fn read_archive_header(row: &rusqlite::Row<'_>) -> Result<(i64, String, String, i64), String> {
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

pub(super) fn validate_headers(conn: &Connection) -> Result<Option<String>, String> {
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

pub(super) fn decode_archive_row(row: &rusqlite::Row<'_>) -> Result<(i64, Vec<Bucket>), String> {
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

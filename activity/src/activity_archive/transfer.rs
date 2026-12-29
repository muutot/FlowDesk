use super::*;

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

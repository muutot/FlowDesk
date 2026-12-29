use super::*;

pub(super) const SECONDS_PER_DAY: i64 = 86_400;

pub(super) const ARCHIVE_VERSION: i64 = 1;

pub(super) const MAX_ROWS: usize = 100_000;

pub(super) const MAX_COMPRESSED_BYTES: usize = 8 * 1024 * 1024;

pub(super) const MAX_DECODED_BYTES: usize = 32 * 1024 * 1024;

pub(super) const MAX_APP_BYTES: usize = 4096;

pub(super) const MAX_ACTIVE_MASK: u64 = (1_u64 << 60) - 1;

pub(super) struct LimitedWriter<W> {
    pub(super) inner: W,
    pub(super) written: usize,
    pub(super) limit: usize,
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

pub(super) fn validate_rows(rows: &[Bucket], day: i64) -> Result<(String, String), String> {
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

pub(super) fn pack(rows: &[Bucket], day: i64) -> Result<(Vec<u8>, usize, String, String), String> {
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

pub(super) struct BoundedRows(Vec<Bucket>);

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

pub(super) fn unpack(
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

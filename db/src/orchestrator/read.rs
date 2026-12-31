use super::*;

/// Result of a checked read plus whether it had to come from the local
/// fallback because the remote primary was unavailable.
pub struct CheckedRead<T> {
    pub value: T,
    pub degraded: bool,
}

/// A checked read falling back to an empty result must not masquerade as a
/// valid zero/empty dataset while the primary is unavailable.
pub(crate) trait ReadEmpty {
    fn read_is_empty(&self) -> bool;
}

impl<K, V, S: std::hash::BuildHasher> ReadEmpty for HashMap<K, V, S> {
    fn read_is_empty(&self) -> bool {
        self.is_empty()
    }
}

impl<T> ReadEmpty for Vec<T> {
    fn read_is_empty(&self) -> bool {
        self.is_empty()
    }
}

impl<T> ReadEmpty for Option<T> {
    fn read_is_empty(&self) -> bool {
        self.is_none()
    }
}

impl ReadEmpty for String {
    fn read_is_empty(&self) -> bool {
        // Export results are a JSON envelope; only an empty `records`
        // object/array means there is no data. Malformed or envelope-less
        // strings are treated as empty so fallback garbage is never served as
        // a valid export.
        match serde_json::from_str::<serde_json::Value>(self.trim()) {
            Ok(value) => match value.get("records") {
                Some(serde_json::Value::Object(records)) => records.is_empty(),
                Some(serde_json::Value::Array(records)) => records.is_empty(),
                _ => true,
            },
            Err(_) => true,
        }
    }
}

impl Database {
    /// Reset the degraded-read marker before building a fresh report.
    pub fn reset_read_degraded(&self) {
        self.read_degraded.store(false, Ordering::Relaxed);
    }

    pub fn read_degraded(&self) -> bool {
        self.read_degraded.load(Ordering::Relaxed)
    }

    /// Fallible read: errors are never converted into empty defaults. In
    /// fallback mode an empty local result is also refused because it cannot
    /// be distinguished from a missing day while the primary is unreachable.
    /// A remote primary whose circuit is open is skipped entirely so reports
    /// cannot stall on its network timeout.
    pub(super) fn read_checked<T: ReadEmpty>(
        &self,
        query: impl Fn(&dyn DatabaseBackend) -> Result<T, String>,
    ) -> Result<T, String> {
        self.read_checked_status(query).map(|read| read.value)
    }

    /// Checked read that also reports whether fallback data was served.
    pub(super) fn read_checked_status<T: ReadEmpty>(
        &self,
        query: impl Fn(&dyn DatabaseBackend) -> Result<T, String>,
    ) -> Result<CheckedRead<T>, String> {
        if self.inner.backend_type() == BackendType::Sqlite {
            return query(self.inner.as_ref()).map(|value| CheckedRead {
                value,
                degraded: false,
            });
        }
        let primary_error = if !self.primary_offline && self.remote_can_attempt() {
            let result = self
                .inner
                .ensure_ready()
                .and_then(|()| query(self.inner.as_ref()));
            match result {
                Ok(value) => {
                    self.mark_remote_success();
                    return Ok(CheckedRead {
                        value,
                        degraded: false,
                    });
                }
                Err(error) => {
                    self.mark_remote_failure();
                    error
                }
            }
        } else {
            "primary circuit open after recent failures".to_string()
        };
        let Some(fallback) = &self.fallback else {
            return Err(primary_error);
        };
        twarn!(
            "database",
            "Primary read failed ({}), reading from fallback",
            primary_error
        );
        match query(fallback.as_ref()) {
            Ok(value) if !value.read_is_empty() => {
                self.read_degraded.store(true, Ordering::Relaxed);
                Ok(CheckedRead {
                    value,
                    degraded: true,
                })
            }
            Ok(_) => Err(format!(
                "Primary: {}; fallback returned no data for this query",
                primary_error
            )),
            Err(fallback_err) => Err(format!(
                "Primary: {}; fallback: {}",
                primary_error, fallback_err
            )),
        }
    }

    /// Checked read that never falls back to the local offline buffer.
    /// Exports must be complete: the fallback only holds offline deltas, so a
    /// primary failure must surface instead of silently exporting a partial
    /// history. The remote circuit breaker still applies.
    pub(super) fn read_primary_checked<T>(
        &self,
        query: impl Fn(&dyn DatabaseBackend) -> Result<T, String>,
    ) -> Result<T, String> {
        if self.inner.backend_type() == BackendType::Sqlite {
            return query(self.inner.as_ref());
        }
        if self.primary_offline || !self.remote_can_attempt() {
            return Err("primary circuit open after recent failures".to_string());
        }
        let result = self
            .inner
            .ensure_ready()
            .and_then(|()| query(self.inner.as_ref()));
        match result {
            Ok(value) => {
                self.mark_remote_success();
                Ok(value)
            }
            Err(error) => {
                if error != crate::EXPORT_CANCELLED {
                    self.mark_remote_failure();
                }
                Err(error)
            }
        }
    }

    /// Load today's persisted counts, peaks and per-app totals or fail.
    /// In MongoDB-primary fallback mode, using the local fallback is allowed
    /// only when it actually holds data for the day; an empty fallback while
    /// the primary read fails must abort startup instead of seeding an empty
    /// base whose next flush would overwrite stored counts.
    pub fn load_day_base_checked(&self, date: &str) -> Result<DayBase, String> {
        self.load_day_base_checked_status(date)
            .map(|read| read.value)
    }

    /// Load a day base together with whether it came from the local fallback.
    pub fn load_day_base_checked_status(&self, date: &str) -> Result<CheckedRead<DayBase>, String> {
        let query = |backend: &dyn DatabaseBackend| -> Result<DayBase, String> {
            Ok(DayBase {
                counts: backend.get_local_stats_for_day(date)?,
                peaks: backend.get_daily_summary(date)?,
                apps: backend.get_local_daily_app_stats(date)?,
            })
        };
        match self.inner.backend_type() {
            BackendType::Sqlite => query(self.inner.as_ref()).map(|value| CheckedRead {
                value,
                degraded: false,
            }),
            BackendType::MongoDb => {
                // Only a real remote call may feed the circuit breaker; the
                // synthetic "circuit open" error must not extend the backoff.
                let remote_attempted = !self.primary_offline && self.remote_can_attempt();
                let primary_result = if remote_attempted {
                    self.inner
                        .ensure_ready()
                        .and_then(|()| query(self.inner.as_ref()))
                } else {
                    Err("primary circuit open after recent failures".to_string())
                };
                match primary_result {
                    Ok(base) => {
                        self.mark_remote_success();
                        Ok(CheckedRead {
                            value: base,
                            degraded: false,
                        })
                    }
                    Err(primary_err) => {
                        if remote_attempted {
                            self.mark_remote_failure();
                        }
                        let Some(fallback) = &self.fallback else {
                            return Err(primary_err);
                        };
                        twarn!(
                            "database",
                            "Primary base read failed ({}), trying fallback",
                            primary_err
                        );
                        let mut base = query(fallback.as_ref()).map_err(|fallback_err| {
                            format!("Primary: {}; fallback: {}", primary_err, fallback_err)
                        })?;
                        // A fallback base without a peak summary is incomplete
                        // (for example a counts-only mirror). Flushing a
                        // snapshot built from it would replace the whole day.
                        if base.peaks.is_none() {
                            return Err(format!(
                                "Primary: {}; fallback has no base summary for {}",
                                primary_err, date
                            ));
                        }
                        // Only trust the fallback summary when this session
                        // queued a summary/snapshot for the date or the day
                        // was mirrored from a complete primary state. Stale
                        // fallback peaks must not be replayed to the primary.
                        let summary_pending = self.pending_primary.iter().any(|p| {
                            p.date() == date
                                && matches!(
                                    p,
                                    PendingPrimaryWrite::Snapshot { .. }
                                        | PendingPrimaryWrite::Summary { .. }
                                )
                        });
                        let mirrored = if self.dirty_dates.contains(date) {
                            false
                        } else {
                            fallback.is_day_mirrored(date).map_err(|fallback_err| {
                                format!("Primary: {}; fallback: {}", primary_err, fallback_err)
                            })?
                        };
                        if !summary_pending && !mirrored {
                            base.peaks = None;
                        }
                        self.read_degraded.store(true, Ordering::Relaxed);
                        Ok(CheckedRead {
                            value: base,
                            degraded: true,
                        })
                    }
                }
            }
        }
    }

    pub fn dates_checked(&self) -> Result<Vec<String>, String> {
        self.read_checked(|b| b.get_dates())
    }
    pub fn export_checked(&self) -> Result<String, String> {
        self.read_primary_checked(|b| b.export_to_json("nested", None, None, &ExportProgress::new()))
    }
    pub fn export_range_checked(
        &self,
        format: &str,
        start: Option<&str>,
        end: Option<&str>,
        progress: &ExportProgress,
    ) -> Result<String, String> {
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
        let result = self.read_primary_checked(|b| b.export_to_json(format, start, end, progress));
        if progress.is_cancelled() {
            return Err(crate::EXPORT_CANCELLED.to_string());
        }
        result
    }
    pub fn stats_range_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, u64>, String> {
        self.stats_range_checked_status(start, end).map(|r| r.value)
    }
    pub fn stats_range_checked_status(
        &self,
        start: &str,
        end: &str,
    ) -> Result<CheckedRead<HashMap<String, u64>>, String> {
        self.read_checked_status(|b| b.get_stats_for_range(start, end))
    }
    pub fn daily_totals_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<Vec<(String, u64)>, String> {
        self.daily_totals_checked_status(start, end).map(|r| r.value)
    }
    pub fn daily_totals_checked_status(
        &self,
        start: &str,
        end: &str,
    ) -> Result<CheckedRead<Vec<(String, u64)>>, String> {
        self.read_checked_status(|b| b.get_daily_totals(start, end))
    }
    pub fn stats_day_checked(&self, date: &str) -> Result<HashMap<String, u64>, String> {
        self.read_checked(|b| b.get_stats_for_day(date))
    }
    pub fn summary_day_checked(&self, date: &str) -> Result<Option<(u64, u64)>, String> {
        self.read_checked(|b| b.get_daily_summary(date))
    }
    pub fn stats_by_day_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, HashMap<String, u64>>, String> {
        self.read_checked(|b| b.get_stats_by_day(start, end))
    }
    pub fn apps_by_day_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, HashMap<String, (u64, u64)>>, String> {
        self.read_checked(|b| b.get_daily_app_stats_by_day(start, end))
    }
    pub fn apps_checked(
        &self,
        start: &str,
        end: &str,
    ) -> Result<HashMap<String, (u64, u64)>, String> {
        self.apps_checked_status(start, end).map(|r| r.value)
    }
    pub fn apps_checked_status(
        &self,
        start: &str,
        end: &str,
    ) -> Result<CheckedRead<HashMap<String, (u64, u64)>>, String> {
        self.read_checked_status(|b| b.get_daily_app_stats_range(start, end))
    }
    pub fn peaks_checked(&self, start: &str, end: &str) -> Result<Vec<(String, u64, u64)>, String> {
        self.peaks_checked_status(start, end).map(|r| r.value)
    }
    pub fn peaks_checked_status(
        &self,
        start: &str,
        end: &str,
    ) -> Result<CheckedRead<Vec<(String, u64, u64)>>, String> {
        self.read_checked_status(|b| b.get_daily_summary_range(start, end))
    }
    pub(super) fn read_with_fallback<F, T>(&self, op_name: &str, primary: F) -> T
    where
        F: Fn(&dyn DatabaseBackend) -> Result<T, String>,
        T: Default,
    {
        let remote_primary = self.primary_is_remote();
        let allowed = !remote_primary || (!self.primary_offline && self.remote_can_attempt());
        let primary_result = if allowed {
            let result = if remote_primary {
                self.inner
                    .ensure_ready()
                    .and_then(|()| primary(self.inner.as_ref()))
            } else {
                primary(self.inner.as_ref())
            };
            if remote_primary {
                if result.is_ok() {
                    self.mark_remote_success();
                } else {
                    self.mark_remote_failure();
                }
            }
            result
        } else {
            Err("primary circuit open".to_string())
        };
        match primary_result {
            Ok(v) => v,
            Err(e) => {
                twarn!("database", "Primary {} failed: {}", op_name, e);
                if let Some(ref fb) = self.fallback {
                    twarn!("database", "Reading from fallback for {}", op_name);
                    primary(fb.as_ref()).unwrap_or_default()
                } else {
                    T::default()
                }
            }
        }
    }

}

impl Database {
    pub fn get_stats_for_day(&self, date_str: &str) -> HashMap<String, u64> {
        self.read_with_fallback("get_stats_for_day", |b| b.get_stats_for_day(date_str))
    }

    pub fn get_stats_for_range(&self, start_date: &str, end_date: &str) -> HashMap<String, u64> {
        self.read_with_fallback("get_stats_for_range", |b| {
            b.get_stats_for_range(start_date, end_date)
        })
    }

    pub fn get_daily_totals(&self, start_date: &str, end_date: &str) -> Vec<(String, u64)> {
        self.read_with_fallback("get_daily_totals", |b| {
            b.get_daily_totals(start_date, end_date)
        })
    }

}

impl Database {
    pub fn get_daily_summary(&self, date_str: &str) -> Option<(u64, u64)> {
        self.read_with_fallback("get_daily_summary", |b| b.get_daily_summary(date_str))
    }

    pub fn get_daily_summary_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> Vec<(String, u64, u64)> {
        self.read_with_fallback("get_daily_summary_range", |b| {
            b.get_daily_summary_range(start_date, end_date)
        })
    }

}

impl Database {
    pub fn get_daily_app_stats_range(
        &self,
        start_date: &str,
        end_date: &str,
    ) -> HashMap<String, (u64, u64)> {
        self.read_with_fallback("get_daily_app_stats_range", |b| {
            b.get_daily_app_stats_range(start_date, end_date)
        })
    }

}

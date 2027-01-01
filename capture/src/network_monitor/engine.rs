use super::*;

#[derive(Clone, Debug)]
pub(super) struct CounterSnapshot {
    pub(super) in_octets: u64,
    pub(super) out_octets: u64,
    pub(super) at_ms: u64,
}

/// Result of one `TrafficEngine::observe` call.
#[derive(Clone, Debug, Default)]
pub struct TickOutcome {
    pub live_up_bytes_per_sec: u64,
    pub live_down_bytes_per_sec: u64,
    pub tick_up_bytes: u64,
    pub tick_down_bytes: u64,
    pub interfaces: Vec<NetworkInterface>,
}

pub(super) fn cumulative(row: &InterfaceSample) -> u64 {
    row.in_octets.saturating_add(row.out_octets)
}

pub(super) fn pick_best<'a>(rows: impl Iterator<Item = &'a InterfaceSample>) -> Option<&'a InterfaceSample> {
    rows.max_by(|a, b| {
        cumulative(a)
            .cmp(&cumulative(b))
            .then_with(|| b.id.cmp(&a.id))
    })
}

/// Pure accumulation state: per-interface baselines, today totals, auto
/// selection and unflushed rolled-over days. No OS or wall-clock access.
pub struct TrafficEngine {
    pub(super) prev: HashMap<String, CounterSnapshot>,
    pub(super) last_tick_ms: Option<u64>,
    pub(super) auto_target: Option<String>,
    pub(super) auto_zero_ms: u64,
    pub(super) today: DailyTraffic,
    pub(super) rolled: Vec<DailyTraffic>,
    pub(super) dirty: bool,
}

impl TrafficEngine {
    pub fn new(today: DailyTraffic) -> Self {
        Self {
            prev: HashMap::new(),
            last_tick_ms: None,
            auto_target: None,
            auto_zero_ms: 0,
            today,
            rolled: Vec::new(),
            dirty: false,
        }
    }

    pub fn today(&self) -> &DailyTraffic {
        &self.today
    }

    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Forget the current automatic choice so the next tick re-evaluates.
    pub fn reset_auto(&mut self) {
        self.auto_target = None;
        self.auto_zero_ms = 0;
    }

    /// Drop counter baselines: the next tick only records a new baseline, so
    /// traffic during a paused/import gap is never attributed to the totals.
    pub fn clear_baselines(&mut self) {
        self.prev.clear();
        self.last_tick_ms = None;
        self.auto_zero_ms = 0;
    }

    /// Replace today's row (used after importing a backup) and clear any
    /// pending rolled days, which the caller has already flushed or merged
    /// into the store.
    pub fn set_today(&mut self, today: DailyTraffic) {
        self.today = today;
        self.rolled.clear();
        self.dirty = false;
        self.clear_baselines();
    }

    /// Switch the active day to `today_date`, starting from `base` (the
    /// persisted total for that date). The previous day is parked as a
    /// pending absolute row. If the target date already has an unflushed
    /// parked row (the clock fell back or returned to an earlier date), its
    /// bytes are merged into the new base instead of being overwritten by a
    /// delta-only total.
    pub fn roll_to_day(&mut self, today_date: &str, base: DailyTraffic) {
        if self.today.date == today_date {
            return;
        }
        let mut base = DailyTraffic {
            date: today_date.to_string(),
            up_bytes: base.up_bytes,
            down_bytes: base.down_bytes,
        };
        let mut restored_pending = false;
        if let Some(index) = self.rolled.iter().position(|row| row.date == today_date) {
            let parked = self.rolled.remove(index);
            base.up_bytes = base.up_bytes.max(parked.up_bytes);
            base.down_bytes = base.down_bytes.max(parked.down_bytes);
            restored_pending = parked.up_bytes > 0 || parked.down_bytes > 0;
        }
        if self.today.date.is_empty() {
            self.today = base;
            if restored_pending {
                self.dirty = true;
            }
            return;
        }
        let old = std::mem::replace(&mut self.today, base);
        if old.up_bytes > 0 || old.down_bytes > 0 {
            if let Some(existing) = self.rolled.iter_mut().find(|row| row.date == old.date) {
                existing.up_bytes = existing.up_bytes.max(old.up_bytes);
                existing.down_bytes = existing.down_bytes.max(old.down_bytes);
            } else {
                self.rolled.push(old);
            }
            self.dirty = true;
        } else if restored_pending {
            self.dirty = true;
        }
    }

    /// Rows that must be written to bring the store up to date. Includes days
    /// rolled over since the last successful flush and today when non-zero.
    pub fn pending_rows(&self) -> Vec<DailyTraffic> {
        let mut rows = self.rolled.clone();
        if !self.today.date.is_empty() && (self.today.up_bytes > 0 || self.today.down_bytes > 0) {
            rows.push(self.today.clone());
        }
        rows
    }

    pub fn mark_flushed(&mut self) {
        self.rolled.clear();
        self.dirty = false;
    }

    pub fn observe(
        &mut self,
        now_mono_ms: u64,
        now_wall_ms: i64,
        today_date: &str,
        rows: &[InterfaceSample],
        selection: &SelectionMode,
    ) -> TickOutcome {
        // Day rollover: park the finished day in `rolled` so the next flush
        // writes it before today's row replaces it. The monitor restores the
        // target day's persisted base with `roll_to_day` before observing; a
        // direct caller without a base keeps the historical zero-base switch.
        if self.today.date.is_empty() {
            self.today.date = today_date.to_string();
        } else if self.today.date != today_date {
            self.roll_to_day(
                today_date,
                DailyTraffic {
                    date: today_date.to_string(),
                    up_bytes: 0,
                    down_bytes: 0,
                },
            );
        }

        let had_prev = !self.prev.is_empty();
        let tick_elapsed = self
            .last_tick_ms
            .map(|previous| now_mono_ms.saturating_sub(previous))
            .unwrap_or(0);

        // Per-row deltas keyed by id. A row without a previous baseline only
        // records one: the counters' lifetime total must never be counted as
        // today's traffic.
        let mut deltas: HashMap<&str, (u64, u64)> = HashMap::with_capacity(rows.len());
        let mut rates: HashMap<&str, (u64, u64)> = HashMap::with_capacity(rows.len());
        let mut next_prev = HashMap::with_capacity(rows.len());
        for row in rows {
            let mut down_delta = 0u64;
            let mut up_delta = 0u64;
            let mut down_rate = 0u64;
            let mut up_rate = 0u64;
            if let Some(prev) = self.prev.get(&row.id) {
                // A decreased counter means a reset or adapter restart; treat
                // the drop as zero instead of an enormous wrapped delta.
                let received = row.in_octets.checked_sub(prev.in_octets).unwrap_or(0);
                let sent = row.out_octets.checked_sub(prev.out_octets).unwrap_or(0);
                down_delta = received;
                up_delta = sent;
                let elapsed = now_mono_ms.saturating_sub(prev.at_ms);
                if elapsed >= MIN_RATE_ELAPSED_MS && elapsed <= MAX_RATE_GAP_MS {
                    down_rate = received.saturating_mul(1000) / elapsed;
                    up_rate = sent.saturating_mul(1000) / elapsed;
                }
            }
            deltas.insert(row.id.as_str(), (down_delta, up_delta));
            rates.insert(row.id.as_str(), (down_rate, up_rate));
            next_prev.insert(
                row.id.clone(),
                CounterSnapshot {
                    in_octets: row.in_octets,
                    out_octets: row.out_octets,
                    at_ms: now_mono_ms,
                },
            );
        }
        self.prev = next_prev;

        let selected: Vec<String> = match selection {
            SelectionMode::Auto => {
                let up: Vec<&InterfaceSample> = rows.iter().filter(|r| r.is_up).collect();
                let hardware: Vec<&InterfaceSample> =
                    up.iter().copied().filter(|r| r.is_hardware).collect();
                let mut target = self
                    .auto_target
                    .clone()
                    .filter(|id| up.iter().any(|r| &r.id == id));
                if target.is_none() {
                    // Prefer a physical adapter (so a VPN/tunnel does not
                    // shadow Wi-Fi/Ethernet on the very first sample), but
                    // fall back to any connected adapter when none is up.
                    target = if hardware.is_empty() {
                        pick_best(up.iter().copied())
                    } else {
                        pick_best(hardware.iter().copied())
                    }
                    .map(|r| r.id.clone());
                    self.auto_zero_ms = 0;
                }
                let mut zero_ms = self.auto_zero_ms;
                if let Some(current) = target.as_deref() {
                    if had_prev {
                        let moved = deltas
                            .get(current)
                            .map(|(down, up)| down.saturating_add(*up))
                            .unwrap_or(0);
                        if moved == 0 {
                            zero_ms = zero_ms.saturating_add(tick_elapsed);
                        } else {
                            zero_ms = 0;
                        }
                    }
                    if zero_ms >= AUTO_RESELECT_MS {
                        // Idle for 30 s: hand over to the connected adapter
                        // with the largest cumulative traffic, even a virtual
                        // one, if it has moved more bytes than the current.
                        if let Some(best) = pick_best(up.iter().copied()) {
                            if best.id.as_str() != current {
                                let current_total = up
                                    .iter()
                                    .find(|r| r.id == current)
                                    .map(|r| cumulative(r))
                                    .unwrap_or(0);
                                if cumulative(best) > current_total {
                                    target = Some(best.id.clone());
                                }
                            }
                        }
                        zero_ms = 0;
                    }
                }
                self.auto_zero_ms = zero_ms;
                self.auto_target = target.clone();
                target.into_iter().collect()
            }
            SelectionMode::All => rows
                .iter()
                .filter(|r| r.is_up)
                .map(|r| r.id.clone())
                .collect(),
            SelectionMode::Specific(id) => {
                if rows.iter().any(|r| &r.id == id) {
                    vec![id.clone()]
                } else {
                    Vec::new()
                }
            }
        };

        let mut tick_down = 0u64;
        let mut tick_up = 0u64;
        let mut live_down_rate = 0u64;
        let mut live_up_rate = 0u64;
        for id in &selected {
            if let Some((down, up)) = deltas.get(id.as_str()) {
                tick_down = tick_down.saturating_add(*down);
                tick_up = tick_up.saturating_add(*up);
            }
            if let Some((down_rate, up_rate)) = rates.get(id.as_str()) {
                live_down_rate = live_down_rate.saturating_add(*down_rate);
                live_up_rate = live_up_rate.saturating_add(*up_rate);
            }
        }
        if tick_down > 0 || tick_up > 0 {
            self.today.down_bytes = self.today.down_bytes.saturating_add(tick_down);
            self.today.up_bytes = self.today.up_bytes.saturating_add(tick_up);
            self.dirty = true;
        }

        let mut interfaces: Vec<NetworkInterface> = rows
            .iter()
            .map(|row| {
                let (down_rate, up_rate) = rates.get(row.id.as_str()).copied().unwrap_or((0, 0));
                NetworkInterface {
                    id: row.id.clone(),
                    name: row.name.clone(),
                    description: row.description.clone(),
                    if_type: row.if_type,
                    is_up: row.is_up,
                    is_hardware: row.is_hardware,
                    link_speed_bps: row.link_speed_bps,
                    in_octets: row.in_octets,
                    out_octets: row.out_octets,
                    down_bytes_per_sec: down_rate,
                    up_bytes_per_sec: up_rate,
                }
            })
            .collect();
        interfaces.sort_by(|a, b| {
            b.is_hardware
                .cmp(&a.is_hardware)
                .then_with(|| b.is_up.cmp(&a.is_up))
                .then_with(|| {
                    b.in_octets
                        .saturating_add(b.out_octets)
                        .cmp(&a.in_octets.saturating_add(a.out_octets))
                })
                .then_with(|| a.name.cmp(&b.name))
        });

        self.last_tick_ms = Some(now_mono_ms);
        let _ = now_wall_ms; // wall time is stamped by the monitor, not the engine
        TickOutcome {
            live_up_bytes_per_sec: live_up_rate,
            live_down_bytes_per_sec: live_down_rate,
            tick_up_bytes: tick_up,
            tick_down_bytes: tick_down,
            interfaces,
        }
    }
}

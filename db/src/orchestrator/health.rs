use super::*;

/// Circuit breaker for the remote (MongoDB) side of either topology.
/// Consecutive failures open the circuit for an exponentially growing cooldown
/// so a black-holed server cannot block every save/report on its timeout.
pub(crate) struct RemoteHealth {
    pub(crate) failures: u32,
    pub(crate) retry_at: Option<Instant>,
    pub(crate) base_backoff: Duration,
    pub(crate) max_backoff: Duration,
    /// Monotonic counter bumped whenever the circuit state changes, so report
    /// caches computed under an older health state are not reused.
    pub(crate) revision: u64,
}

impl Default for RemoteHealth {
    fn default() -> Self {
        Self {
            failures: 0,
            retry_at: None,
            base_backoff: Duration::from_secs(5),
            max_backoff: Duration::from_secs(60),
            revision: 0,
        }
    }
}

impl Database {
    pub(crate) fn health_guard(&self) -> std::sync::MutexGuard<'_, RemoteHealth> {
        self.remote_health
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(crate) fn remote_can_attempt(&self) -> bool {
        let health = self.health_guard();
        health.retry_at.map_or(true, |at| Instant::now() >= at)
    }

    pub(super) fn mark_remote_failure(&self) {
        let mut health = self.health_guard();
        health.failures = health.failures.saturating_add(1);
        let exponent = health.failures.saturating_sub(1).min(16);
        let delay = health
            .base_backoff
            .saturating_mul(1u32 << exponent)
            .min(health.max_backoff);
        health.retry_at = Some(Instant::now() + delay);
        health.revision = health.revision.saturating_add(1);
    }

    pub(super) fn mark_remote_success(&self) {
        let mut health = self.health_guard();
        if health.failures != 0 || health.retry_at.is_some() {
            health.failures = 0;
            health.retry_at = None;
            health.revision = health.revision.saturating_add(1);
        }
    }

    /// Monotonic revision of the remote circuit-breaker state. Changes whenever
    /// a failure is recorded or a successful call clears backoff, letting
    /// report caches discard results computed under a different health state.
    pub fn health_revision(&self) -> u64 {
        self.health_guard().revision
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_remote_backoff_for_test(&self) {
        self.mark_remote_success();
    }

}

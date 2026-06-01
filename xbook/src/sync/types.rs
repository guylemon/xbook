//! Sync domain types: `SyncMode`, `PageKnownStats`, `SyncResult`, and `SyncApiStats`.

use crate::api::rate_limit::RateLimitInfo;

/// How the engine walks the bookmarks API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SyncMode {
    /// Paginate from page 1 until `next_token` is absent (initial or `--full`).
    Full,
    /// Resume an interrupted full sync using `KEY_LAST_SYNC_PAGINATION_TOKEN`.
    FullResume,
    /// Fetch from page 1; stop after two consecutive all-known pages (default).
    #[default]
    Incremental,
}

/// Per-page classification for incremental early-stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PageKnownStats {
    pub total: usize,
    pub known: usize,
    pub new: usize,
}

/// Per-run API quota telemetry aggregated across bookmark page fetches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SyncApiStats {
    /// Minimum `x-rate-limit-remaining` observed on successful page responses.
    pub rate_limit_remaining_min: Option<u32>,
    /// Count of HTTP 429 backoff sleeps performed during the run.
    pub rate_limit_retries: u32,
}

impl SyncApiStats {
    /// Incorporates `info.remaining` into `rate_limit_remaining_min` (min across pages).
    pub fn observe_rate_limit(&mut self, info: &RateLimitInfo) {
        if let Some(remaining) = info.remaining {
            self.rate_limit_remaining_min = Some(match self.rate_limit_remaining_min {
                Some(current) => current.min(remaining),
                None => remaining,
            });
        }
    }

    /// Increments retry counter (call once per 429 sleep in backoff wrapper).
    pub fn record_rate_limit_retry(&mut self) {
        self.rate_limit_retries += 1;
    }
}

/// Outcome of a completed or partially completed sync run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncResult {
    pub mode: SyncMode,
    pub pages_fetched: usize,
    pub tweets_upserted: usize,
    pub tweets_new: usize,
    /// `true` when incremental mode stopped before exhausting pagination.
    pub stopped_early: bool,
    /// `true` when the run finished its mode-specific termination condition.
    pub completed: bool,
    /// Per-run API quota telemetry aggregated across bookmark page fetches.
    pub api_stats: SyncApiStats,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::rate_limit::RateLimitInfo;

    #[test]
    fn observe_rate_limit_tracks_minimum_remaining_across_pages() {
        let mut stats = SyncApiStats::default();

        stats.observe_rate_limit(&RateLimitInfo {
            limit: Some(100),
            remaining: Some(42),
            reset_at: None,
        });
        assert_eq!(stats.rate_limit_remaining_min, Some(42));

        stats.observe_rate_limit(&RateLimitInfo {
            limit: Some(100),
            remaining: Some(10),
            reset_at: None,
        });
        assert_eq!(stats.rate_limit_remaining_min, Some(10));

        stats.observe_rate_limit(&RateLimitInfo {
            limit: Some(100),
            remaining: Some(25),
            reset_at: None,
        });
        assert_eq!(stats.rate_limit_remaining_min, Some(10));
    }

    #[test]
    fn observe_rate_limit_preserves_min_when_later_remaining_is_none() {
        let mut stats = SyncApiStats::default();

        stats.observe_rate_limit(&RateLimitInfo {
            limit: Some(100),
            remaining: Some(10),
            reset_at: None,
        });
        assert_eq!(stats.rate_limit_remaining_min, Some(10));

        stats.observe_rate_limit(&RateLimitInfo {
            limit: Some(100),
            remaining: None,
            reset_at: None,
        });
        assert_eq!(stats.rate_limit_remaining_min, Some(10));
    }

    #[test]
    fn observe_rate_limit_ignores_missing_remaining() {
        let mut stats = SyncApiStats::default();

        stats.observe_rate_limit(&RateLimitInfo {
            limit: Some(100),
            remaining: None,
            reset_at: None,
        });
        assert_eq!(stats.rate_limit_remaining_min, None);

        stats.observe_rate_limit(&RateLimitInfo {
            limit: Some(100),
            remaining: Some(5),
            reset_at: None,
        });
        assert_eq!(stats.rate_limit_remaining_min, Some(5));
    }

    #[test]
    fn record_rate_limit_retry_increments_counter() {
        let mut stats = SyncApiStats::default();
        assert_eq!(stats.rate_limit_retries, 0);

        stats.record_rate_limit_retry();
        stats.record_rate_limit_retry();
        assert_eq!(stats.rate_limit_retries, 2);
    }
}

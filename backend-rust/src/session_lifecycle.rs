//! Detached-session grace period, measured conservatively by registry sweeps.
//! Registry owns one Arc. Any additional handle protects an active attachment
//! or an in-flight upgrade. The registry lock serializes lookup and removal.
use std::{sync::Mutex, time::{Duration, Instant}};

pub(crate) const DETACHED_GRACE: Duration = Duration::from_secs(30 * 60);

pub(crate) struct DetachedClock {
    last_held: Mutex<Instant>,
}

impl Default for DetachedClock {
    fn default() -> Self { Self { last_held: Mutex::new(Instant::now()) } }
}

impl DetachedClock {
    pub(crate) fn observe(&self, now: Instant, held: bool) -> bool {
        let Ok(mut last) = self.last_held.lock() else { return false; };
        if held {
            *last = now;
            false
        } else {
            now.saturating_duration_since(*last) >= DETACHED_GRACE
        }
    }

    // Refresh when a lookup returns a handle even if the attachment opens
    // and closes between two sweeps.
    pub(crate) fn touch(&self) {
        let _ = self.observe(Instant::now(), true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn held_handles_protect_sessions_and_refresh_the_grace_period() {
        let clock = DetachedClock::default();
        let start = Instant::now();
        assert!(!clock.observe(start, true));
        assert!(!clock.observe(start + DETACHED_GRACE - Duration::from_secs(1), false));
        assert!(!clock.observe(start + DETACHED_GRACE, true));
        assert!(!clock.observe(start + DETACHED_GRACE * 2 - Duration::from_secs(1), false));
        assert!(clock.observe(start + DETACHED_GRACE * 2, false));
    }
}

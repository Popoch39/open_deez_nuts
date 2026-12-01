//! Time source, injected so that tests can drive time by hand.

use std::time::{Instant, SystemTime};

pub trait Clock: Send + Sync {
    fn now(&self) -> Instant;
    /// Calendar time, for what Deezer wants dated (a Listen's start).
    fn system_time(&self) -> SystemTime;
}

/// The real monotonic clock.
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn system_time(&self) -> SystemTime {
        SystemTime::now()
    }
}

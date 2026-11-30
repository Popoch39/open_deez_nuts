use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use odn::clock::Clock;

/// The calendar time at which every [`ManualClock`] starts, as Unix seconds.
pub const CLOCK_START_UNIX_SECONDS: u64 = 1_796_077_512;

/// A clock that only moves when the test says so.
pub struct ManualClock {
    start: Instant,
    elapsed: Mutex<Duration>,
}

impl ManualClock {
    pub fn new() -> Self {
        Self {
            start: Instant::now(),
            elapsed: Mutex::new(Duration::ZERO),
        }
    }

    fn elapsed(&self) -> Duration {
        *self.elapsed.lock().expect("clock lock poisoned")
    }

    pub fn advance(&self, by: Duration) {
        *self.elapsed.lock().expect("clock lock poisoned") += by;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        self.start + self.elapsed()
    }

    fn system_time(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(CLOCK_START_UNIX_SECONDS) + self.elapsed()
    }
}

//! Client-side limit on requests to Deezer (ADR 0002, guardrail 4).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// At most `max_requests` in any `window`. Kept well under what Deezer
/// tolerates: a third-party client was reported blocked after a few hundred
/// searches a day.
pub struct RateLimiter {
    max_requests: usize,
    window: Duration,
    /// When each request still inside the window was sent, oldest first.
    sent: VecDeque<Instant>,
}

impl RateLimiter {
    pub fn new(max_requests: usize, window: Duration) -> Self {
        Self {
            max_requests,
            window,
            sent: VecDeque::with_capacity(max_requests),
        }
    }

    /// Takes slots for `requests` sent `now`, or says how long to wait for
    /// them all to be free.
    pub fn acquire(&mut self, now: Instant, requests: usize) -> Result<(), Duration> {
        while self
            .sent
            .front()
            .is_some_and(|&sent| now.duration_since(sent) >= self.window)
        {
            self.sent.pop_front();
        }
        let free = self.max_requests.saturating_sub(self.sent.len());
        if requests <= free {
            self.sent.extend(std::iter::repeat_n(now, requests));
            return Ok(());
        }
        // Enough slots are free once the oldest ones in the way have left
        // the window.
        let blocking = self.sent.get(requests - free - 1).copied().unwrap_or(now);
        Err(self.window.saturating_sub(now.duration_since(blocking)))
    }
}

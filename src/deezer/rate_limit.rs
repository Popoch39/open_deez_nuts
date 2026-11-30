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

    /// Takes a slot for a request sent `now`, or says how long to wait for
    /// one.
    pub fn acquire(&mut self, now: Instant) -> Result<(), Duration> {
        while self
            .sent
            .front()
            .is_some_and(|&sent| now.duration_since(sent) >= self.window)
        {
            self.sent.pop_front();
        }
        match self.sent.front() {
            Some(&oldest) if self.sent.len() >= self.max_requests => {
                Err(self.window - now.duration_since(oldest))
            }
            _ => {
                self.sent.push_back(now);
                Ok(())
            }
        }
    }
}

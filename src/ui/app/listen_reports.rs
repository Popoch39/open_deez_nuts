//! The Listens on their way to Deezer. Every one must get there (ADR 0002),
//! so none is dropped for the rate limit: it waits for its turn.

use std::collections::VecDeque;
use std::time::Instant;

use crate::deezer::Listen;

pub(super) struct ListenReports {
    /// Waiting to be sent, oldest first.
    pending: VecDeque<Listen>,
    /// Until when the rate limit holds pending Listens back.
    postponed_until: Option<Instant>,
    in_flight: usize,
}

impl ListenReports {
    pub(super) fn new() -> Self {
        Self {
            pending: VecDeque::new(),
            postponed_until: None,
            in_flight: 0,
        }
    }

    /// Queues `listen`, to be sent after those already waiting.
    pub(super) fn push(&mut self, listen: Listen) {
        self.pending.push_back(listen);
    }

    /// Takes the oldest pending Listen to send it, unless the rate limit
    /// holds them back.
    pub(super) fn next_due(&mut self, now: Instant) -> Option<Listen> {
        if self.postponed_until.is_some_and(|until| now < until) {
            return None;
        }
        self.postponed_until = None;
        self.pending.pop_front()
    }

    /// Records that `next_due`'s Listen went out.
    pub(super) fn sent(&mut self) {
        self.in_flight += 1;
    }

    /// Puts `listen`, which the rate limit held back, first again, and holds
    /// every pending Listen back until `until`.
    pub(super) fn postpone(&mut self, listen: Listen, until: Instant) {
        self.pending.push_front(listen);
        self.postponed_until = Some(until);
    }

    /// Records the answer to a Listen sent: `refused` carries it back when
    /// Deezer did not count it, to go first once it can be sent again.
    pub(super) fn reported(&mut self, refused: Option<Listen>) {
        self.in_flight -= 1;
        if let Some(listen) = refused {
            self.pending.push_front(listen);
        }
    }

    /// Whether Listens are still on their way to Deezer.
    pub(super) fn is_reporting(&self) -> bool {
        !self.pending.is_empty() || self.in_flight > 0
    }
}

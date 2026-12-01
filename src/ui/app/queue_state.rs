//! The Queue being played, where it was started from, and the Mix that
//! extends it.

use std::time::Instant;

use crate::deezer::{ListenContext, Track, TrackId};
use crate::queue::Queue;

/// Identifies one Queue, so that a Mix asked for by a Queue that has since
/// been replaced is dropped when it arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct QueueId(u64);

pub(super) struct QueueState {
    queue: Option<Queue>,
    id: QueueId,
    /// Where the Listener started the Queue from, for its Listens.
    context: Option<ListenContext>,
    mix_retry: Option<MixRetry>,
}

/// A Mix that could not be fetched for lack of network. It is asked for
/// again even if its seed has ended meanwhile, so that the music resumes
/// once the network is back.
struct MixRetry {
    queue: QueueId,
    seed: Track,
    send_at: Instant,
}

impl QueueState {
    pub(super) fn new() -> Self {
        Self {
            queue: None,
            id: QueueId(0),
            context: None,
            mix_retry: None,
        }
    }

    /// Replaces the Queue with `queue`, started from `context`.
    pub(super) fn start(&mut self, queue: Queue, context: ListenContext) {
        self.queue = Some(queue);
        self.id = QueueId(self.id.0 + 1);
        self.context = Some(context);
    }

    pub(super) fn queue(&self) -> Option<&Queue> {
        self.queue.as_ref()
    }

    pub(super) fn queue_mut(&mut self) -> Option<&mut Queue> {
        self.queue.as_mut()
    }

    pub(super) fn id(&self) -> QueueId {
        self.id
    }

    /// The Track that plays after the current one.
    pub(super) fn next(&self) -> Option<&Track> {
        self.queue.as_ref().and_then(Queue::next)
    }

    /// Takes the next Track out, with where it is played from: the Mix that
    /// brought it, or where the Queue was started from.
    pub(super) fn advance(&mut self) -> Option<(Track, ListenContext)> {
        let queue = self.queue.as_mut()?;
        let track = queue.advance()?;
        let context = match queue.mix_seed_of(track.id) {
            Some(seed) => ListenContext::Mix { seed_id: seed.id },
            None => self.context.clone()?,
        };
        Some((track, context))
    }

    /// Whether a Mix that could not be fetched waits to be asked again.
    pub(super) fn is_retrying_mix(&self) -> bool {
        self.mix_retry.is_some()
    }

    /// Asks again later, at `send_at`, for the Mix seeded by `seed` that
    /// Queue `queue` could not fetch, if it is still the one played.
    pub(super) fn retry_mix(&mut self, queue: QueueId, seed: Track, send_at: Instant) {
        if queue == self.id {
            self.mix_retry = Some(MixRetry {
                queue,
                seed,
                send_at,
            });
        }
    }

    /// The seed of the Mix to ask for again now, if one is due; a retry for
    /// a Queue since replaced is dropped.
    pub(super) fn due_mix_retry(&mut self, now: Instant) -> Option<TrackId> {
        let retry = self.mix_retry.as_ref()?;
        if retry.queue != self.id {
            self.mix_retry = None;
            return None;
        }
        (retry.send_at <= now).then_some(retry.seed.id)
    }

    /// Takes the due retry, once it is sent: its Queue and seed.
    pub(super) fn mix_retry_sent(&mut self) -> Option<(QueueId, Track)> {
        self.mix_retry
            .take()
            .map(|MixRetry { queue, seed, .. }| (queue, seed))
    }

    pub(super) fn mix_retry_postponed(&mut self, until: Instant) {
        if let Some(retry) = &mut self.mix_retry {
            retry.send_at = until;
        }
    }

    /// Adds the Tracks of the Mix seeded by `seed` that Queue `queue` asked
    /// for, if it is still the one played.
    pub(super) fn add_mix(&mut self, queue: QueueId, seed: Track, tracks: Vec<Track>) {
        if let Some(current) = &mut self.queue
            && queue == self.id
        {
            current.add_mix(seed, tracks);
        }
    }
}

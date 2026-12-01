//! The Listener's Favorites as the player knows them: read once signed in,
//! then changed at once on each toggle while Deezer is told in the
//! background, and put back if Deezer could not be told.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

use crate::deezer::{ListenContext, TrackId};

pub(super) struct Favorites {
    ids: HashSet<TrackId>,
    /// When the ids are due to be read; `None` once they have been asked
    /// for.
    load_at: Option<Instant>,
    /// Toggles Deezer is yet to be told of, oldest first. They go one at a
    /// time, so that Deezer applies them in the order they were made.
    pending: VecDeque<Toggle>,
    /// Until when the rate limit or the network holds pending toggles back.
    postponed_until: Option<Instant>,
    /// Whether a toggle is on its way to Deezer.
    sending: bool,
    /// The last toggle of each Track, so that only the latest one is put
    /// back when it fails.
    latest: HashMap<TrackId, ToggleId>,
    last_toggle: ToggleId,
}

/// Identifies one toggle, so that a failed toggle overtaken by a later one
/// of the same Track leaves the heart as the later one set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ToggleId(u64);

/// A Track marked or unmarked as a Favorite, for Deezer to be told.
pub(super) struct Toggle {
    id: ToggleId,
    pub(super) track_id: TrackId,
    /// For the message when Deezer could not be told.
    pub(super) title: String,
    /// Whether the Track was marked, rather than unmarked.
    pub(super) favorite: bool,
    /// Where the Track was started from, which Deezer is sent along.
    pub(super) context: ListenContext,
}

impl Favorites {
    pub(super) fn new() -> Self {
        Self {
            ids: HashSet::new(),
            load_at: None,
            pending: VecDeque::new(),
            postponed_until: None,
            sending: false,
            latest: HashMap::new(),
            last_toggle: ToggleId(0),
        }
    }

    pub(super) fn contains(&self, track_id: TrackId) -> bool {
        self.ids.contains(&track_id)
    }

    /// The ids are to be read from Deezer from `at` on.
    pub(super) fn load_at(&mut self, at: Instant) {
        self.load_at = Some(at);
    }

    pub(super) fn is_load_due(&self, now: Instant) -> bool {
        self.load_at.is_some_and(|due| due <= now)
    }

    pub(super) fn load_sent(&mut self) {
        self.load_at = None;
    }

    pub(super) fn loaded(&mut self, ids: Vec<TrackId>) {
        self.ids = ids.into_iter().collect();
    }

    /// Marks Track `track_id` as a Favorite, or unmarks it if it is one,
    /// for Deezer to be told.
    pub(super) fn toggle(&mut self, track_id: TrackId, title: String, context: ListenContext) {
        let favorite = self.ids.insert(track_id);
        if !favorite {
            self.ids.remove(&track_id);
        }
        self.last_toggle = ToggleId(self.last_toggle.0 + 1);
        self.latest.insert(track_id, self.last_toggle);
        self.pending.push_back(Toggle {
            id: self.last_toggle,
            track_id,
            title,
            favorite,
            context,
        });
    }

    /// Takes the oldest toggle Deezer is yet to be told of, unless one is on
    /// its way or they are held back.
    pub(super) fn next_due(&mut self, now: Instant) -> Option<Toggle> {
        if self.sending || self.postponed_until.is_some_and(|until| now < until) {
            return None;
        }
        self.postponed_until = None;
        self.pending.pop_front()
    }

    pub(super) fn sent(&mut self) {
        self.sending = true;
    }

    /// Puts `toggle` first again, to be sent from `until` on, or as soon
    /// as there is a session Deezer accepts when `until` is `None`.
    pub(super) fn postpone(&mut self, toggle: Toggle, until: Option<Instant>) {
        self.sending = false;
        self.pending.push_front(toggle);
        self.postponed_until = until;
    }

    pub(super) fn told(&mut self) {
        self.sending = false;
    }

    /// Deezer could not be told of `toggle`: the Track goes back to what it
    /// was, unless it was toggled again since.
    pub(super) fn failed(&mut self, toggle: &Toggle) {
        self.sending = false;
        if self.latest.get(&toggle.track_id) != Some(&toggle.id) {
            return;
        }
        if toggle.favorite {
            self.ids.remove(&toggle.track_id);
        } else {
            self.ids.insert(toggle.track_id);
        }
    }
}

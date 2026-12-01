//! The Queue: the Tracks scheduled to play after the current one, and
//! where they come from.

use std::collections::{HashSet, VecDeque};

use crate::deezer::{Track, TrackId};

/// Fewer upcoming Tracks than this left in a Mix and it is extended, so
/// that it never runs dry.
const MIX_LOW_WATER: usize = 10;

/// Where the Tracks of a Queue come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// One Track, started on its own: nothing follows it.
    Track(Track),
    /// An Album, started from one of its Tracks: the Tracks after it follow.
    Album { tracks: Vec<Track> },
    /// An Artist's Top Tracks, started from one of them: the Tracks after it
    /// follow.
    TopTracks { tracks: Vec<Track> },
    /// The Favorites, started from one of them: the Tracks after it follow.
    Favorites { tracks: Vec<Track> },
    /// A Playlist, started from one of its Tracks: the Tracks after it
    /// follow.
    Playlist { tracks: Vec<Track> },
    /// A Mix seeded by `seed`.
    Mix { seed: Track },
}

#[derive(Debug, Clone)]
pub struct Queue {
    source: Source,
    upcoming: VecDeque<Track>,
    /// Every Track that has been in this Queue, so that extending a Mix
    /// does not bring back what was already heard or is still to come.
    seen: HashSet<TrackId>,
    /// The Tracks a Mix brought.
    from_mix: HashSet<TrackId>,
}

impl Queue {
    /// `track` alone, as when it is started from the search results.
    pub fn single(track: Track) -> Self {
        Self {
            seen: HashSet::from([track.id]),
            source: Source::Track(track),
            upcoming: VecDeque::new(),
            from_mix: HashSet::new(),
        }
    }

    /// Album `tracks` from the one at `start` onward, that Track itself
    /// excepted since it is the one to play now.
    pub fn album(tracks: Vec<Track>, start: usize) -> Self {
        Self {
            seen: tracks.iter().map(|track| track.id).collect(),
            upcoming: tracks.iter().skip(start + 1).cloned().collect(),
            source: Source::Album { tracks },
            from_mix: HashSet::new(),
        }
    }

    /// Top Tracks `tracks` from the one at `start` onward, that Track itself
    /// excepted since it is the one to play now.
    pub fn top_tracks(tracks: Vec<Track>, start: usize) -> Self {
        Self {
            seen: tracks.iter().map(|track| track.id).collect(),
            upcoming: tracks.iter().skip(start + 1).cloned().collect(),
            source: Source::TopTracks { tracks },
            from_mix: HashSet::new(),
        }
    }

    /// The playable Favorite `tracks` from the one at `start` onward, that
    /// Track itself excepted since it is the one to play now.
    pub fn favorites(tracks: Vec<Track>, start: usize) -> Self {
        Self {
            seen: tracks.iter().map(|track| track.id).collect(),
            upcoming: playable_after(&tracks, start),
            source: Source::Favorites { tracks },
            from_mix: HashSet::new(),
        }
    }

    /// The playable Playlist `tracks` from the one at `start` onward, that
    /// Track itself excepted since it is the one to play now.
    pub fn playlist(tracks: Vec<Track>, start: usize) -> Self {
        Self {
            seen: tracks.iter().map(|track| track.id).collect(),
            upcoming: playable_after(&tracks, start),
            source: Source::Playlist { tracks },
            from_mix: HashSet::new(),
        }
    }

    pub fn source(&self) -> &Source {
        &self.source
    }

    /// The Track that plays after the current one.
    pub fn next(&self) -> Option<&Track> {
        self.upcoming.front()
    }

    /// Every Track still to play, in order.
    pub fn upcoming(&self) -> impl Iterator<Item = &Track> {
        self.upcoming.iter()
    }

    /// Takes the next Track out, as it starts playing.
    pub fn advance(&mut self) -> Option<Track> {
        self.upcoming.pop_front()
    }

    /// Puts `track` back in front, as when the Listener steps back to the
    /// Track played before it.
    pub fn put_back(&mut self, track: Track) {
        self.upcoming.push_front(track);
    }

    /// The Track that comes before Track `track_id` in the source's own
    /// order, when the source has one.
    pub fn preceding(&self, track_id: TrackId) -> Option<&Track> {
        let (Source::Album { tracks }
        | Source::TopTracks { tracks }
        | Source::Favorites { tracks }
        | Source::Playlist { tracks }) = &self.source
        else {
            return None;
        };
        let position = tracks.iter().position(|track| track.id == track_id)?;
        tracks.get(position.checked_sub(1)?)
    }

    /// The seed of the Mix that brought Track `track_id`, if a Mix did.
    pub fn mix_seed_of(&self, track_id: TrackId) -> Option<&Track> {
        match &self.source {
            Source::Mix { seed } if self.from_mix.contains(&track_id) => Some(seed),
            _ => None,
        }
    }

    /// Whether a Mix should be fetched now: a Mix running low is extended,
    /// and any other Queue that has run out is replaced by one.
    pub fn wants_mix(&self) -> bool {
        match self.source {
            Source::Mix { .. } => self.upcoming.len() < MIX_LOW_WATER,
            Source::Track(_)
            | Source::Album { .. }
            | Source::TopTracks { .. }
            | Source::Favorites { .. }
            | Source::Playlist { .. } => self.upcoming.is_empty(),
        }
    }

    /// Adds the Tracks of a Mix seeded by `seed`: to the end of a Mix, or
    /// in place of a Queue that has run out.
    pub fn add_mix(&mut self, seed: Track, tracks: Vec<Track>) {
        if !matches!(self.source, Source::Mix { .. }) {
            self.source = Source::Mix { seed };
        }
        for track in tracks {
            if self.seen.insert(track.id) {
                self.from_mix.insert(track.id);
                self.upcoming.push_back(track);
            }
        }
    }
}

/// The playable `tracks` after the one at `start`, so that playback never
/// stops on a Track Deezer does not serve.
fn playable_after(tracks: &[Track], start: usize) -> VecDeque<Track> {
    tracks
        .iter()
        .skip(start + 1)
        .filter(|track| track.playable)
        .cloned()
        .collect()
}

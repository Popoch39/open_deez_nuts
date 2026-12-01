//! The daily cap on searches (ADR 0002, guardrail 4). The per-request rate
//! limit alone still allows thousands of searches a day, and a third-party
//! client was reported blocked by Deezer after a few hundred.
//!
//! The times of the searches sent are kept between launches, or quitting
//! would reset the count. Nothing else is: no query, nothing about the
//! account.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use crate::data_home;

/// Searches allowed in any `DAY`.
pub const DAILY_SEARCHES: usize = 300;
pub const DAY: Duration = Duration::from_secs(24 * 60 * 60);

const OWNER_ONLY_FILE: u32 = 0o600;
/// The directory is shared with the stored ARL.
const OWNER_ONLY_DIRECTORY: u32 = 0o700;

/// The searches sent in the last `DAY`, by calendar time so that the count
/// carries over from one launch to the next.
pub struct SearchCap {
    /// Oldest first.
    sent: Vec<SystemTime>,
}

impl SearchCap {
    pub fn new(mut sent: Vec<SystemTime>) -> Self {
        sent.sort();
        Self { sent }
    }

    /// Whether a search may be sent `now`, or how long until one may.
    pub fn check(&mut self, now: SystemTime) -> Result<(), Duration> {
        self.forget_before(now);
        if self.sent.len() < DAILY_SEARCHES {
            return Ok(());
        }
        // A search may go once enough of the oldest have left the day.
        let blocking = self.sent[self.sent.len() - DAILY_SEARCHES];
        let age = now.duration_since(blocking).unwrap_or(Duration::ZERO);
        Err(DAY.saturating_sub(age))
    }

    /// Counts a search sent `now`.
    pub fn record(&mut self, now: SystemTime) {
        self.forget_before(now);
        self.sent.push(now);
    }

    /// The searches still counted, oldest first.
    pub fn sent(&self) -> &[SystemTime] {
        &self.sent
    }

    fn forget_before(&mut self, now: SystemTime) {
        // A search dated after `now` means the calendar clock went back;
        // counting it from now bounds the wait to one day.
        for sent in &mut self.sent {
            *sent = (*sent).min(now);
        }
        self.sent.sort();
        self.sent
            .retain(|&sent| now.duration_since(sent).is_ok_and(|age| age < DAY));
    }
}

/// Where the times of the searches sent are kept between launches.
pub struct SearchTimesStore {
    path: PathBuf,
}

impl SearchTimesStore {
    pub fn default_location() -> io::Result<Self> {
        Ok(Self::in_data_home(&data_home::locate()?))
    }

    pub fn in_data_home(data_home: &Path) -> Self {
        Self {
            path: data_home.join("odn").join("searches"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The stored times; a line that does not read as one is skipped.
    pub fn load(&self) -> io::Result<Vec<SystemTime>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(text
                .lines()
                .filter_map(|line| line.trim().parse().ok())
                .map(|seconds| SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
                .collect()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    /// Stores `times` as Unix seconds, one per line.
    pub fn save(&self, times: &[SystemTime]) -> io::Result<()> {
        if let Some(directory) = self.path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(OWNER_ONLY_DIRECTORY)
                .create(directory)?;
        }
        let text: String = times
            .iter()
            .map(|time| {
                let seconds = time
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or(Duration::ZERO)
                    .as_secs();
                format!("{seconds}\n")
            })
            .collect();
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(OWNER_ONLY_FILE)
            .open(&self.path)?;
        // The mode above only applies to a new file.
        file.set_permissions(Permissions::from_mode(OWNER_ONLY_FILE))?;
        file.write_all(text.as_bytes())
    }
}

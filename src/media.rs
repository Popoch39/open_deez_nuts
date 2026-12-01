//! A Track's media as it arrives, decrypted and held in memory only
//! (ADR 0001), so that it can play before all of it has arrived.

use std::io;
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// What has arrived of a Track's media so far. Clones share it.
#[derive(Clone)]
pub struct Media(Arc<Mutex<Arrived>>);

/// Where what arrives is added. It holds the media weakly: once nothing
/// reads it any more, the download has no reason to go on.
pub struct MediaWriter(Weak<Mutex<Arrived>>);

struct Arrived {
    bytes: Vec<u8>,
    /// How long the media says it is, if it says.
    len: Option<u64>,
    end: Option<End>,
}

enum End {
    Complete,
    /// The rest will never arrive, for this reason.
    Broken(String),
}

impl Media {
    /// Media of `len` bytes, if known, of which nothing has arrived yet.
    pub fn arriving(len: Option<u64>) -> (Self, MediaWriter) {
        let capacity = len.and_then(|len| usize::try_from(len).ok()).unwrap_or(0);
        let media = Self(Arc::new(Mutex::new(Arrived {
            bytes: Vec::with_capacity(capacity),
            len,
            end: None,
        })));
        let writer = media.writer();
        (media, writer)
    }

    /// Another writer, to resume a download that stopped.
    pub fn writer(&self) -> MediaWriter {
        MediaWriter(Arc::downgrade(&self.0))
    }

    /// How long the media is: what it says, or all that arrived once it
    /// is complete.
    pub fn byte_len(&self) -> Option<u64> {
        let arrived = self.lock();
        arrived.len.or_else(|| {
            matches!(arrived.end, Some(End::Complete)).then_some(arrived.bytes.len() as u64)
        })
    }

    /// How many bytes have arrived.
    pub fn received(&self) -> u64 {
        self.lock().bytes.len() as u64
    }

    /// Whether nothing more will arrive: all of it did, or the rest never
    /// will.
    pub fn has_ended(&self) -> bool {
        self.lock().end.is_some()
    }

    /// Copies what has arrived from `position` on into `buf`. Never waits:
    /// fails with `WouldBlock` when nothing there has arrived yet but more
    /// is on its way, and reads nothing at the end of complete media.
    pub fn read_at(&self, position: u64, buf: &mut [u8]) -> io::Result<usize> {
        let arrived = self.lock();
        let start = usize::try_from(position).unwrap_or(usize::MAX);
        if let Some(available) = arrived.bytes.get(start..).filter(|rest| !rest.is_empty()) {
            let count = available.len().min(buf.len());
            buf[..count].copy_from_slice(&available[..count]);
            return Ok(count);
        }
        match &arrived.end {
            Some(End::Complete) => Ok(0),
            Some(End::Broken(reason)) => Err(io::Error::other(reason.clone())),
            None => Err(io::ErrorKind::WouldBlock.into()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Arrived> {
        self.0.lock().expect("media lock poisoned")
    }
}

impl MediaWriter {
    /// Adds `bytes` after those already arrived. Returns `false`, adding
    /// nothing, once nothing reads the media any more.
    pub fn append(&self, bytes: &[u8]) -> bool {
        self.with(|arrived| arrived.bytes.extend_from_slice(bytes))
    }

    /// How many bytes have arrived, or `None` once nothing reads the media
    /// any more.
    pub fn received(&self) -> Option<u64> {
        let arrived = self.0.upgrade()?;
        let received = arrived.lock().expect("media lock poisoned").bytes.len();
        Some(received as u64)
    }

    /// All of the media has arrived.
    pub fn complete(&self) {
        self.with(|arrived| arrived.end = Some(End::Complete));
    }

    /// The rest of the media will never arrive.
    pub fn break_off(&self, reason: String) {
        self.with(|arrived| arrived.end = Some(End::Broken(reason)));
    }

    fn with(&self, change: impl FnOnce(&mut Arrived)) -> bool {
        let Some(arrived) = self.0.upgrade() else {
            return false;
        };
        change(&mut arrived.lock().expect("media lock poisoned"));
        true
    }
}

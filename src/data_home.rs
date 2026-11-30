//! The XDG data directory, where what odn keeps between launches lives.

use std::io;
use std::path::PathBuf;

pub fn locate() -> io::Result<PathBuf> {
    // The XDG specification says to ignore a relative path.
    std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "neither XDG_DATA_HOME nor HOME is set",
            )
        })
}

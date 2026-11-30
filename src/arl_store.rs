//! Where the ARL is kept between launches: a file of its own that only the
//! Listener can read, apart from the configuration so that the
//! configuration can be shared safely.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::deezer::Arl;

/// Supplies the ARL without storing it, for launching the player from
/// scripts. Takes precedence over the stored ARL.
pub const ARL_VARIABLE: &str = "ODN_ARL";

const OWNER_ONLY_FILE: u32 = 0o600;
const OWNER_ONLY_DIRECTORY: u32 = 0o700;

pub struct ArlStore {
    path: PathBuf,
}

impl ArlStore {
    /// In the XDG data directory rather than the configuration one, so that
    /// sharing the configuration directory never shares the ARL.
    pub fn default_location() -> io::Result<Self> {
        // The XDG specification says to ignore a relative path.
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "neither XDG_DATA_HOME nor HOME is set",
                )
            })?;
        Ok(Self::in_data_home(&data_home))
    }

    pub fn in_data_home(data_home: &Path) -> Self {
        Self {
            path: data_home.join("odn").join("arl"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The stored ARL, if there is one that looks like an ARL.
    pub fn load(&self) -> io::Result<Option<Arl>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(Arl::new(&text)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, arl: &Arl) -> io::Result<()> {
        if let Some(directory) = self.path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(OWNER_ONLY_DIRECTORY)
                .create(directory)?;
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(OWNER_ONLY_FILE)
            .open(&self.path)?;
        // The mode above only applies to a new file; one left by an older
        // version or by the Listener keeps whatever it had.
        file.set_permissions(Permissions::from_mode(OWNER_ONLY_FILE))?;
        file.write_all(arl.expose().as_bytes())
    }

    /// Deletes the stored ARL. Returns whether there was one.
    pub fn delete(&self) -> io::Result<bool> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }
}

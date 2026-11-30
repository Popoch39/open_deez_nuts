//! Where the volume is kept between launches. It is the player's own
//! state rather than a setting, so it lives in the data directory and the
//! configuration file is never rewritten.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use crate::data_home;
use crate::player::Volume;

/// The directory is shared with the stored ARL.
const OWNER_ONLY_DIRECTORY: u32 = 0o700;

pub struct VolumeStore {
    path: PathBuf,
}

impl VolumeStore {
    pub fn default_location() -> io::Result<Self> {
        Ok(Self::in_data_home(&data_home::locate()?))
    }

    pub fn in_data_home(data_home: &Path) -> Self {
        Self {
            path: data_home.join("odn").join("volume"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The stored volume, if there is one that reads as a percentage.
    pub fn load(&self) -> io::Result<Option<Volume>> {
        match fs::read_to_string(&self.path) {
            Ok(text) => Ok(text.trim().parse().ok().map(Volume::from_percent)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, volume: Volume) -> io::Result<()> {
        if let Some(directory) = self.path.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(OWNER_ONLY_DIRECTORY)
                .create(directory)?;
        }
        fs::write(&self.path, format!("{}\n", volume.percent()))
    }
}

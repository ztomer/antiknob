//! What `host.json` holds right now, and when it may be written.
//!
//! The daemon ran on its defaults over a file it could not read, handed
//! those defaults out as the settings, and saved the next edit of them over
//! a file that only needed a comma, a permission or a mounted disk. A file
//! that is not there and one that cannot be read are two answers here, and
//! `config_backup::write_with_backup`, the one writer, asks `writable`.

use super::HostConfig;
use anyhow::Result;
use std::io::ErrorKind;
use std::path::Path;

/// What the settings file holds.
#[derive(Debug, Clone, PartialEq)]
pub enum OnDisk {
    /// No file: the defaults are the truth, and an edit creates it.
    Missing,
    Read(HostConfig),
    /// Something is there and its settings are not known. The text says why.
    Unreadable(String),
}

impl OnDisk {
    /// The settings to run on: the file's, or the defaults.
    #[must_use]
    pub fn or_default(self) -> HostConfig {
        match self {
            OnDisk::Read(cfg) => cfg,
            OnDisk::Missing | OnDisk::Unreadable(_) => HostConfig::default_config(),
        }
    }

    /// Why the file cannot be read, when it cannot.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        match self {
            OnDisk::Unreadable(why) => Some(why),
            OnDisk::Missing | OnDisk::Read(_) => None,
        }
    }
}

/// Read the settings file.
#[must_use]
pub fn load(path: &Path) -> OnDisk {
    let shown = path.display();
    match std::fs::read_to_string(path) {
        Ok(text) => match HostConfig::parse(&text) {
            Ok(cfg) => OnDisk::Read(cfg),
            Err(why) => OnDisk::Unreadable(format!("{shown} is not readable settings: {why}.")),
        },
        // A link whose target is away (a disk not mounted) reads as "not
        // found", and a write would replace the link or go through it.
        Err(e) if e.kind() == ErrorKind::NotFound => match std::fs::read_link(path) {
            Ok(target) => OnDisk::Unreadable(format!(
                "{shown} is a link to {}, which is not there.",
                target.display()
            )),
            Err(_) => OnDisk::Missing,
        },
        Err(e) => OnDisk::Unreadable(format!("{shown} cannot be read: {e}.")),
    }
}

/// Refuse to replace settings nobody could read.
///
/// # Errors
///
/// Fails with the reason while something unreadable is at `path`.
pub fn writable(path: &Path) -> Result<()> {
    match load(path).error() {
        Some(why) => anyhow::bail!(
            "refusing to overwrite settings that cannot be read. {why} Repair or remove the file."
        ),
        None => Ok(()),
    }
}

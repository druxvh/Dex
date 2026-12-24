//! Keeps preferences in a file and API keys in the OS keychain.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use dex_core::settings::{KeySlot, Settings};
use dex_runtime::Keys;
use keyring::Entry;
use secrecy::{ExposeSecret, SecretString};
use tracing::warn;

/// Reads and writes everything the user configures.
#[derive(Debug, Clone)]
pub(crate) struct Store {
    file: PathBuf,
    /// Name under which the keychain files Dex's keys.
    service: String,
}

impl Store {
    pub(crate) fn new(directory: &Path, service: &str) -> Self {
        Self { file: directory.join("settings.json"), service: service.to_owned() }
    }

    /// Returns whether the user has saved settings before.
    pub(crate) fn exists(&self) -> bool {
        self.file.exists()
    }

    /// Returns the saved settings, or the defaults if there are none or they are damaged.
    pub(crate) fn settings(&self) -> Settings {
        let text = match fs::read_to_string(&self.file) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    warn!(%error, "could not read the settings");
                }
                return Settings::default();
            }
        };
        serde_json::from_str(&text).unwrap_or_else(|error| {
            // Saving would overwrite the file, so keep what the user had.
            let backup = self.file.with_extension("damaged.json");
            warn!(%error, ?backup, "the settings are damaged, using the defaults");
            if let Err(error) = fs::rename(&self.file, &backup) {
                warn!(%error, "could not set the damaged settings aside");
            }
            Settings::default()
        })
    }

    /// Replaces the saved settings. A crash halfway leaves the old ones in place.
    pub(crate) fn save(&self, settings: &Settings) -> io::Result<()> {
        let directory = self.file.parent().ok_or(io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(directory)?;
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer_pretty(&mut file, settings)?;
        file.flush()?;
        file.as_file().sync_all()?;
        file.persist(&self.file)?;
        Ok(())
    }

    /// Returns every key the user has stored.
    ///
    /// Blocks, possibly on a system prompt.
    pub(crate) fn keys(&self) -> Keys {
        KeySlot::ALL.into_iter().filter_map(|slot| Some((slot, self.key(slot)?))).collect()
    }

    /// Returns one stored key. Blocks like [`Self::keys`].
    pub(crate) fn key(&self, slot: KeySlot) -> Option<SecretString> {
        match self.entry(slot).and_then(|entry| entry.get_password()) {
            Ok(key) => Some(key.into()),
            Err(keyring::Error::NoEntry) => None,
            Err(error) => {
                warn!(%error, slot = slot.account(), "could not read a key");
                None
            }
        }
    }

    /// Stores a key, or removes it if `key` is `None`. Blocks like [`Self::keys`].
    pub(crate) fn set_key(
        &self,
        slot: KeySlot,
        key: Option<&SecretString>,
    ) -> Result<(), keyring::Error> {
        let entry = self.entry(slot)?;
        match key {
            Some(key) => entry.set_password(key.expose_secret()),
            None => match entry.delete_credential() {
                Err(keyring::Error::NoEntry) => Ok(()),
                other => other,
            },
        }
    }

    fn entry(&self, slot: KeySlot) -> Result<Entry, keyring::Error> {
        Entry::new(&self.service, slot.account())
    }
}

#[cfg(test)]
mod tests {
    use dex_core::safety::ControlMode;

    use super::*;

    #[test]
    fn settings_survive_a_restart() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(&directory.path().join("new"), "test");
        assert!(!store.exists());
        assert_eq!(store.settings(), Settings::default());

        let settings = Settings { control: ControlMode::Guide, ..Settings::default() };
        store.save(&settings).unwrap();
        assert!(store.exists());
        assert_eq!(store.settings(), settings);
    }

    #[test]
    fn damaged_settings_are_kept_for_the_user() {
        let directory = tempfile::tempdir().unwrap();
        let store = Store::new(directory.path(), "test");
        fs::write(&store.file, "{ oops").unwrap();
        assert_eq!(store.settings(), Settings::default());
        let backup = directory.path().join("settings.damaged.json");
        assert_eq!(fs::read_to_string(backup).unwrap(), "{ oops");
    }
}

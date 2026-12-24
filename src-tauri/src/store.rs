//! Keeps preferences in a file and API keys in the OS keychain.

use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use dex_account::Session;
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

/// Name of the entry in the keychain that says who is signed in.
const SIGN_IN: &str = "sign-in";

impl Store {
    pub(crate) fn new(directory: &Path, service: &str) -> Self {
        Self { file: directory.join("settings.json"), service: service.to_owned() }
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

    /// Returns the keys that a session with these settings needs, and no others.
    ///
    /// Blocks, possibly on a system prompt.
    pub(crate) fn keys(&self, settings: &Settings) -> Keys {
        // Starting the session reports what is wrong with the settings.
        let needed = settings.keys_needed().unwrap_or_default();
        needed.into_iter().filter_map(|slot| self.key(&slot).map(|key| (slot, key))).collect()
    }

    /// Returns one stored key. Blocks like [`Self::keys`].
    pub(crate) fn key(&self, slot: &KeySlot) -> Option<SecretString> {
        self.read(&slot.account())
    }

    /// Stores a key, or removes it if `key` is `None`. Blocks like [`Self::keys`].
    pub(crate) fn set_key(
        &self,
        slot: &KeySlot,
        key: Option<&SecretString>,
    ) -> Result<(), keyring::Error> {
        self.write(&slot.account(), key)
    }

    /// Returns the sign-in of whoever is signed in. Blocks like [`Self::keys`].
    pub(crate) fn account(&self) -> Option<Session> {
        Session::from_secret(&self.read(SIGN_IN)?)
    }

    /// Remembers a sign-in, or forgets the one there is. Blocks like [`Self::keys`].
    pub(crate) fn set_account(&self, session: Option<&Session>) -> Result<(), keyring::Error> {
        self.write(SIGN_IN, session.map(Session::to_secret).as_ref())
    }

    fn read(&self, name: &str) -> Option<SecretString> {
        match Entry::new(&self.service, name).and_then(|entry| entry.get_password()) {
            Ok(secret) => Some(secret.into()),
            Err(keyring::Error::NoEntry) => None,
            Err(error) => {
                warn!(%error, name, "could not read from the keychain");
                None
            }
        }
    }

    fn write(&self, name: &str, secret: Option<&SecretString>) -> Result<(), keyring::Error> {
        let entry = Entry::new(&self.service, name)?;
        match secret {
            Some(secret) => entry.set_password(secret.expose_secret()),
            None => match entry.delete_credential() {
                Err(keyring::Error::NoEntry) => Ok(()),
                other => other,
            },
        }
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
        assert_eq!(store.settings(), Settings::default());

        let settings = Settings { control: ControlMode::Guide, ..Settings::default() };
        store.save(&settings).unwrap();
        assert_eq!(store.settings(), settings);
    }

    #[test]
    #[ignore = "uses the real keychain: cargo test -p dex -- --ignored"]
    fn keys_are_kept_apart_by_server() {
        let store = Store::new(Path::new("unused"), "com.druxvh.dex.test");
        let slot = |url| KeySlot::for_url(url).unwrap();
        let (one, other) = (slot("https://one.example/v1"), slot("https://other.example/v1"));
        store.set_key(&one, Some(&"not-a-real-key".into())).unwrap();
        let stored = store.key(&one).map(|key| key.expose_secret().to_owned());
        let elsewhere = store.key(&other).is_some();
        store.set_key(&one, None).unwrap();
        assert_eq!(stored.as_deref(), Some("not-a-real-key"));
        assert!(!elsewhere, "the other server has no key");
        assert!(store.key(&one).is_none(), "removed again");
        store.set_key(&one, None).unwrap();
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

//! Who is signed in. The sign-in itself stays on this side and in the keychain: the windows only
//! learn a name and an address.

use std::convert::Infallible;
use std::sync::{Mutex, PoisonError};

use dex_account::{AccountError, Accounts, Profile, Project, Session, Way, Ways};
use tauri::async_runtime::{spawn, spawn_blocking};
use tauri::{AppHandle, Manager as _};
use tokio::sync::oneshot;
use tracing::{error, warn};
use url::Url;

use crate::Dex;
use crate::store::Store;

/// The project the accounts live in. See `docs/ACCOUNTS.md`.
const PROJECT: &str = include_str!("../account.json");

/// The accounts of this build, and who is signing in right now.
#[derive(Debug)]
pub(crate) struct Account {
    /// Nothing if this build has no accounts.
    accounts: Option<Accounts>,
    /// Whoever is signing in is given up on when this is dropped.
    attempt: Mutex<Option<oneshot::Sender<Infallible>>>,
    /// Held while the stored session is compared and replaced.
    replacing: tokio::sync::Mutex<()>,
}

impl Account {
    pub(crate) fn open() -> Self {
        let project = Project::parse(PROJECT).and_then(|project| {
            // Only a build with accounts needs a client.
            project.map(Accounts::new).transpose()
        });
        let accounts = project.unwrap_or_else(|error| {
            error!(%error, "Dex runs without accounts");
            None
        });
        Self { accounts, attempt: Mutex::default(), replacing: tokio::sync::Mutex::default() }
    }

    pub(crate) fn is_available(&self) -> bool {
        self.accounts.is_some()
    }

    fn accounts(&self) -> Result<&Accounts, AccountError> {
        self.accounts
            .as_ref()
            .ok_or_else(|| AccountError::Setup("this build of Dex has no accounts".into()))
    }

    pub(crate) async fn ways(&self) -> Result<Ways, AccountError> {
        self.accounts()?.ways().await
    }

    /// Signs in through the browser. Returns nothing if it was given up, for example because
    /// another attempt started.
    pub(crate) async fn sign_in(&self, way: &Way) -> anyhow::Result<Option<Session>> {
        let accounts = self.accounts()?;
        let (going_on, given_up) = oneshot::channel();
        *self.attempt.lock().unwrap_or_else(PoisonError::into_inner) = Some(going_on);
        let session = async {
            let attempt = accounts.begin(way).await?;
            if let Some(page) = attempt.page() {
                open_in_browser(page).await?;
            }
            anyhow::Ok(attempt.finish().await?)
        };
        tokio::select! {
            session = session => session.map(Some),
            _ = given_up => Ok(None),
        }
    }

    /// Gives up on whoever is signing in.
    pub(crate) fn cancel(&self) {
        self.attempt.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    /// Stores `new`, unless the stored session is no longer `old`.
    async fn replace(&self, store: &Store, old: Session, new: Option<Session>) {
        let _alone = self.replacing.lock().await;
        let store = store.clone();
        let replaced = spawn_blocking(move || match store.account() {
            Some(now) if now.is(&old) => store.set_account(new.as_ref()),
            _ => Ok(()),
        });
        match replaced.await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => warn!(%error, "could not update the stored sign-in"),
            Err(error) => warn!(%error, "could not update the stored sign-in"),
        }
    }

    /// Remembers who signed in.
    pub(crate) async fn keep(&self, store: &Store, session: Session) -> anyhow::Result<Profile> {
        let _alone = self.replacing.lock().await;
        let store = store.clone();
        let profile = session.profile().clone();
        spawn_blocking(move || store.set_account(Some(&session))).await??;
        Ok(profile)
    }

    /// Forgets who is signed in at once, then tells the server.
    pub(crate) async fn sign_out(&self, store: &Store) -> anyhow::Result<()> {
        let _alone = self.replacing.lock().await;
        let store = store.clone();
        let old = spawn_blocking(move || {
            let old = store.account();
            store.set_account(None).map(|()| old)
        });
        if let (Some(old), Some(accounts)) = (old.await??, self.accounts.clone()) {
            spawn(async move {
                if let Err(error) = accounts.end(&old).await {
                    warn!(%error, "the server does not know that the user signed out");
                }
            });
        }
        Ok(())
    }
}

/// Checks once that whoever is signed in still is. Without a connection they stay signed in.
pub(crate) async fn renew(app: AppHandle) {
    let dex = app.state::<Dex>();
    let Ok(accounts) = dex.account.accounts() else { return };
    let store = dex.store.clone();
    let Ok(Some(old)) = spawn_blocking(move || store.account()).await else { return };
    match accounts.renew(&old).await {
        Ok(new) => dex.account.replace(&dex.store, old, Some(new)).await,
        Err(AccountError::Over) => dex.account.replace(&dex.store, old, None).await,
        Err(error) => warn!(%error, "could not check the sign-in"),
    }
}

async fn open_in_browser(page: &Url) -> anyhow::Result<()> {
    let program = if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" };
    let opened = tokio::process::Command::new(program).arg(page.as_str()).status().await?;
    anyhow::ensure!(opened.success(), "could not open your browser. Try again");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Also refuses to build a release with a secret key in it.
    #[test]
    fn the_project_in_this_build_is_right() {
        Project::parse(PROJECT).unwrap();
    }

    #[tokio::test]
    async fn a_new_attempt_ends_the_last_one() {
        let file = r#"{ "url": "http://127.0.0.1:9", "publishable_key": "sb_publishable_x" }"#;
        let accounts = Accounts::new(Project::parse(file).unwrap().unwrap()).unwrap();
        let account = Account { accounts: Some(accounts), ..Account::open() };
        let (going_on, given_up) = oneshot::channel();
        *account.attempt.lock().unwrap() = Some(going_on);
        // Nothing listens there, so this one fails at once.
        assert!(account.sign_in(&Way::Email("ada@example.com".into())).await.is_err());
        assert!(given_up.await.is_err());
        account.cancel();
        assert!(account.attempt.lock().unwrap().is_none());
    }
}

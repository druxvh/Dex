//! Signing in to Dex. The accounts live in a Supabase project, and people sign in to it in
//! their own browser, so Dex never sees a password.
//!
//! The browser brings a code back to an address on this computer. The code is worthless without
//! a secret that never leaves Dex (PKCE, RFC 7636), so nobody can use an intercepted one, and
//! nobody can sign Dex in to an account of theirs by sending the browser there.

mod callback;
mod project;

use std::fmt;
use std::io;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::{RequestBuilder, Response, redirect};
use secrecy::{ExposeSecret as _, SecretString};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use tokio::time::timeout;
use url::Url;

use crate::callback::Callback;
pub use crate::project::Project;

/// Time to sign in, which can include finding an email.
const SIGN_IN_TIME: Duration = Duration::from_mins(15);
/// Longest wait for one answer of the server.
const ANSWER_TIME: Duration = Duration::from_secs(20);
/// Longest text from outside that is shown, in characters.
const MAX_SHOWN: usize = 160;

/// Codes with which the server says that a sign-in is over, and not that something went wrong.
const OVER: [&str; 6] = [
    "refresh_token_not_found",
    "refresh_token_already_used",
    "session_not_found",
    "session_expired",
    "user_not_found",
    "user_banned",
];

/// Why somebody is not signed in.
#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    /// The project in `account.json` cannot be used.
    #[error("account.json is not right: {0}")]
    Setup(String),
    /// No usable answer from the server.
    #[error("could not reach the sign-in server. Check your connection and try again")]
    Unreachable(#[source] reqwest::Error),
    /// The server refused.
    #[error("the sign-in server said: {0}")]
    Rejected(String),
    /// The browser could not come back to Dex.
    #[error("Dex could not wait for the browser: {0}. Try again")]
    Listen(#[source] io::Error),
    /// The system has no random numbers.
    #[error("could not create a secret for signing in. Restart the computer and try again")]
    Random,
    /// Nobody came back from the browser.
    #[error("that took too long. Start again")]
    TooLate,
    /// The account was signed out elsewhere, or no longer exists.
    #[error("you were signed out. Sign in again")]
    Over,
}

type Result<T> = std::result::Result<T, AccountError>;

/// A way to sign in.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// With a Google account.
    Google,
    /// With a GitHub account.
    Github,
    /// With an Apple account.
    Apple,
    /// With a link that is sent to this address.
    Email(String),
}

impl fmt::Debug for Way {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.provider().unwrap_or("an email address"))
    }
}

impl Way {
    fn provider(&self) -> Option<&'static str> {
        match self {
            Self::Google => Some("google"),
            Self::Github => Some("github"),
            Self::Apple => Some("apple"),
            Self::Email(_) => None,
        }
    }
}

/// The ways to sign in that are switched on in the project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
#[expect(clippy::struct_excessive_bools, reason = "the server switches each one on or off")]
pub struct Ways {
    /// See [`Way::Google`].
    pub google: bool,
    /// See [`Way::Github`].
    pub github: bool,
    /// See [`Way::Apple`].
    pub apple: bool,
    /// See [`Way::Email`].
    pub email: bool,
}

/// Who is signed in, as far as anyone needs to see it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Profile {
    /// What the person is called, if the account says so.
    pub name: Option<String>,
    /// Their address, if the account has one.
    pub email: Option<String>,
}

/// A sign-in that lasts until it is ended. Belongs in the keychain.
#[derive(Clone)]
pub struct Session {
    refresh_token: SecretString,
    profile: Profile,
}

/// How a [`Session`] is written down.
#[derive(Serialize, Deserialize)]
struct Stored {
    refresh_token: String,
    profile: Profile,
}

impl Session {
    /// Returns who is signed in.
    #[must_use]
    pub fn profile(&self) -> &Profile {
        &self.profile
    }

    /// Returns the session as text for the keychain.
    #[must_use]
    pub fn to_secret(&self) -> SecretString {
        let refresh_token = self.refresh_token.expose_secret().to_owned();
        let stored = Stored { refresh_token, profile: self.profile.clone() };
        // Two strings and a struct of strings always have a JSON form.
        serde_json::to_string(&stored).unwrap_or_default().into()
    }

    /// Reads what [`Self::to_secret`] wrote.
    #[must_use]
    pub fn from_secret(secret: &SecretString) -> Option<Self> {
        let stored: Stored = serde_json::from_str(secret.expose_secret()).ok()?;
        Some(Self { refresh_token: stored.refresh_token.into(), profile: stored.profile })
    }

    /// Returns whether both are the same sign-in at the same point in time.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        self.refresh_token.expose_secret() == other.refresh_token.expose_secret()
    }
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Session").finish_non_exhaustive()
    }
}

/// The accounts of one project.
#[derive(Debug, Clone)]
pub struct Accounts {
    project: Project,
    http: reqwest::Client,
}

impl Accounts {
    /// Creates the client. Nothing is sent yet.
    ///
    /// # Errors
    ///
    /// Fails if the system offers no way to encrypt connections.
    pub fn new(project: Project) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(ANSWER_TIME)
            // The key and the tokens go to the project and nowhere else.
            .redirect(redirect::Policy::none())
            .build()
            .map_err(AccountError::Unreachable)?;
        Ok(Self { project, http })
    }

    /// Asks the project how people can sign in.
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached or refuses the key.
    pub async fn ways(&self) -> Result<Ways> {
        #[derive(Deserialize)]
        struct Answer {
            external: Ways,
        }
        let request = self.http.get(self.project.endpoint("settings"));
        Ok(self.ask(request).await?.json::<Answer>().await.map_err(unreachable)?.external)
    }

    /// Starts to sign in. Open [`Attempt::page`] in the browser, then wait for
    /// [`Attempt::finish`].
    ///
    /// # Errors
    ///
    /// Fails if the link cannot be sent, or if nothing can listen on this computer.
    pub async fn begin(&self, way: &Way) -> Result<Attempt> {
        let verifier = SecretString::from(random()?);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.expose_secret()));
        let callback = Callback::open(&random()?).await?;
        let page = match (way, way.provider()) {
            (Way::Email(address), _) => {
                #[derive(Serialize)]
                struct Body<'a> {
                    email: &'a str,
                    create_user: bool,
                    code_challenge: &'a str,
                    code_challenge_method: &'a str,
                }
                let mut url = self.project.endpoint("otp");
                url.query_pairs_mut().append_pair("redirect_to", callback.url().as_str());
                let body = Body {
                    email: address.trim(),
                    create_user: true,
                    code_challenge: &challenge,
                    code_challenge_method: "s256",
                };
                self.ask(self.http.post(url).json(&body)).await?;
                None
            }
            (_, provider) => {
                let mut url = self.project.endpoint("authorize");
                url.query_pairs_mut()
                    .append_pair("provider", provider.unwrap_or_default())
                    .append_pair("redirect_to", callback.url().as_str())
                    .append_pair("code_challenge", &challenge)
                    .append_pair("code_challenge_method", "s256");
                Some(url)
            }
        };
        Ok(Attempt { accounts: self.clone(), callback, verifier, page })
    }

    /// Checks that a sign-in still holds, and returns the one that replaces it.
    ///
    /// # Errors
    ///
    /// [`AccountError::Over`] if the account was signed out. After any other error the old
    /// session may still be good.
    pub async fn renew(&self, session: &Session) -> Result<Session> {
        Ok(self.refresh(session).await?.0)
    }

    /// Ends a sign-in on the server, for this computer only.
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached. Forgetting the session is enough to be signed out
    /// here, so do that first.
    pub async fn end(&self, session: &Session) -> Result<()> {
        let (_, access_token) = match self.refresh(session).await {
            Err(AccountError::Over) => return Ok(()),
            other => other?,
        };
        let mut url = self.project.endpoint("logout");
        url.query_pairs_mut().append_pair("scope", "local");
        self.ask(self.http.post(url).bearer_auth(access_token.expose_secret())).await?;
        Ok(())
    }

    async fn refresh(&self, session: &Session) -> Result<(Session, SecretString)> {
        #[derive(Serialize)]
        struct Body<'a> {
            refresh_token: &'a str,
        }
        let body = Body { refresh_token: session.refresh_token.expose_secret() };
        self.token("refresh_token", &body).await
    }

    /// Exchanges something for a session and the token that proves it for the next hour.
    async fn token(&self, grant: &str, body: &impl Serialize) -> Result<(Session, SecretString)> {
        #[derive(Deserialize)]
        struct Answer {
            access_token: String,
            refresh_token: String,
            user: User,
        }
        #[derive(Deserialize)]
        struct User {
            email: Option<String>,
            #[serde(default)]
            user_metadata: Option<Metadata>,
        }
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Metadata {
            full_name: Option<String>,
            name: Option<String>,
        }

        let mut url = self.project.endpoint("token");
        url.query_pairs_mut().append_pair("grant_type", grant);
        let answer = self.ask(self.http.post(url).json(body)).await?;
        let answer: Answer = answer.json().await.map_err(unreachable)?;
        let shown = |text: Option<String>| text.map(|text| short(&text)).filter(|t| !t.is_empty());
        let metadata = answer.user.user_metadata.unwrap_or_default();
        let profile = Profile {
            name: shown(metadata.full_name.or(metadata.name)),
            email: shown(answer.user.email),
        };
        let session = Session { refresh_token: answer.refresh_token.into(), profile };
        Ok((session, answer.access_token.into()))
    }

    /// Sends a request to the project and returns the answer if it is a good one.
    async fn ask(&self, request: RequestBuilder) -> Result<Response> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct Problem {
            error_code: String,
            msg: String,
            error_description: String,
        }
        let request = request.header("apikey", &self.project.key);
        let response = request.send().await.map_err(unreachable)?;
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let problem: Problem = response.json().await.unwrap_or_default();
        if OVER.contains(&problem.error_code.as_str()) {
            return Err(AccountError::Over);
        }
        let said = [&problem.msg, &problem.error_description, &problem.error_code];
        let said = said.into_iter().map(|text| short(text)).find(|text| !text.is_empty());
        Err(AccountError::Rejected(said.unwrap_or_else(|| format!("error {}", status.as_u16()))))
    }
}

/// Somebody is signing in right now. Dropping this gives up on them.
#[derive(Debug)]
pub struct Attempt {
    accounts: Accounts,
    callback: Callback,
    verifier: SecretString,
    page: Option<Url>,
}

impl Attempt {
    /// Returns the page to open in the browser, or nothing if a link was sent by email.
    #[must_use]
    pub fn page(&self) -> Option<&Url> {
        self.page.as_ref()
    }

    /// Waits until the browser is back.
    ///
    /// # Errors
    ///
    /// Fails if the person says no, takes too long, or the server refuses.
    pub async fn finish(self) -> Result<Session> {
        #[derive(Serialize)]
        struct Body<'a> {
            auth_code: &'a str,
            code_verifier: &'a str,
        }
        let code =
            timeout(SIGN_IN_TIME, self.callback.code()).await.map_err(|_| AccountError::TooLate)?;
        let body = Body { auth_code: &code?, code_verifier: self.verifier.expose_secret() };
        Ok(self.accounts.token("pkce", &body).await?.0)
    }
}

/// The address of a request can hold what must not be logged.
fn unreachable(error: reqwest::Error) -> AccountError {
    AccountError::Unreachable(error.without_url())
}

/// Returns 32 random bytes as text that fits into an address.
fn random() -> Result<String> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| AccountError::Random)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// Makes text from outside fit to show: one line, not too long.
fn short(text: &str) -> String {
    let line: String = text.chars().filter(|c| !c.is_control()).take(MAX_SHOWN).collect();
    line.trim().to_owned()
}

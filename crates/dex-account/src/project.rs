//! Which Supabase project the accounts live in.

use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use serde::Deserialize;
use url::{Host, Url};

use crate::AccountError;

/// Address and public key of a Supabase project. Both are safe to ship inside an application.
#[derive(Clone)]
pub struct Project {
    pub(crate) url: Url,
    pub(crate) key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    url: String,
    publishable_key: String,
}

impl Project {
    /// Reads `account.json`. Returns nothing while both values are empty: this build has no
    /// accounts then.
    ///
    /// # Errors
    ///
    /// Fails if a value is missing or the address is not HTTPS, and refuses a secret key: it
    /// would give everyone who has the application full access to the project.
    pub fn parse(json: &str) -> Result<Option<Self>, AccountError> {
        let file: File =
            serde_json::from_str(json).map_err(|error| AccountError::Setup(error.to_string()))?;
        let setup = |problem: &str| Err(AccountError::Setup(problem.into()));
        match (file.url.trim(), file.publishable_key.trim()) {
            ("", "") => Ok(None),
            (_, "") => setup("`publishable_key` is empty"),
            (url, key) => {
                let Ok(url) = Url::parse(url) else { return setup("`url` is not an address") };
                if url.scheme() != "https" && !is_this_computer(&url) {
                    return setup("`url` has to start with https://");
                }
                if !is_public(key) {
                    return setup("this is a secret key. Use the publishable one, and revoke this");
                }
                Ok(Some(Self { url, key: key.to_owned() }))
            }
        }
    }

    /// Returns the address of an endpoint of the project's sign-in server.
    pub(crate) fn endpoint(&self, name: &str) -> Url {
        let mut url = self.url.clone();
        url.set_path(&format!("/auth/v1/{name}"));
        url.set_query(None);
        url
    }
}

impl fmt::Debug for Project {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Project").field("url", &self.url.as_str()).finish_non_exhaustive()
    }
}

fn is_this_computer(url: &Url) -> bool {
    match url.host() {
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        Some(Host::Domain(name)) => name == "localhost",
        None => false,
    }
}

/// Returns whether a key may be handed out: a publishable one, or an older `anon` token.
fn is_public(key: &str) -> bool {
    #[derive(Deserialize)]
    struct Claims {
        role: String,
    }
    if key.starts_with("sb_publishable_") {
        return true;
    }
    let claims = key.split('.').nth(1).and_then(|part| URL_SAFE_NO_PAD.decode(part).ok());
    claims
        .and_then(|json| serde_json::from_slice::<Claims>(&json).ok())
        .is_some_and(|claims| claims.role == "anon")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(url: &str, key: &str) -> Result<Option<Project>, AccountError> {
        Project::parse(&serde_json::json!({ "url": url, "publishable_key": key }).to_string())
    }

    fn token(role: &str) -> String {
        let claims = URL_SAFE_NO_PAD.encode(format!(r#"{{"role":"{role}"}}"#));
        format!("header.{claims}.signature")
    }

    #[test]
    fn a_build_without_a_project_has_no_accounts() {
        assert!(parse("", "").unwrap().is_none());
        assert!(parse("https://dex.supabase.co", "").is_err());
        assert!(parse("", "sb_publishable_x").is_err());
    }

    #[test]
    fn only_public_keys_are_accepted() {
        let url = "https://dex.supabase.co";
        assert!(parse(url, "sb_publishable_x").unwrap().is_some());
        assert!(parse(url, &token("anon")).unwrap().is_some());
        for secret in ["sb_secret_x", &token("service_role"), "something-else"] {
            let error = parse(url, secret).unwrap_err().to_string();
            assert!(error.contains("secret key"), "{error}");
            assert!(!error.contains(secret), "the message repeats the key");
        }
    }

    #[test]
    fn the_connection_is_encrypted_except_to_this_computer() {
        assert!(parse("http://dex.supabase.co", "sb_publishable_x").is_err());
        assert!(parse("http://127.0.0.1:54321", "sb_publishable_x").unwrap().is_some());
    }

    #[test]
    fn the_key_stays_out_of_logs() {
        let project = parse("https://dex.supabase.co", "sb_publishable_x").unwrap().unwrap();
        assert!(!format!("{project:?}").contains("sb_publishable_x"));
    }
}

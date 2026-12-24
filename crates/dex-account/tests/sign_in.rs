//! Signs in against a server that behaves like Supabase Auth.

#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

use std::collections::HashMap;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use dex_account::{AccountError, Accounts, Profile, Project, Session, Way, Ways};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use url::Url;
use wiremock::matchers::{body_json, body_partial_json, header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

const KEY: &str = "sb_publishable_test";

async fn server() -> (MockServer, Accounts) {
    let server = MockServer::start().await;
    let file = json!({ "url": server.uri(), "publishable_key": KEY }).to_string();
    let accounts = Accounts::new(Project::parse(&file).unwrap().unwrap()).unwrap();
    (server, accounts)
}

fn session(refresh_token: &str) -> Value {
    json!({
        "access_token": "access",
        "refresh_token": refresh_token,
        "token_type": "bearer",
        "expires_in": 3600,
        "user": {
            "id": "1",
            "email": "ada@example.com",
            "user_metadata": { "full_name": "Ada\u{7} Lovelace" },
        },
    })
}

fn stored(refresh_token: &str) -> Session {
    let profile = json!({ "name": null, "email": null });
    let text = json!({ "refresh_token": refresh_token, "profile": profile }).to_string();
    Session::from_secret(&text.into()).unwrap()
}

fn grant(name: &str) -> wiremock::MockBuilder {
    Mock::given(method("POST"))
        .and(path("/auth/v1/token"))
        .and(query_param("grant_type", name))
        .and(header("apikey", KEY))
}

fn queries(url: &Url) -> HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}

#[tokio::test]
async fn the_code_is_only_good_together_with_the_secret() {
    let (server, accounts) = server().await;
    grant("pkce")
        .and(body_partial_json(json!({ "auth_code": "the-code" })))
        .respond_with(ResponseTemplate::new(200).set_body_json(session("first")))
        .expect(1)
        .mount(&server)
        .await;

    let attempt = accounts.begin(&Way::Github).await.unwrap();
    let page = attempt.page().unwrap().clone();
    assert_eq!(page.path(), "/auth/v1/authorize");
    let sent = queries(&page);
    assert_eq!(sent["provider"], "github");
    assert_eq!(sent["code_challenge_method"], "s256");
    assert!(sent["redirect_to"].starts_with("http://127.0.0.1:"));

    // The browser comes back.
    let back = format!("{}?code=the-code", sent["redirect_to"]);
    let (signed_in, visit) = tokio::join!(attempt.finish(), reqwest::get(back));
    assert!(visit.unwrap().status().is_success());
    let expected =
        Profile { name: Some("Ada Lovelace".into()), email: Some("ada@example.com".into()) };
    assert_eq!(*signed_in.unwrap().profile(), expected);

    // The page got the hash. Only the exchange has what it was made of.
    let requests = server.received_requests().await.unwrap();
    let body: Value = requests[0].body_json().unwrap();
    let verifier = body["code_verifier"].as_str().unwrap();
    assert_eq!(URL_SAFE_NO_PAD.encode(Sha256::digest(verifier)), sent["code_challenge"]);
    assert!(!page.as_str().contains(verifier));
}

#[tokio::test]
async fn an_email_link_comes_back_to_the_same_place() {
    let (server, accounts) = server().await;
    Mock::given(method("POST"))
        .and(path("/auth/v1/otp"))
        .and(header("apikey", KEY))
        .and(body_partial_json(json!({ "email": "ada@example.com", "create_user": true })))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .mount(&server)
        .await;
    grant("pkce")
        .respond_with(ResponseTemplate::new(200).set_body_json(session("first")))
        .mount(&server)
        .await;

    let attempt = accounts.begin(&Way::Email(" ada@example.com ".into())).await.unwrap();
    assert!(attempt.page().is_none());
    let request = server.received_requests().await.unwrap().remove(0);
    let back = format!("{}?code=mailed", queries(&request.url)["redirect_to"]);
    let (signed_in, visit) = tokio::join!(attempt.finish(), reqwest::get(back));
    visit.unwrap();
    signed_in.unwrap();
}

#[tokio::test]
async fn saying_no_in_the_browser_ends_the_attempt() {
    let (_server, accounts) = server().await;
    let attempt = accounts.begin(&Way::Google).await.unwrap();
    let back = queries(attempt.page().unwrap())["redirect_to"].clone();
    let (signed_in, _) = tokio::join!(
        attempt.finish(),
        reqwest::get(format!("{back}?error=access_denied&error_description=You+said+no"))
    );
    assert_eq!(signed_in.unwrap_err().to_string(), "the sign-in server said: You said no");
}

#[tokio::test]
async fn a_sign_in_ends_only_when_the_server_says_so() {
    let (server, accounts) = server().await;
    let refresh =
        |token: &str| grant("refresh_token").and(body_json(json!({ "refresh_token": token })));
    let refuse = |status: u16, code: &str| {
        ResponseTemplate::new(status).set_body_json(json!({ "error_code": code, "msg": "no" }))
    };
    let renewed = ResponseTemplate::new(200).set_body_json(session("second"));
    refresh("first").respond_with(renewed).mount(&server).await;
    refresh("gone").respond_with(refuse(400, "refresh_token_not_found")).mount(&server).await;
    refresh("busy").respond_with(refuse(429, "over_request_rate_limit")).mount(&server).await;

    let next = accounts.renew(&stored("first")).await.unwrap();
    assert!(next.is(&stored("second")) && !next.is(&stored("first")));
    assert!(matches!(accounts.renew(&stored("gone")).await, Err(AccountError::Over)));
    assert!(matches!(accounts.renew(&stored("busy")).await, Err(AccountError::Rejected(_))));
}

#[tokio::test]
async fn signing_out_leaves_other_computers_alone() {
    let (server, accounts) = server().await;
    grant("refresh_token")
        .respond_with(ResponseTemplate::new(200).set_body_json(session("second")))
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/auth/v1/logout"))
        .and(query_param("scope", "local"))
        .and(header("authorization", "Bearer access"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;
    accounts.end(&stored("first")).await.unwrap();
}

#[tokio::test]
async fn only_what_is_switched_on_is_offered() {
    let (server, accounts) = server().await;
    let settings = json!({
        "external": { "google": true, "github": false, "email": true, "phone": true },
        "disable_signup": false,
    });
    Mock::given(path("/auth/v1/settings"))
        .and(header("apikey", KEY))
        .respond_with(ResponseTemplate::new(200).set_body_json(settings))
        .mount(&server)
        .await;
    let expected = Ways { google: true, email: true, ..Ways::default() };
    assert_eq!(accounts.ways().await.unwrap(), expected);
}

#[test]
fn tokens_stay_out_of_logs_and_out_of_the_profile() {
    let session = stored("the-token");
    let shown = format!("{session:?} {}", serde_json::to_string(session.profile()).unwrap());
    assert!(!shown.contains("the-token"));
    assert!(Session::from_secret(&session.to_secret()).unwrap().is(&session));
}

//! The address on this computer that the browser returns to after signing in.

use std::net::Ipv4Addr;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio::time::timeout;
use url::Url;

use crate::AccountError;

/// Longest request that is read. The browser sends far less.
const MAX_REQUEST: usize = 16 * 1024;
/// Time a visitor has to send its request. Browsers also open connections they never use.
const PATIENCE: Duration = Duration::from_secs(10);
/// Connections that are served at once. More than that is not a browser.
const MAX_VISITORS: usize = 16;

const PAGE: &str = include_str!("callback.html");

/// Listens on this computer only, for one visit to one address that nobody can guess.
#[derive(Debug)]
pub(crate) struct Callback {
    listener: TcpListener,
    url: Url,
}

impl Callback {
    pub(crate) async fn open(secret_path: &str) -> Result<Self, AccountError> {
        let listener =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.map_err(AccountError::Listen)?;
        let port = listener.local_addr().map_err(AccountError::Listen)?.port();
        let url = Url::parse(&format!("http://127.0.0.1:{port}/{secret_path}"))
            .map_err(|error| AccountError::Setup(error.to_string()))?;
        Ok(Self { listener, url })
    }

    /// Where the sign-in server has to send the browser.
    pub(crate) fn url(&self) -> &Url {
        &self.url
    }

    /// Waits for the browser and returns the code it brings.
    pub(crate) async fn code(self) -> Result<String, AccountError> {
        let (found, mut outcomes) = mpsc::channel(1);
        let mut visitors = JoinSet::new();
        loop {
            tokio::select! {
                Some(outcome) = outcomes.recv() => return outcome,
                accepted = self.listener.accept() => {
                    // One failed connection says nothing about the next.
                    if let Ok((stream, _)) = accepted && visitors.len() < MAX_VISITORS {
                        visitors.spawn(serve(stream, self.url.clone(), found.clone()));
                    }
                }
                Some(_) = visitors.join_next() => {}
            }
        }
    }
}

type Outcome = Result<String, AccountError>;

/// Answers one visitor. Reports what it brought only after the answer is out, because
/// everything here ends with the first report.
async fn serve(mut stream: TcpStream, expected: Url, found: mpsc::Sender<Outcome>) {
    let Ok(Some(target)) = timeout(PATIENCE, target_of(&mut stream)).await else { return };
    let outcome = expected.join(&target).ok().and_then(|visited| outcome(&visited, &expected));
    let (status, title, text) = match &outcome {
        Some(Ok(_)) => ("200 OK", "You can go back to Dex", "This page can be closed."),
        Some(Err(_)) => ("200 OK", "That did not work", "Dex says why. You can try again there."),
        None => ("404 Not Found", "Nothing here", "Start from Dex to sign in."),
    };
    // Only fixed text: nothing from the request appears in the page.
    let page = PAGE.replace("{title}", title).replace("{text}", text);
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
         Referrer-Policy: no-referrer\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
        page.len()
    );
    // The visit counts even if the browser is gone before it reads the answer.
    let _ = timeout(PATIENCE, async {
        stream.write_all(response.as_bytes()).await?;
        stream.shutdown().await
    })
    .await;
    if let Some(outcome) = outcome {
        let _ = found.send(outcome).await;
    }
}

/// Reads a request up to the end of its headers and returns what it asks for.
async fn target_of(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::with_capacity(1024);
    while !request.windows(4).any(|end| end == b"\r\n\r\n") {
        if request.len() > MAX_REQUEST || stream.read_buf(&mut request).await.ok()? == 0 {
            return None;
        }
    }
    let request = String::from_utf8(request).ok()?;
    let mut words = request.lines().next()?.split(' ');
    (words.next()? == "GET").then_some(())?;
    words.next().filter(|target| target.starts_with('/')).map(str::to_owned)
}

/// What a visit means, or nothing if it is not the one Dex is waiting for.
fn outcome(visited: &Url, expected: &Url) -> Option<Outcome> {
    if visited.origin() != expected.origin() || visited.path() != expected.path() {
        return None;
    }
    let value = |name| visited.query_pairs().find(|(key, _)| key == name).map(|(_, value)| value);
    if let Some(code) = value("code") {
        return Some(Ok(code.into_owned()));
    }
    let problem = value("error_description").or_else(|| value("error"))?;
    Some(Err(AccountError::Rejected(crate::short(&problem))))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn visit(url: &str) -> (u16, String) {
        let response = reqwest::get(url).await.unwrap();
        (response.status().as_u16(), response.text().await.unwrap())
    }

    #[tokio::test]
    async fn only_the_secret_address_counts() {
        let callback = Callback::open("secret").await.unwrap();
        let url = callback.url().to_string();
        let code = tokio::spawn(callback.code());

        let elsewhere = url.replace("secret", "guess");
        assert_eq!(visit(&format!("{elsewhere}?code=theirs")).await.0, 404);
        // A connection that says nothing does not hold up the next.
        let _silent = TcpStream::connect(url[7..].split('/').next().unwrap()).await.unwrap();
        let (status, page) = visit(&format!("{url}?code=mine")).await;
        assert_eq!(status, 200);
        assert!(page.contains("go back to Dex"));
        assert_eq!(code.await.unwrap().unwrap(), "mine");
    }

    #[tokio::test]
    async fn the_page_never_repeats_the_request() {
        let callback = Callback::open("secret").await.unwrap();
        let url = callback.url().to_string();
        let code = tokio::spawn(callback.code());
        let (_, page) = visit(&format!("{url}?error_description=%3Cb%3Edenied%3C/b%3E")).await;
        assert!(!page.contains("denied"));
        assert!(code.await.unwrap().unwrap_err().to_string().contains("denied"));
    }
}

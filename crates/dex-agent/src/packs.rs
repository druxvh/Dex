//! Fetches the languages that Dex can hear by itself.
//!
//! Only when somebody asks for one. A file is used if it is exactly the one that Dex was made for, so neither
//! the server nor anybody on the way can slip in another.

use std::fmt::Write as _;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use dex_core::tongue::{Pack, SOURCE, Tongue};
use flate2::read::GzDecoder;
use futures_util::StreamExt as _;
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;
use tokio::task::spawn_blocking;
use tracing::info;

/// Most bytes in a file once it is unpacked. They have up to 50 million.
const MOST_UNPACKED: u64 = 120_000_000;
/// Longest wait for the next piece.
const SILENCE: Duration = Duration::from_secs(30);
/// Ways that the server may send Dex on, because the files are somewhere else.
const DETOURS: usize = 5;

/// Why there is no such language.
#[derive(Debug, thiserror::Error)]
pub enum PackError {
    /// There is no connection, or the server does not have it.
    #[error("the language could not be fetched. Check your internet connection and try again")]
    Fetch(#[from] reqwest::Error),
    /// Something else came.
    #[error("the language arrived damaged, so Dex did not keep it. Try again")]
    Damaged,
    /// There is no room, or Dex may not write there.
    #[error("the language could not be saved. Is there room on the disk? ({0})")]
    Save(#[from] std::io::Error),
}

/// The languages on this computer.
#[derive(Debug)]
pub struct Packs {
    folder: PathBuf,
    source: String,
    http: reqwest::Client,
    /// Held while one is fetched, so that two who want the same get it once.
    busy: Mutex<()>,
}

impl Packs {
    /// Keeps them in `folder`, which need not be there yet.
    #[must_use]
    pub fn new(folder: PathBuf) -> Self {
        Self::from_source(folder, SOURCE)
    }

    fn from_source(folder: PathBuf, source: &str) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(SILENCE)
            .https_only(source.starts_with("https://"))
            .redirect(reqwest::redirect::Policy::limited(DETOURS))
            .build()
            // Fails only without a TLS backend, which is compiled in.
            .unwrap_or_default();
        Self { folder, source: source.to_owned(), http, busy: Mutex::default() }
    }

    /// Returns where a language is, or would be. A newer one has another name.
    #[must_use]
    pub fn file(&self, tongue: &Tongue) -> PathBuf {
        let Pack { name, sha256, .. } = tongue.pack;
        self.folder.join(format!("{name}-{}.tzf", &sha256[..8]))
    }

    /// Returns whether a language is there.
    #[must_use]
    pub fn has(&self, tongue: &Tongue) -> bool {
        self.file(tongue).is_file()
    }

    /// Fetches a language, unless it is there. `on_progress` gets the share that has arrived, in percent.
    ///
    /// Nothing is left behind if this fails or is dropped.
    ///
    /// # Errors
    ///
    /// Fails if it does not arrive, is not the right one or can't be written.
    pub async fn fetch(
        &self,
        tongue: &Tongue,
        on_progress: impl Fn(u8) + Send,
    ) -> Result<(), PackError> {
        if self.has(tongue) {
            return Ok(()); // without waiting for another one
        }
        let _busy = self.busy.lock().await;
        if self.has(tongue) {
            return Ok(());
        }
        let Pack { name, bytes, sha256 } = *tongue.pack;
        let address = format!("{}/{name}.tzf.gz", self.source);
        let answer = self.http.get(address).send().await?.error_for_status()?;
        let mut packed = Vec::with_capacity(usize::try_from(bytes).unwrap_or_default());
        let mut pieces = answer.bytes_stream();
        let mut last = 0;
        while let Some(piece) = pieces.next().await {
            packed.extend_from_slice(&piece?);
            let arrived = packed.len() as u64;
            if arrived > bytes {
                return Err(PackError::Damaged);
            }
            let share = u8::try_from(arrived * 100 / bytes.max(1)).unwrap_or(100);
            if share != last {
                last = share;
                on_progress(share);
            }
        }
        let (folder, file) = (self.folder.clone(), self.file(tongue));
        spawn_blocking(move || keep(&packed, sha256, &folder, &file))
            .await
            .map_err(std::io::Error::other)??;
        info!(name, "fetched a language");
        Ok(())
    }
}

/// Unpacks a file if it is the right one. Nobody ever sees half of it.
fn keep(packed: &[u8], sha256: &str, folder: &Path, file: &Path) -> Result<(), PackError> {
    if hexadecimal(&Sha256::digest(packed)) != sha256 {
        return Err(PackError::Damaged);
    }
    std::fs::create_dir_all(folder)?;
    let mut unpacked = tempfile::NamedTempFile::new_in(folder)?;
    let mut reader = GzDecoder::new(packed).take(MOST_UNPACKED);
    std::io::copy(&mut reader, &mut unpacked)?;
    unpacked.as_file_mut().flush()?;
    unpacked.persist(file).map_err(|error| error.error)?;
    Ok(())
}

fn hexadecimal(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(2 * bytes.len()), |mut text, byte| {
        let _ = write!(text, "{byte:02x}"); // never fails for a String
        text
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex as Lock;

    use flate2::Compression;
    use flate2::write::GzEncoder;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn pack(content: &[u8]) -> (Vec<u8>, String) {
        let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
        encoder.write_all(content).unwrap();
        let packed = encoder.finish().unwrap();
        let digest = hexadecimal(&Sha256::digest(&packed));
        (packed, digest)
    }

    /// A language for a test. It is never given back, which only matters for as long as the test runs.
    fn tongue(bytes: usize, sha256: &str) -> Tongue {
        let pack = Pack { name: "xx", bytes: bytes as u64, sha256: sha256.to_owned().leak() };
        let pack: &'static Pack = Box::leak(Box::new(pack));
        Tongue { code: "xx", name: "Test", own_name: "Test", knows_name: true, pack }
    }

    async fn serve(answer: ResponseTemplate) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(path("/xx.tzf.gz")).respond_with(answer).mount(&server).await;
        server
    }

    #[tokio::test]
    async fn a_language_is_fetched_once() {
        let (packed, digest) = pack(b"a model");
        let server = serve(ResponseTemplate::new(200).set_body_bytes(packed.clone())).await;
        let folder = tempfile::tempdir().unwrap();
        let packs = Packs::from_source(folder.path().join("new"), &server.uri());
        let tongue = tongue(packed.len(), &digest);
        assert!(!packs.has(&tongue));
        let shares = Lock::new(Vec::new());
        let note = |share| shares.lock().unwrap().push(share);
        let (one, other) = tokio::join!(packs.fetch(&tongue, note), packs.fetch(&tongue, |_| ()));
        one.unwrap();
        other.unwrap();
        assert!(packs.has(&tongue));
        assert_eq!(std::fs::read(packs.file(&tongue)).unwrap(), b"a model");
        assert_eq!(shares.lock().unwrap().last(), Some(&100));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_for_another_language_if_theirs_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let packs = Packs::new(folder.path().to_owned());
        let tongue = Tongue::find("en").unwrap();
        std::fs::write(packs.file(tongue), "").unwrap();
        let _another = packs.busy.lock().await;
        let fetch = packs.fetch(tongue, |_| ());
        tokio::time::timeout(Duration::from_secs(1), fetch).await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn nothing_but_the_right_file_is_kept() {
        let (packed, digest) = pack(b"a model");
        let (other, _) = pack(b"another");
        let longer = [packed.clone(), vec![0]].concat();
        let missing = ResponseTemplate::new(404);
        let sends = |body: &[u8]| ResponseTemplate::new(200).set_body_bytes(body.to_vec());
        let half = &packed[..packed.len() / 2];
        for answer in [sends(&other), sends(&longer), sends(half), sends(b""), missing] {
            let server = serve(answer).await;
            let folder = tempfile::tempdir().unwrap();
            let packs = Packs::from_source(folder.path().to_owned(), &server.uri());
            let tongue = tongue(packed.len(), &digest);
            packs.fetch(&tongue, |_| ()).await.unwrap_err();
            assert!(!packs.has(&tongue));
            assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0, "nothing is left");
        }
    }

    /// `cargo test -p dex-agent -- --ignored the_real` fetches 33 MB, and hears nothing in silence.
    #[tokio::test]
    #[ignore = "needs the internet"]
    async fn the_real_server_has_the_real_file() {
        let folder = tempfile::tempdir().unwrap();
        let packs = Packs::new(folder.path().to_owned());
        let tongue = Tongue::find("en").unwrap();
        packs.fetch(tongue, |_| ()).await.unwrap();
        let unpacked = std::fs::metadata(packs.file(tongue)).unwrap().len();
        assert!((tongue.pack.bytes..MOST_UNPACKED).contains(&unpacked), "{unpacked} bytes");
    }

    #[test]
    fn a_language_only_comes_over_a_safe_connection() {
        let packs = Packs::new("/nowhere".into());
        assert!(packs.source.starts_with("https://huggingface.co/TelegramMessenger/"));
        let file = packs.file(Tongue::find("hi").unwrap());
        assert_eq!(file.parent(), Some(Path::new("/nowhere")));
        assert!(file.file_name().unwrap().to_str().unwrap().starts_with("hi-mr-ur-"));
    }
}

//! Plays recordings to Dex's ears, and prints what it makes of them and how long that takes.
//!
//! ```bash
//! say -v Samantha -o hello.wav --data-format=LEI16@16000 "Hey Dex, open Notes"
//! cargo run --release -p dex-runtime --example hear -- http://127.0.0.1:8910/v1 small *.wav
//! ```
//!
//! With the file of a language and its code in place of the address and the model, it hears without a
//! server: `hear -- en-ru-uk.tzf en *.wav`.
//!
//! It takes the way that speech takes in the app: noise reduction, voice detection, the listener, the
//! speech server and the instant commands. Nothing is opened or clicked. The model is one that never
//! answers, so that it only counts how often it is asked. The recordings have to be mono, 16 bit
//! and 16 kHz. With `--fast` in front of them they are not played in real time, so only the words
//! count and not the times.
//!
//! If there is a `hello.played.wav` next to `hello.wav`, that is what the Mac plays meanwhile, as macOS
//! hands it out.

use std::error::Error;
use std::path::Path;
use std::time::{Duration, Instant};

use dex_agent::agent::Agent;
use dex_agent::built_in::BuiltIn;
use dex_agent::model::Model;
use dex_agent::speech::Ears;
use dex_core::action::Action;
use dex_core::event::{
    Abilities, ActionStatus, AgentMessage, Attention, Caption, ClientMessage, Speaker,
};
use dex_core::kill::Generation;
use dex_core::media::MIC_SAMPLE_RATE;
use dex_core::settings::{ModelChoice, Pace, Provider};
use dex_core::tongue::Tongue;
use dex_perception::VOICE_MODEL;
use dex_perception::audio::{Detector, Heard};
use dex_perception::gate::Start;
use dex_transport::{DesktopEnd, Uplink};
use tokio::net::{TcpListener, TcpStream};

/// What is installed, as far as Dex knows here.
const APPS: [&str; 14] = [
    "Safari",
    "Notes",
    "Mail",
    "Calendar",
    "Music",
    "Maps",
    "Messages",
    "System Settings",
    "Google Chrome",
    "Visual Studio Code",
    "Slack",
    "Spotify",
    "WhatsApp",
    "QuickTime Player",
];
/// Quiet before each recording, in blocks of 10 ms.
const BEFORE: usize = 30;
/// The same after it, if something came of it and if nothing did.
const AFTER: (usize, usize) = (150, 320);
/// A sample that is louder belongs to the speech.
const LOUD: u16 = 400;
const BLOCK: Duration = Duration::from_millis(10);

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1).peekable();
    let (Some(url), Some(model)) = (args.next(), args.next()) else {
        return Err(
            "usage: hear <address of a speech server or file of a language> <model or code> [--fast] <recording>…".into()
        );
    };
    let is_fast = args.next_if_eq("--fast").is_some();
    let (mut desktop, agent) = dex_transport::local();
    let ears = Some(match Tongue::find(&model).filter(|_| !url.contains("://")) {
        Some(tongue) => BuiltIn::new(url.into(), VOICE_MODEL, tongue.code).into(),
        None => Ears::new(&url, &model, None),
    });
    let silent = TcpListener::bind("127.0.0.1:0").await?;
    let choice = ModelChoice {
        provider: Provider::Compatible,
        model: "silent".into(),
        base_url: Some(format!("http://{}", silent.local_addr()?)),
        pace: Pace::default(),
    };
    let model = Model::new(&choice, None)?;
    tokio::spawn(Agent { model, ears, mouth: None }.run(agent));
    let apps = APPS.map(str::to_owned).to_vec();
    send(&desktop, ClientMessage::Abilities(Abilities { apps, ..Abilities::default() })).await?;
    print("recording\tnoticed ms\tunderstood ms\tacted ms\twhat Dex heard\twhat it does");
    let mut detector = Detector::new(Start::Possible)?;
    for path in args {
        let samples = read(Path::new(&path))?;
        let played = Path::new(&path).with_extension("played.wav");
        let played = played.exists().then(|| read(&played)).transpose()?;
        let played = played.as_deref();
        let outcome = play(&mut desktop, &mut detector, &silent, &samples, played, is_fast).await?;
        let name = Path::new(&path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
        print(&format!("{name}\t{outcome}"));
    }
    Ok(())
}

#[expect(clippy::print_stdout, reason = "this is what the program is for")]
fn print(line: &str) {
    println!("{line}");
}

async fn send(desktop: &DesktopEnd, message: ClientMessage) -> Result<(), Box<dyn Error>> {
    Ok(desktop.uplink.send(Uplink::Message(message)).await?)
}

/// Plays one recording, and returns a line about what came of it.
async fn play(
    desktop: &mut DesktopEnd,
    detector: &mut Detector,
    model: &TcpListener,
    samples: &[i16],
    played: Option<&[i16]>,
    is_fast: bool,
) -> Result<String, Box<dyn Error>> {
    let mut played = played.map(|played| played.as_chunks::<{ Detector::BLOCK }>().0.iter());
    let quiet = |blocks: usize| std::iter::repeat_n(vec![0_i16; Detector::BLOCK], blocks);
    let speech = samples.as_chunks::<{ Detector::BLOCK }>().0.iter().map(|block| block.to_vec());
    let blocks: Vec<_> = quiet(BEFORE).chain(speech).chain(quiet(AFTER.1)).collect();
    let is_loud = |block: &Vec<i16>| block.iter().any(|sample| sample.unsigned_abs() > LOUD);
    let first = blocks.iter().position(is_loud).unwrap_or(0);
    let last = blocks.iter().rposition(is_loud).unwrap_or(0);

    let mut ticks = tokio::time::interval(BLOCK);
    let (mut began, mut ended) = (Instant::now(), Instant::now());
    let mut outcome = Outcome::default();
    for (index, block) in blocks.into_iter().enumerate() {
        if !is_fast {
            ticks.tick().await;
        }
        if index == first {
            began = Instant::now();
        }
        // The quiet before the recording is part of it.
        if index >= BEFORE
            && let Some(played) = &mut played
        {
            detector.all_played(played.next().unwrap_or(&[0; Detector::BLOCK]));
        }
        for event in detector.recorded(block) {
            let message = match event {
                Heard::Started => Uplink::Message(ClientMessage::SpeechStarted {
                    generation: Generation::default(),
                    attention: Attention::Name,
                }),
                Heard::Speech(chunk) => Uplink::Audio(chunk),
                Heard::Paused => Uplink::Message(ClientMessage::SpeechPaused),
                Heard::Resumed => Uplink::Message(ClientMessage::SpeechResumed),
                Heard::Ended => Uplink::Message(ClientMessage::SpeechEnded),
            };
            desktop.uplink.send(message).await?;
        }
        if index == last {
            ended = Instant::now();
        }
        while let Ok(message) = desktop.messages.try_recv() {
            outcome.take(desktop, message, began).await?;
        }
        while let Ok(asked) = tokio::time::timeout(Duration::ZERO, model.accept()).await {
            outcome.does.push("asks the model".into());
            outcome.questions.push(asked?.0);
        }
        if index > last + AFTER.0 && !outcome.does.is_empty() {
            break;
        }
    }
    detector.others_ended();
    let patience = Duration::from_millis(if is_fast { 2_500 } else { 700 });
    while let Ok(Some(message)) = tokio::time::timeout(patience, desktop.messages.recv()).await {
        outcome.take(desktop, message, began).await?;
    }
    send(desktop, ClientMessage::Cancel).await?;
    while tokio::time::timeout(Duration::from_millis(60), desktop.messages.recv()).await.is_ok() {}
    Ok(outcome.line(began, ended))
}

#[derive(Default)]
struct Outcome {
    noticed: Option<Instant>,
    understood: Option<Instant>,
    acted: Option<Instant>,
    heard: Vec<String>,
    does: Vec<String>,
    /// Requests to the model, which wait for an answer that never comes.
    questions: Vec<TcpStream>,
}

impl Outcome {
    async fn take(
        &mut self,
        desktop: &DesktopEnd,
        message: AgentMessage,
        began: Instant,
    ) -> Result<(), Box<dyn Error>> {
        let now = Instant::now();
        match message {
            AgentMessage::Hearing { .. } if now > began => {
                self.noticed.get_or_insert(now);
            }
            AgentMessage::Caption(Caption { speaker: Speaker::User, delta, .. }) => {
                self.understood.get_or_insert(now);
                self.heard.push(delta);
            }
            AgentMessage::Caption(Caption { speaker: Speaker::Agent, delta, .. })
                if !delta.is_empty() =>
            {
                self.does.push(format!("says {delta}"));
            }
            AgentMessage::Act { id, action, .. } => {
                self.acted.get_or_insert(now);
                self.does.push(match action {
                    Action::OpenApp { name } => format!("open {name}"),
                    Action::QuitApp { name } => format!("quit {name}"),
                    action => action.to_string(),
                });
                let status = ActionStatus::Done;
                send(desktop, ClientMessage::ActionResult { id, status, output: None }).await?;
            }
            AgentMessage::Feeling { feeling } => {
                self.understood.get_or_insert(now);
                self.does.push(format!("is {feeling:?}").to_lowercase());
            }
            AgentMessage::Stop { .. } => {
                self.understood.get_or_insert(now);
                self.does.push("stops".into());
            }
            AgentMessage::Problem { message } => self.does.push(message),
            _ => {}
        }
        Ok(())
    }

    fn line(&self, began: Instant, ended: Instant) -> String {
        let since = |from: Instant, then: Option<Instant>| match then {
            Some(then) => format!("{:.0}", (then - from).as_secs_f64() * 1_000.0),
            None => "-".to_owned(),
        };
        let does = if self.does.is_empty() { "nothing".to_owned() } else { self.does.join(", ") };
        [
            since(began, self.noticed),
            since(ended, self.understood),
            since(ended, self.acted),
            self.heard.join(" | "),
            does,
        ]
        .join("\t")
    }
}

/// Returns the samples of a recording. Each part of the file has a name and a length in front of it.
fn read(path: &Path) -> Result<Vec<i16>, Box<dyn Error>> {
    let file = std::fs::read(path)?;
    let part = |name: &[u8]| file.windows(4).position(|word| word == name).map(|at| at + 8);
    let number = |at: usize| file.get(at..at + 4)?.try_into().ok().map(u32::from_le_bytes);
    let rate = part(b"fmt ").and_then(|at| number(at + 4));
    let (Some(MIC_SAMPLE_RATE), Some(start)) = (rate, part(b"data")) else {
        return Err(format!("{} is no recording with 16 kHz", path.display()).into());
    };
    let (pairs, _) = file[start.min(file.len())..].as_chunks::<2>();
    Ok(pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect())
}

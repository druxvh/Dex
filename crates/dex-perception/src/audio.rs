//! Microphone input with echo cancellation and voice detection, and speech output.
//!
//! Input and output share one worker because the echo canceller has to know what the
//! speakers play in order to remove it from what the microphone hears. That is what lets
//! the user interrupt Dex while it is talking.
//!
//! While other applications play something, the same goes for that: a video must neither drown the
//! user's voice nor be taken for it.

use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, SupportedStreamConfig};
use dex_core::media::{AudioChunk, MIC_SAMPLE_RATE};
use libwebrtc::native::apm::AudioProcessingModule;
use libwebrtc::native::audio_resampler::AudioResampler;
use tokio::sync::mpsc;
use tracing::{error, warn};
use voice_activity_detector::VoiceActivityDetector;

use crate::canceller::{Canceller, Clean};
use crate::gate::{Edge, START_AFTER, SpeechGate, Start, VAD_CHUNK};
use crate::loopback::{self, Access, Loopback, LoopbackError};
use crate::playback;

/// Samples per 10 ms block, the unit WebRTC's audio code works in.
const BLOCK: usize = MIC_SAMPLE_RATE as usize / 100;
/// Chunks kept from before speech is detected, so the first syllable is not cut off.
const PRE_ROLL: usize = START_AFTER + 8;

/// Longest delay between dropping [`Audio`] and the devices closing.
const STOP_POLL: Duration = Duration::from_millis(200);

/// Time between two looks at whether other applications play something.
const LOOK: Duration = Duration::from_millis(400);
/// How long to go on once they are quiet, because the next song may follow.
const LINGER: Duration = Duration::from_secs(5);
/// What the Mac plays comes a hundred times a second, even if it is silence. After so long without
/// anything, the device is gone.
const GONE: Duration = Duration::from_secs(2);
/// Time until the next attempt if macOS refuses.
const RETRY: Duration = Duration::from_secs(30);

/// Audio hardware could not be used.
#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    /// No microphone.
    #[error("no microphone found")]
    NoMicrophone,
    /// No speakers.
    #[error("no audio output found")]
    NoSpeaker,
    /// The operating system refused, often for lack of permission.
    #[error("the audio device could not be opened: {0}")]
    Device(#[from] cpal::Error),
    /// The device only offers a sample format Dex does not handle.
    #[error("the audio device uses an unsupported format ({0})")]
    Format(SampleFormat),
    /// The voice detection model could not be loaded.
    #[error("voice detection could not start: {0}")]
    Vad(#[from] voice_activity_detector::Error),
    /// The worker thread could not be started.
    #[error("the audio thread could not start: {0}")]
    Thread(#[from] std::io::Error),
}

/// What the microphone picked up.
#[derive(Debug, Clone, PartialEq)]
pub enum Heard {
    /// The user started speaking.
    Started,
    /// Cleaned-up speech at [`MIC_SAMPLE_RATE`]. Only sent until it ends.
    Speech(AudioChunk),
    /// The user has not said anything for a moment, and may be done.
    Paused,
    /// The user goes on.
    Resumed,
    /// The user stopped speaking.
    Ended,
}

/// Plays the agent's voice.
#[derive(Clone)]
pub struct Speaker {
    queue: Arc<Mutex<VecDeque<i16>>>,
    sample_rate: u32,
    /// Kept between chunks: starting over every few milliseconds can be heard.
    resampler: Arc<Mutex<AudioResampler>>,
}

impl fmt::Debug for Speaker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Speaker").field("sample_rate", &self.sample_rate).finish_non_exhaustive()
    }
}

impl Speaker {
    fn new(sample_rate: u32) -> Self {
        Self { queue: Arc::default(), sample_rate, resampler: Arc::default() }
    }

    /// Queues a chunk behind whatever is still playing.
    pub fn play(&self, chunk: &AudioChunk) {
        let mut resampler = self.resampler.lock().unwrap_or_else(PoisonError::into_inner);
        let block = chunk.sample_rate as usize / 100;
        let mut converted = Vec::new();
        for samples in chunk.samples.chunks_exact(block) {
            converted.extend_from_slice(resampler.remix_and_resample(
                samples,
                chunk.sample_rate / 100,
                1,
                chunk.sample_rate,
                1,
                self.sample_rate,
            ));
        }
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).extend(converted);
    }

    /// Stops immediately and forgets everything queued.
    pub fn silence(&self) {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }

    /// Returns whether something is still playing.
    #[must_use]
    pub fn is_playing(&self) -> bool {
        !self.queue.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }
}

/// Open audio devices. Dropping this closes them.
#[derive(Debug)]
pub struct Audio {
    /// Plays the agent's voice.
    pub speaker: Speaker,
    stop: Arc<AtomicBool>,
}

impl Drop for Audio {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Raw audio from the device callbacks, as mono blocks at the device's own rate.
enum Block {
    Recorded(Vec<i16>),
    Played(Vec<i16>),
    /// Everything that the Mac plays, Dex included, at [`loopback::RATE`].
    AllPlayed(Vec<i16>),
    /// Other applications are quiet again.
    Quiet,
}

/// Rates the device callbacks run at.
#[derive(Clone, Copy)]
struct Rates {
    input: u32,
    output: u32,
}

/// Opens the default speakers, and the default microphone if somebody is there to hear it.
///
/// Blocks until the devices are running, which can take a moment.
///
/// # Errors
///
/// Fails if a device is missing, refused by the operating system or unsupported.
pub fn open(heard: Option<(mpsc::Sender<Heard>, Start)>) -> Result<Audio, AudioError> {
    let host = cpal::default_host();
    let out = host.default_output_device().ok_or(AudioError::NoSpeaker)?;
    let out_config = out.default_output_config()?;
    let input = match heard {
        None => None,
        Some((heard, start)) => {
            let mic = host.default_input_device().ok_or(AudioError::NoMicrophone)?;
            let config = mic.default_input_config()?;
            Some((mic, config, Detector::new(start)?, heard))
        }
    };

    let speaker = Speaker::new(out_config.sample_rate());
    let stop = Arc::new(AtomicBool::new(false));
    // Half a second of slack before blocks are dropped.
    let (blocks_tx, blocks_rx) = sync_channel(150);
    let (opened_tx, opened_rx) = sync_channel::<Result<(), AudioError>>(1);

    if input.is_some() {
        let (blocks, stopped) = (blocks_tx.clone(), Arc::clone(&stop));
        thread::Builder::new()
            .name("dex-loopback".into())
            .spawn(move || follow_others(&blocks, &stopped))?;
    }
    let (queue, stopped) = (Arc::clone(&speaker.queue), Arc::clone(&stop));
    thread::Builder::new().name("dex-audio".into()).spawn(move || {
        // Streams are tied to the thread that created them on some platforms.
        let streams = (|| -> Result<_, AudioError> {
            let recording = input
                .as_ref()
                .map(|(mic, config, ..)| open_input(mic, config, blocks_tx.clone()))
                .transpose()?;
            let playback = open_output(&out, &out_config, queue, blocks_tx)?;
            if let Some(recording) = &recording {
                recording.play()?;
            }
            playback.play()?;
            Ok((recording, playback))
        })();
        let _streams = match streams {
            Ok(streams) => {
                let _ = opened_tx.send(Ok(()));
                streams
            }
            Err(error) => {
                let _ = opened_tx.send(Err(error));
                return;
            }
        };
        match input {
            Some((_, config, detector, heard)) => {
                let rates = Rates { input: config.sample_rate(), output: out_config.sample_rate() };
                listen(&blocks_rx, &heard, &stopped, detector, rates);
            }
            None => {
                while !stopped.load(Ordering::Relaxed) {
                    let _ = blocks_rx.recv_timeout(STOP_POLL);
                }
            }
        }
    })?;
    match opened_rx.recv() {
        Ok(result) => result?,
        Err(_) => return Err(AudioError::NoMicrophone), // the thread panicked while opening
    }
    Ok(Audio { speaker, stop })
}

fn open_input(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    blocks: SyncSender<Block>,
) -> Result<cpal::Stream, AudioError> {
    fn build<T: SizedSample>(
        device: &cpal::Device,
        config: &SupportedStreamConfig,
        blocks: SyncSender<Block>,
    ) -> Result<cpal::Stream, AudioError>
    where
        i16: FromSample<T>,
    {
        let channels = usize::from(config.channels());
        let block = config.sample_rate() as usize / 100;
        let mut pending = Vec::with_capacity(block * 2);
        Ok(device.build_input_stream(
            (*config).into(),
            move |data: &[T], _: &_| {
                // The first channel is enough: laptop arrays carry the same voice in each.
                pending.extend(data.iter().step_by(channels).map(|s| i16::from_sample_(*s)));
                while pending.len() >= block {
                    let rest = pending.split_off(block);
                    let full = std::mem::replace(&mut pending, rest);
                    // Dropping audio is better than blocking the audio driver.
                    let _ = blocks.try_send(Block::Recorded(full));
                }
            },
            |error| error!(%error, "microphone failed"),
            None,
        )?)
    }
    match config.sample_format() {
        SampleFormat::F32 => build::<f32>(device, config, blocks),
        SampleFormat::I16 => build::<i16>(device, config, blocks),
        other => Err(AudioError::Format(other)),
    }
}

fn open_output(
    device: &cpal::Device,
    config: &SupportedStreamConfig,
    queue: Arc<Mutex<VecDeque<i16>>>,
    blocks: SyncSender<Block>,
) -> Result<cpal::Stream, AudioError> {
    fn build<T: SizedSample + FromSample<i16>>(
        device: &cpal::Device,
        config: &SupportedStreamConfig,
        queue: Arc<Mutex<VecDeque<i16>>>,
        blocks: SyncSender<Block>,
    ) -> Result<cpal::Stream, AudioError> {
        let channels = usize::from(config.channels());
        let block = config.sample_rate() as usize / 100;
        let mut played = Vec::with_capacity(block * 2);
        Ok(device.build_output_stream(
            (*config).into(),
            move |data: &mut [T], _: &_| {
                {
                    let mut queue = queue.lock().unwrap_or_else(PoisonError::into_inner);
                    for frame in data.chunks_mut(channels) {
                        let sample = queue.pop_front().unwrap_or(0);
                        frame.fill(T::from_sample_(sample));
                        played.push(sample);
                    }
                }
                while played.len() >= block {
                    let rest = played.split_off(block);
                    let full = std::mem::replace(&mut played, rest);
                    let _ = blocks.try_send(Block::Played(full));
                }
            },
            |error| error!(%error, "speaker failed"),
            None,
        )?)
    }
    match config.sample_format() {
        SampleFormat::F32 => build::<f32>(device, config, queue, blocks),
        SampleFormat::I16 => build::<i16>(device, config, queue, blocks),
        other => Err(AudioError::Format(other)),
    }
}

/// What the Mac plays, on its way to the echo canceller.
struct Reference {
    _loopback: Loopback,
    /// How many pieces of it have come.
    count: Arc<AtomicU32>,
    /// How many there were at the last look, and when that was less.
    seen: (u32, Instant),
}

impl Reference {
    fn open(blocks: SyncSender<Block>) -> Result<Self, LoopbackError> {
        const BLOCK: usize = loopback::RATE as usize / 100;
        let count = Arc::new(AtomicU32::new(0));
        let counter = Arc::clone(&count);
        let mut pending = Vec::with_capacity(BLOCK * 4);
        let loopback = Loopback::open(&[], move |samples| {
            counter.fetch_add(1, Ordering::Relaxed);
            pending.extend(samples.iter().map(|sample| i16::from_sample_(*sample)));
            while pending.len() >= BLOCK {
                let rest = pending.split_off(BLOCK);
                let full = std::mem::replace(&mut pending, rest);
                let _ = blocks.try_send(Block::AllPlayed(full));
            }
        })?;
        Ok(Self { _loopback: loopback, count, seen: (0, Instant::now()) })
    }

    /// Returns whether nothing has come for a while.
    fn is_gone(&mut self) -> bool {
        let count = self.count.load(Ordering::Relaxed);
        if count != self.seen.0 {
            self.seen = (count, Instant::now());
        }
        self.seen.1.elapsed() > GONE
    }
}

/// Fetches what the Mac plays for as long as other applications play something, if the user lets
/// Dex hear it. Never asks them.
///
/// There is no need for it while nobody plays anything, and macOS shows a dot in the menu bar as long
/// as it goes on.
fn follow_others(blocks: &SyncSender<Block>, stop: &AtomicBool) {
    let mut reference: Option<Reference> = None;
    let mut last: Option<Instant> = None;
    let mut rests_until: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        let is_allowed = loopback::access() == Access::Allowed;
        // Nobody else hears what comes out of headphones.
        if is_allowed && playback::others_play() == Some(true) && !playback::is_on_headphones() {
            last = Some(Instant::now());
        }
        let is_wanted = last.is_some_and(|last| last.elapsed() < LINGER);
        let has_ended = !is_wanted || reference.as_mut().is_some_and(Reference::is_gone);
        if has_ended && reference.take().is_some() {
            let _ = blocks.send(Block::Quiet); // fails only once the session is over
        }
        let may_open = rests_until.is_none_or(|until| Instant::now() > until);
        if is_wanted && reference.is_none() && may_open {
            match Reference::open(blocks.clone()) {
                Ok(open) => reference = Some(open),
                Err(error) => {
                    warn!(%error);
                    rests_until = Some(Instant::now() + RETRY);
                }
            }
        }
        thread::sleep(LOOK);
    }
}

/// Cleans up the microphone signal and reports speech until told to stop.
fn listen(
    blocks: &Receiver<Block>,
    heard: &mpsc::Sender<Heard>,
    stop: &AtomicBool,
    mut detector: Detector,
    rates: Rates,
) {
    let (mut from_mic, mut from_speaker) = (AudioResampler::default(), AudioResampler::default());
    let mut from_loopback = AudioResampler::default();

    while !stop.load(Ordering::Relaxed) {
        // The timeout only exists to notice `stop` when a device stalls.
        let Ok(block) = blocks.recv_timeout(STOP_POLL) else { continue };
        let events = match block {
            Block::Played(samples) => {
                let samples = to_mic_rate(&mut from_speaker, &samples, rates.output);
                detector.played(&samples);
                continue;
            }
            Block::AllPlayed(samples) => {
                let samples = to_mic_rate(&mut from_loopback, &samples, loopback::RATE);
                detector.all_played(&samples);
                continue;
            }
            Block::Recorded(samples) => {
                detector.recorded(to_mic_rate(&mut from_mic, &samples, rates.input))
            }
            Block::Quiet => detector.others_ended(),
        };
        for event in events {
            if heard.blocking_send(event).is_err() {
                return; // the session is over
            }
        }
    }
}

/// Finds speech in what a microphone records.
pub struct Detector {
    /// Reduces noise, and makes everybody about as loud.
    processing: AudioProcessingModule,
    /// Takes out Dex's own voice.
    own: Canceller,
    /// Takes out everything that the Mac plays, while other applications play something.
    all: Option<Canceller>,
    way: Way,
    vad: VoiceActivityDetector,
    segmenter: Segmenter,
    pending: Vec<i16>,
    /// How likely it is that there is more in that than an echo.
    presence: f32,
}

/// Where the sound of the microphone goes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Nothing plays, so there is only noise to take out.
    Direct,
    Own,
    All,
}

/// How late a sound can be known, compared to its echo, in milliseconds. Dex hands over its own voice
/// before that is played. macOS hands out what others play up to 40 ms after it was.
const LATE: (usize, usize) = (10, 70);

impl fmt::Debug for Detector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Detector").field("way", &self.way).finish_non_exhaustive()
    }
}

impl Detector {
    /// Samples that [`Detector::recorded`] and [`Detector::played`] take at once: 10 ms at
    /// [`MIC_SAMPLE_RATE`].
    pub const BLOCK: usize = BLOCK;

    /// Loads the model that tells speech from other sounds.
    ///
    /// # Errors
    ///
    /// Fails if it cannot be loaded.
    pub fn new(start: Start) -> Result<Self, AudioError> {
        let vad = VoiceActivityDetector::builder()
            .sample_rate(MIC_SAMPLE_RATE)
            .chunk_size(VAD_CHUNK)
            .build()?;
        Ok(Self {
            processing: AudioProcessingModule::new(false, true, true, true),
            own: Canceller::new(LATE.0),
            all: None,
            way: Way::Direct,
            vad,
            segmenter: Segmenter { gate: SpeechGate::new(start), ..Segmenter::default() },
            pending: Vec::with_capacity(VAD_CHUNK * 4),
            presence: 1.0,
        })
    }

    /// Takes in what Dex says, so that it is not mistaken for the user. Silence counts as well.
    pub fn played(&mut self, samples: &[i16]) {
        self.own.played(samples);
    }

    /// Takes in everything that the Mac plays, while other applications play something. What Dex
    /// says is part of it, and has to come through [`Self::played`] all the same.
    pub fn all_played(&mut self, samples: &[i16]) {
        self.all.get_or_insert_with(|| Canceller::new(LATE.1)).played(samples);
    }

    /// Goes back to Dex's own voice, and returns what is new.
    pub fn others_ended(&mut self) -> Vec<Heard> {
        let heard = if self.way == Way::All { self.go(Way::Direct) } else { Vec::new() };
        self.all = None;
        heard
    }

    /// Takes in what the microphone has recorded, and returns what is new.
    pub fn recorded(&mut self, mut samples: Vec<i16>) -> Vec<Heard> {
        let way = if self.all.as_ref().is_some_and(Canceller::is_needed) {
            Way::All
        } else if self.own.is_needed() {
            Way::Own
        } else {
            Way::Direct
        };
        let mut heard = self.go(way);
        // Both have to get it, but only one of them is at work.
        let by_all = self.all.as_mut().and_then(|all| all.recorded(&samples));
        let by_own = self.own.recorded(&samples);
        let clean = by_all.or(by_own).unwrap_or_else(|| {
            let rate = MIC_SAMPLE_RATE.cast_signed();
            if let Err(error) = self.processing.process_stream(&mut samples, rate, 1) {
                warn!(%error, "audio processing skipped a block");
            }
            Clean { samples, presence: 1.0 }
        });
        heard.extend(self.push(&clean));
        heard
    }

    /// Goes another way from now on, and returns what is new in what the last one still had.
    fn go(&mut self, way: Way) -> Vec<Heard> {
        let last = std::mem::replace(&mut self.way, way);
        if last == way {
            return Vec::new();
        }
        let rest = match last {
            Way::Direct => None,
            Way::Own => Some(self.own.finish()),
            Way::All => self.all.as_mut().map(Canceller::finish),
        };
        let heard = rest.map_or_default(|rest| self.push(&rest));
        match way {
            Way::Direct => {}
            Way::Own => self.own.start(),
            Way::All => {
                if let Some(all) = &mut self.all {
                    all.start();
                }
            }
        }
        heard
    }

    /// Looks for speech in what is left of the sound.
    fn push(&mut self, clean: &Clean) -> Vec<Heard> {
        self.presence = clean.presence;
        self.pending.extend_from_slice(&clean.samples);
        let mut events = Vec::new();
        while self.pending.len() >= VAD_CHUNK {
            let rest = self.pending.split_off(VAD_CHUNK);
            let chunk = std::mem::replace(&mut self.pending, rest);
            // The rest of a video is still speech, but nobody is there who says it.
            let probability = self.vad.predict(chunk.iter().copied()) * self.presence;
            events.extend(self.segmenter.push(chunk, probability));
        }
        events
    }
}

fn to_mic_rate(resampler: &mut AudioResampler, block: &[i16], rate: u32) -> Vec<i16> {
    resampler.remix_and_resample(block, rate / 100, 1, rate, 1, MIC_SAMPLE_RATE).to_vec()
}

/// Returns how loud a chunk is: the root of the mean of the squares.
fn level(chunk: &[i16]) -> f32 {
    let squares: f32 = chunk.iter().map(|sample| f32::from(*sample).powi(2)).sum();
    #[expect(clippy::cast_precision_loss, reason = "a chunk is short")]
    let length = chunk.len().max(1) as f32;
    (squares / length).sqrt()
}

/// Cuts a stream of chunks into utterances.
#[derive(Default)]
struct Segmenter {
    gate: SpeechGate,
    recent: VecDeque<AudioChunk>,
}

impl Segmenter {
    fn push(&mut self, samples: Vec<i16>, probability: f32) -> Vec<Heard> {
        let level = level(&samples);
        let chunk = AudioChunk { sample_rate: MIC_SAMPLE_RATE, samples: samples.into() };
        match self.gate.push(probability, level) {
            Some(Edge::Started) => {
                let mut events = vec![Heard::Started];
                events.extend(self.recent.drain(..).map(Heard::Speech));
                events.push(Heard::Speech(chunk));
                events
            }
            Some(Edge::Paused) => vec![Heard::Speech(chunk), Heard::Paused],
            Some(Edge::Resumed) => vec![Heard::Resumed, Heard::Speech(chunk)],
            Some(Edge::Ended) => vec![Heard::Speech(chunk), Heard::Ended],
            None if self.gate.is_speaking() => vec![Heard::Speech(chunk)],
            None => {
                if self.recent.len() == PRE_ROLL {
                    self.recent.pop_front();
                }
                self.recent.push_back(chunk);
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speech_sounds_the_same_however_it_is_cut() {
        #[expect(clippy::cast_possible_truncation, reason = "a small amplitude")]
        let tone: Vec<i16> =
            (0..4_800).map(|i| ((f64::from(i) * 0.1).sin() * 8_000.0) as i16).collect();
        let play = |length| {
            let speaker = Speaker::new(48_000);
            for samples in tone.chunks(length) {
                speaker.play(&AudioChunk { sample_rate: 24_000, samples: samples.into() });
            }
            let queue = speaker.queue.lock().unwrap();
            queue.iter().copied().collect::<Vec<_>>()
        };
        let whole = play(tone.len());
        assert_eq!(whole.len(), 9_600);
        assert!(whole == play(240), "cut into pieces of 10 ms, as they arrive over WebRTC");
    }

    #[test]
    fn utterances_include_the_moment_before_detection() {
        let mut segmenter = Segmenter::default();
        let mut events = Vec::new();
        let quiet = 20;
        for index in 0..quiet + 10 {
            let probability = if index < quiet { 0.0 } else { 0.9 };
            events.extend(segmenter.push(vec![index + 100; VAD_CHUNK], probability));
        }
        assert_eq!(events[0], Heard::Started);
        let Heard::Speech(first) = &events[1] else { panic!("expected audio after the start") };
        // Detection takes a few loud chunks. The recording must reach back before them.
        assert!(first.samples[0] < quiet + 100, "starts at chunk {}", first.samples[0]);
        // Everything from there on arrives exactly once and in order.
        let order: Vec<i16> = events[1..]
            .iter()
            .map(|event| match event {
                Heard::Speech(chunk) => chunk.samples[0],
                other => panic!("unexpected {other:?}"),
            })
            .collect();
        assert!(order.windows(2).all(|pair| pair[1] == pair[0] + 1), "{order:?}");
    }

    #[test]
    fn silence_is_not_speech() {
        let mut vad = VoiceActivityDetector::builder()
            .sample_rate(MIC_SAMPLE_RATE)
            .chunk_size(VAD_CHUNK)
            .build()
            .unwrap();
        let silent = (0..10).map(|_| vad.predict([0_i16; VAD_CHUNK])).fold(0.0, f32::max);
        assert!(silent < 0.2, "silence scored {silent}");
    }
}

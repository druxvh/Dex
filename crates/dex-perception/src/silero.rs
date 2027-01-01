//! Tells speech from other sounds, with the Silero model.
//!
//! The model wants to have the end of the last chunk in front of each new one. It works without that,
//! but then every chunk begins with a click for it, and it misses short words such as "stop".

use dex_core::media::MIC_SAMPLE_RATE;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;
use ort::value::Tensor;

use crate::gate::VAD_CHUNK;

/// Version 5 of the model, from <https://github.com/snakers4/silero-vad>. Its license is in
/// `silero_vad.LICENSE`.
pub static MODEL: &[u8] = include_bytes!("silero_vad.onnx");
/// Samples from the end of the last chunk, fixed at 16 kHz.
const CONTEXT: usize = 64;
/// What the model remembers.
const STATE: [usize; 3] = [2, 1, 128];

/// Listens to one stream of sound.
#[derive(Debug)]
pub(crate) struct Silero {
    session: Session,
    state: Vec<f32>,
    context: [f32; CONTEXT],
}

impl Silero {
    /// Loads the model.
    pub(crate) fn new() -> Result<Self, ort::Error> {
        let session = Session::builder()?
            .with_optimization_level(GraphOptimizationLevel::Level3)?
            .with_intra_threads(1)?
            .with_inter_threads(1)?
            .commit_from_memory(MODEL)?;
        Ok(Self { session, state: vec![0.0; STATE.iter().product()], context: [0.0; CONTEXT] })
    }

    /// Returns how likely it is that somebody speaks in the next chunk, from 0 to 1.
    pub(crate) fn predict(&mut self, chunk: &[i16]) -> Result<f32, ort::Error> {
        let chunk = chunk.iter().map(|sample| f32::from(*sample) / f32::from(i16::MAX));
        let mut input: Vec<f32> = self.context.iter().copied().chain(chunk).collect();
        input.resize(CONTEXT + VAD_CHUNK, 0.0);
        self.context.copy_from_slice(&input[VAD_CHUNK..]);

        let outputs = self.session.run(ort::inputs![
            "input" => Tensor::from_array(([1, input.len()], input))?,
            "state" => Tensor::from_array((STATE, self.state.clone()))?,
            "sr" => Tensor::from_array(([0_i64; 0], vec![i64::from(MIC_SAMPLE_RATE)]))?,
        ])?;
        let (_, state) = outputs["stateN"].try_extract_tensor::<f32>()?;
        self.state = state.to_vec();
        let (_, output) = outputs["output"].try_extract_tensor::<f32>()?;
        Ok(output.first().copied().unwrap_or(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_chunk_comes_with_the_end_of_the_last_one() {
        let mut vad = Silero::new().unwrap();
        let chunk: Vec<i16> = (0..512).collect();
        assert!((0.0..=1.0).contains(&vad.predict(&chunk).unwrap()));
        let end: Vec<f32> =
            chunk[448..].iter().map(|sample| f32::from(*sample) / 32_767.0).collect();
        assert_eq!(vad.context.as_slice(), end);
        // The same sound is something else after another one.
        let mut other = Silero::new().unwrap();
        other.state.clone_from(&vad.state);
        assert_ne!(
            vad.predict(&[9_000; VAD_CHUNK]).unwrap(),
            other.predict(&[9_000; VAD_CHUNK]).unwrap()
        );
    }

    #[test]
    fn a_chunk_that_is_too_short_is_no_problem() {
        let mut vad = Silero::new().unwrap();
        assert!(vad.predict(&[]).unwrap() < 0.2 && vad.predict(&[1; 3]).unwrap() < 0.2);
    }
}

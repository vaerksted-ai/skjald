//! The seam between the recording engine and a speech-to-text engine.
//!
//! The engines themselves (whisper-rs with Metal / CoreML, Parakeet on ONNX Runtime) are not
//! in this crate: they pull in native libraries (ggml, ONNX) that `skjald-core` must not carry.
//! The host registers an implementation of [`Transcriber`] (`RecordingEngine::set_transcriber`)
//! and the engine feeds it one utterance at a time on its own thread.

/// One line of transcript from one utterance.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TranscribedLine {
    pub text: String,
    /// 0..1 from the engine's own word probabilities; `None` when it gave none. No default is invented.
    pub confidence: Option<f32>,
    /// The word the engine was least sure of, and where it stands in `text`
    /// (Unicode scalar offsets, end exclusive).
    pub uncertain_word: Option<String>,
    pub uncertain_start: Option<u32>,
    pub uncertain_end: Option<u32>,
    /// ISO 639-1 code the engine detected for this line ("da", "en"), if it says.
    pub language: Option<String>,
    /// The provider key of the engine that read this line ("localWhisper", "hviske", "parakeet"); only the routing
    /// transcriber sets it. It becomes `meetings.transcription_engines`.
    pub engine: Option<String>,
}

pub trait Transcriber: Send + Sync {
    /// A new take is starting: forget whatever the last one learned (the routing transcriber's detected language).
    /// Called by the recording engine at Start; most engines have nothing to forget.
    fn begin_take(&self) {}

    /// Whether utterances that are already waiting should be read together, in one call, up to
    /// one 30 s window. True for Whisper, which pays for a whole window however short the clip is;
    /// engines that cost by the second gain nothing from it. Asked again before every call, because a
    /// routing transcriber's engine can change during a take.
    fn merges_queued_speech(&self) -> bool {
        false
    }

    /// Transcribes one utterance of 16 kHz mono samples. `language` is the meeting's chosen
    /// language ("da", "en", "de"); `None` is auto-detect. An empty result is silence or noise.
    fn transcribe(&self, samples: &[f32], language: Option<&str>) -> Result<Vec<TranscribedLine>, String>;
}

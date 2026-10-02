//! Real speech through the real engine. Needs a Whisper model and a spoken clip, so every test is
//! `#[ignore]`d; run them with
//!
//!     SKJALD_TEST_MODELS_DIR=<dir with ggml-*.bin> SKJALD_TEST_CLIP_DIR=<dir with clip16k.wav, clip.m4a> \
//!         cargo test -p skjald-core --features whisper,metal --test whisper_real --release -- --ignored --nocapture
//!
//! The clip is made on a Mac with:
//!
//!     say -v Samantha -o clip.aiff "The quarterly budget review is scheduled for Thursday at ten thirty. \
//!         Please send the revised numbers to Maria before the meeting."
//!     afconvert -f WAVE -d LEI16@16000 -c 1 clip.aiff clip16k.wav
//!     afconvert -f m4af -d aac -b 64000 clip.aiff clip.m4a
#![cfg(feature = "whisper")]

use skjald_core::importing::{ImportEngine, TranscribeRequest};
use skjald_core::recording::transcribe::Transcriber;
use skjald_core::whisper::audio;
use skjald_core::whisper::service::WhisperService;
use std::path::PathBuf;
use std::time::Instant;

fn models_dir() -> PathBuf {
    std::env::var("SKJALD_TEST_MODELS_DIR").map(PathBuf::from).unwrap_or_else(|_| {
        PathBuf::from(std::env::var("HOME").unwrap()).join("Library/Application Support/skjald.vaerksted.ai/models")
    })
}

fn clip(name: &str) -> PathBuf {
    let dir = std::env::var("SKJALD_TEST_CLIP_DIR").unwrap_or_else(|_| "/tmp/skjald-engines-whisper".into());
    PathBuf::from(dir).join(name)
}

fn model() -> Option<String> {
    std::env::var("SKJALD_TEST_MODEL").ok()
}

fn words(text: &str) -> String {
    text.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect()
}

fn assert_spoken(text: &str) {
    let w = words(text);
    for expected in ["budget", "thursday", "maria", "meeting"] {
        assert!(w.contains(expected), "expected \"{expected}\" in: {text}");
    }
}

#[test]
#[ignore = "needs a Whisper model and the spoken clip"]
fn the_live_transcriber_hears_an_utterance() {
    let service = WhisperService::new(models_dir(), model());
    let (samples, seconds) = audio::load_16k_mono(&clip("clip16k.wav")).expect("decode the wav");
    let started = Instant::now();
    let lines = Transcriber::transcribe(service.as_ref(), &samples, Some("en")).expect("transcribe");
    let first = started.elapsed().as_secs_f64();
    let started = Instant::now();
    let lines_again = Transcriber::transcribe(service.as_ref(), &samples, Some("en")).expect("transcribe again");
    let warm = started.elapsed().as_secs_f64();
    let text = lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
    println!("live: \"{text}\"");
    println!(
        "live: {seconds:.1}s of speech: first call {first:.2}s (includes loading the model), warm {warm:.2}s => RTF {:.2}x faster than real time",
        seconds / warm
    );
    println!("live: tuning {:?}, confidence {:?}", service.engine().tuning(), lines[0].confidence);
    assert_spoken(&text);
    assert_eq!(lines_again.len(), lines.len());
    assert!(lines[0].confidence.is_some_and(|c| (0.0..=1.0).contains(&c)));
}

#[test]
#[ignore = "needs a Whisper model and the spoken clip"]
fn importing_an_m4a_decodes_resamples_finds_speech_and_transcribes() {
    let service = WhisperService::new(models_dir(), model());
    let stages = std::sync::Mutex::new(Vec::<(String, u32)>::new());
    let progress = |stage: &str, pct: u32, _msg: &str| {
        stages.lock().unwrap().push((stage.to_string(), pct));
        true
    };
    let started = Instant::now();
    let request = TranscribeRequest { language: Some("en".into()), model: model(), provider: None };
    let out = ImportEngine::transcribe(service.as_ref(), &clip("clip.m4a"), &request, &progress).expect("import transcribe");
    let elapsed = started.elapsed().as_secs_f64();
    let text = out.lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" ");
    println!("import: \"{text}\"");
    println!(
        "import: {:.1}s of audio in {elapsed:.2}s (decode + resample + speech detection + load + transcribe) => {:.2}x real time, {} line(s)",
        out.duration_seconds,
        out.duration_seconds / elapsed,
        out.lines.len()
    );
    assert_spoken(&text);
    assert!(out.lines.iter().all(|l| l.start_ms >= 0.0 && l.end_ms > l.start_ms));
    let stages = stages.lock().unwrap();
    assert_eq!(stages.first().map(|s| s.0.as_str()), Some("decoding"));
    assert!(stages.iter().any(|s| s.0 == "transcribing"));
    assert!(stages.windows(2).all(|w| w[0].1 <= w[1].1), "progress never goes backwards: {stages:?}");
}

#[test]
#[ignore = "needs a Whisper model and the spoken clip"]
fn cancelling_an_import_stops_it() {
    let service = WhisperService::new(models_dir(), model());
    let request = TranscribeRequest { language: Some("en".into()), model: model(), provider: None };
    let cancel_at_transcribing = |stage: &str, _: u32, _: &str| stage != "transcribing";
    let result = ImportEngine::transcribe(service.as_ref(), &clip("clip.m4a"), &request, &cancel_at_transcribing);
    assert!(result.is_err(), "a cancelled import must not return lines");
}

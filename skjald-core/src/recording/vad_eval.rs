//! Measures Silero against the energy gate on speech with known positions.
//!
//! Needs the `vad` feature and macOS (`say` makes the speech, `afconvert` makes it 16 kHz); it
//! skips itself anywhere else. Run it with output to see the table:
//!
//!   cargo test -p skjald-core --features vad vad_eval -- --nocapture
//!
//! The clips are synthetic speech from the system voices laid on a timeline of known sentences,
//! over three kinds of background (a quiet room, an office with a noise floor and keyboard clicks,
//! a faint far-away speaker). Ground truth is where each sentence was placed. For each detector:
//!
//! * recall:      the share of speech seconds that ended up inside an utterance;
//! * waste:       the share of utterance seconds that were NOT speech (what Whisper would be handed
//!                for nothing, and where it invents text);
//! * ghosts:      utterances with no speech in them at all;
//! * pieces:      utterances per sentence (1 is right; more means a sentence was split);
//! * merged:      utterances that span two sentences (a pause was bridged).
//!
//! Synthetic voices are cleaner than a phone call, so this says how the two compare, not how good
//! either is on a real meeting.

#![cfg(all(test, feature = "vad"))]

use super::segmenter::{Backend, Segmenter, Utterance, SAMPLE_RATE};
use std::path::Path;
use std::process::Command;

const SENTENCES: &[(&str, &str)] = &[
    ("Samantha", "Good morning everyone, let's start with the budget review for the third quarter."),
    ("Daniel", "I think we should move the launch to November, because the testing is not finished yet."),
    ("Samantha", "Can you share the numbers from last week? I would like to compare them."),
    ("Daniel", "Sure. Revenue is up four percent, but costs went up almost six."),
    ("Samantha", "That is a problem. Who owns the follow up on the supplier contract?"),
    ("Daniel", "I do. I will send an email to procurement before the end of the day."),
    ("Samantha", "Great. Then let's close the meeting here, thank you all for your time."),
];

/// A tiny deterministic generator, so a run is repeatable.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) as f32 / (1u64 << 31) as f32) * 2.0 - 1.0
    }
}

fn read_wav16(path: &Path) -> Option<Vec<f32>> {
    let bytes = std::fs::read(path).ok()?;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().ok()?) as usize;
        if id == b"data" {
            let end = (at + 8 + len).min(bytes.len());
            return Some(bytes[at + 8..end].chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]]) as f32 / 32768.0).collect());
        }
        at += 8 + len + (len & 1);
    }
    None
}

fn speak(dir: &Path, i: usize, voice: &str, text: &str) -> Option<Vec<f32>> {
    let aiff = dir.join(format!("s{i}.aiff"));
    let wav = dir.join(format!("s{i}.wav"));
    let ok = Command::new("say").args(["-v", voice, "-o"]).arg(&aiff).arg(text).status().ok()?.success();
    if !ok {
        return None;
    }
    let ok = Command::new("afconvert")
        .args(["-f", "WAVE", "-d", "LEI16@16000", "-c", "1"])
        .arg(&aiff)
        .arg(&wav)
        .status()
        .ok()?
        .success();
    if !ok {
        return None;
    }
    let mut samples = read_wav16(&wav)?;
    // Trim the synthesiser's own lead-in and tail so ground truth is tight.
    let loud = |s: &f32| s.abs() > 0.01;
    let first = samples.iter().position(loud)?;
    let last = samples.iter().rposition(loud)?;
    samples = samples[first..=last].to_vec();
    Some(samples)
}

struct Scenario {
    name: &'static str,
    noise: f32,
    clicks: bool,
    speech_gain: f32,
}

struct Timeline {
    audio: Vec<f32>,
    /// (start, end) seconds of each sentence.
    truth: Vec<(f64, f64)>,
}

fn build(clips: &[Vec<f32>], sc: &Scenario) -> Timeline {
    let mut rng = Lcg(42);
    let mut audio: Vec<f32> = Vec::new();
    let mut truth = Vec::new();
    // Gaps between sentences: some short (inside one thought), most longer.
    let gaps = [2.5, 1.2, 3.0, 0.9, 2.0, 1.6, 2.8];
    let rate = SAMPLE_RATE as f64;
    let mut lp = 0.0f32;
    let mut push_noise = |audio: &mut Vec<f32>, seconds: f64, rng: &mut Lcg| {
        let n = (seconds * rate) as usize;
        for i in 0..n {
            // Low-passed noise sounds like a room, white noise like a hiss; mix both.
            lp = 0.95 * lp + 0.05 * rng.next();
            let mut v = sc.noise * (rng.next() * 0.4 + lp * 6.0);
            if sc.clicks && (audio.len() + i) % (SAMPLE_RATE * 3 / 2) < 320 {
                v += 0.25 * rng.next(); // a key press: 20 ms, loud, broadband
            }
            audio.push(v);
        }
    };
    push_noise(&mut audio, 2.0, &mut rng);
    for (clip, gap) in clips.iter().zip(gaps.iter().cycle()) {
        let start = audio.len() as f64 / rate;
        audio.extend(clip.iter().map(|s| s * sc.speech_gain));
        let end = audio.len() as f64 / rate;
        truth.push((start, end));
        push_noise(&mut audio, *gap, &mut rng);
    }
    // The speech samples above have no noise under them; add it so the floor is continuous.
    let mut under = Lcg(7);
    let mut lp2 = 0.0f32;
    for &(a, b) in &truth {
        for i in (a * rate) as usize..((b * rate) as usize).min(audio.len()) {
            lp2 = 0.95 * lp2 + 0.05 * under.next();
            audio[i] += sc.noise * (under.next() * 0.4 + lp2 * 6.0);
        }
    }
    for s in &mut audio {
        *s = s.clamp(-1.0, 1.0);
    }
    Timeline { audio, truth }
}

fn overlap(a: (f64, f64), b: (f64, f64)) -> f64 {
    (a.1.min(b.1) - a.0.max(b.0)).max(0.0)
}

#[derive(Debug, Default)]
struct Score {
    recall: f64,
    waste: f64,
    ghosts: usize,
    pieces: f64,
    merged: usize,
    utterances: usize,
}

fn run(mut segmenter: Segmenter, t: &Timeline) -> (Score, Backend) {
    let backend = segmenter.backend();
    let started = std::time::Instant::now();
    let mut found: Vec<Utterance> = Vec::new();
    // Fed in 100 ms blocks like the microphone, so the live path is what is measured.
    for block in t.audio.chunks(SAMPLE_RATE / 10) {
        found.extend(segmenter.feed(block));
    }
    found.extend(segmenter.finish());
    let took = started.elapsed().as_secs_f64();
    println!("    ({backend:?}: {:.1} s of audio in {took:.2} s, {:.0}x real time)", t.audio.len() as f64 / SAMPLE_RATE as f64, t.audio.len() as f64 / SAMPLE_RATE as f64 / took.max(1e-6));
    let spans: Vec<(f64, f64)> = found.iter().map(|u| (u.start, u.start + u.duration())).collect();

    let speech_total: f64 = t.truth.iter().map(|&(a, b)| b - a).sum();
    let covered: f64 = t.truth.iter().map(|&s| spans.iter().map(|&u| overlap(s, u)).sum::<f64>()).sum();
    let utter_total: f64 = spans.iter().map(|&(a, b)| b - a).sum();
    let speech_in_utter: f64 = spans.iter().map(|&u| t.truth.iter().map(|&s| overlap(s, u)).sum::<f64>()).sum();
    let ghosts = spans.iter().filter(|&&u| t.truth.iter().all(|&s| overlap(s, u) < 0.05)).count();
    let pieces = t
        .truth
        .iter()
        .map(|&s| spans.iter().filter(|&&u| overlap(s, u) > 0.1).count() as f64)
        .sum::<f64>()
        / t.truth.len() as f64;
    let merged = spans.iter().filter(|&&u| t.truth.iter().filter(|&&s| overlap(s, u) > 0.3).count() > 1).count();
    (
        Score {
            recall: covered / speech_total,
            waste: if utter_total > 0.0 { 1.0 - speech_in_utter / utter_total } else { 0.0 },
            ghosts,
            pieces,
            merged,
            utterances: spans.len(),
        },
        backend,
    )
}

#[test]
fn silero_against_the_energy_gate_on_known_speech() {
    let _backend = crate::recording::segmenter::test_backend::force_default();
    let dir = tempfile::tempdir().unwrap();
    let mut clips = Vec::new();
    for (i, (voice, text)) in SENTENCES.iter().enumerate() {
        match speak(dir.path(), i, voice, text) {
            Some(c) => clips.push(c),
            None => {
                eprintln!("skipped: `say` / `afconvert` or the voice {voice} is not available here");
                return;
            }
        }
    }
    let speech: f64 = clips.iter().map(|c| c.len() as f64 / SAMPLE_RATE as f64).sum();
    println!("\n{} sentences, {:.0} s of speech\n", clips.len(), speech);
    println!("{:<34} {:>7} {:>7} {:>7} {:>7} {:>7} {:>5}", "scenario / detector", "recall", "waste", "ghosts", "pieces", "merged", "utts");

    let scenarios = [
        Scenario { name: "quiet room", noise: 0.0015, clicks: false, speech_gain: 0.8 },
        Scenario { name: "office noise + key clicks", noise: 0.012, clicks: true, speech_gain: 0.5 },
        Scenario { name: "faint speaker, quiet room", noise: 0.002, clicks: false, speech_gain: 0.06 },
        Scenario { name: "faint speaker + noise", noise: 0.008, clicks: true, speech_gain: 0.08 },
    ];
    let mut quiet: Option<(Score, Score)> = None;
    for sc in &scenarios {
        let t = build(&clips, sc);
        let (gate, gb) = run(Segmenter::energy(), &t);
        let (silero, sb) = run(Segmenter::new(), &t);
        assert_eq!((gb, sb), (Backend::Energy, Backend::Silero), "the detectors under test are the ones named");
        for (label, s) in [("energy gate", &gate), ("silero", &silero)] {
            println!(
                "{:<34} {:>6.0}% {:>6.0}% {:>7} {:>7.2} {:>7} {:>5}",
                format!("{} / {label}", sc.name),
                s.recall * 100.0,
                s.waste * 100.0,
                s.ghosts,
                s.pieces,
                s.merged,
                s.utterances
            );
        }
        if quiet.is_none() {
            quiet = Some((gate, silero));
        }
    }
    let (_, silero) = quiet.unwrap();
    assert!(silero.recall > 0.9, "Silero must hear clean speech: {silero:?}");
    assert_eq!(silero.ghosts, 0, "and not invent any: {silero:?}");
}

#[test]
fn a_long_unbroken_stretch_is_cut_at_the_cap_and_loses_nothing() {
    let _backend = crate::recording::segmenter::test_backend::force_default();
    let dir = tempfile::tempdir().unwrap();
    let Some(clip) = speak(dir.path(), 0, "Samantha", SENTENCES[0].1) else { return };
    // Many sentences back to back with no pause: more than the 25 s cap.
    let mut audio: Vec<f32> = vec![0.0; SAMPLE_RATE];
    while audio.len() < SAMPLE_RATE * 70 {
        audio.extend_from_slice(&clip);
    }
    audio.extend(vec![0.0; SAMPLE_RATE * 2]);
    let mut s = Segmenter::new();
    assert_eq!(s.backend(), Backend::Silero);
    let mut out = Vec::new();
    for block in audio.chunks(SAMPLE_RATE / 10) {
        out.extend(s.feed(block));
    }
    out.extend(s.finish());
    assert!(out.len() >= 2, "a 70 s monologue is more than one utterance, got {}", out.len());
    assert!(out.iter().all(|u| u.duration() <= 26.0), "{:?}", out.iter().map(|u| u.duration()).collect::<Vec<_>>());
    let total: f64 = out.iter().map(|u| u.duration()).sum();
    assert!(total > 60.0, "nearly all of it is kept, got {total:.1} s");
    for pair in out.windows(2) {
        assert!(pair[1].start >= pair[0].start + pair[0].duration() - 0.05, "no overlap between pieces");
    }
}

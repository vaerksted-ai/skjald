//! Reading an audio file into what Whisper wants: 16 kHz mono f32. Decoding is Symphonia (pure
//! Rust, so it runs on the phone), resampling is a sinc resampler (rubato), and speech is found
//! with the energy segmenter. Moved from the Tauri app's `audio/decoder.rs`, `audio_processing.rs`
//! and `common.rs`; the ffmpeg fallback stays in the Tauri app (a phone cannot spawn it).

use crate::recording::segmenter::Segmenter;
use anyhow::{anyhow, Result};
use rubato::{Resampler, SincFixedIn, SincInterpolationParameters, SincInterpolationType, WindowFunction};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const SAMPLE_RATE: u32 = 16_000;

/// `(percent 0..=100, message)`; returns nothing, cancellation is checked by the caller between steps.
pub type StepProgress<'a> = &'a dyn Fn(u32, &str);

#[derive(Debug, Clone)]
pub struct DecodedAudio {
    /// Interleaved when there is more than one channel.
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_seconds: f64,
}

/// What the file's own header says it holds against what could be read: a file that stops
/// short is broken, not finished. Shorter than this share of the declared length counts as cut off.
const COMPLETE_FRACTION: f64 = 0.9;
const CUT_OFF_MESSAGE: &str =
    "The audio file is cut off or damaged and could not be read to the end. Re-export or re-download it and try again.";

/// Whether fewer seconds were read than the file declares. Files that declare no length (or a
/// few seconds only) are never called cut off.
fn is_cut_short(decoded_seconds: f64, expected_seconds: Option<f64>) -> bool {
    expected_seconds.is_some_and(|expected| expected > 5.0 && decoded_seconds < expected * COMPLETE_FRACTION)
}

/// Decodes a whole file. `progress` is called about every 10 %.
pub fn decode_file(path: &Path, progress: Option<StepProgress<'_>>) -> Result<DecodedAudio> {
    let source = crate::importing::media::open_media_source(path)?;
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| anyhow!("Failed to probe audio format: {}", e))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("No audio track found in file"))?;
    let track_id = track.id;
    let mut sample_rate = track.codec_params.sample_rate.ok_or_else(|| anyhow!("Unknown sample rate"))?;
    let mut channels = track.codec_params.channels.map(|c| c.count() as u16).unwrap_or(1);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("Failed to create decoder: {}", e))?;
    let expected_samples = track
        .codec_params
        .n_frames
        .map(|frames| (frames as f64 * channels as f64) as usize);
    // How long the container says the audio is, to tell a clean end from a file that was cut off.
    let expected_seconds = track.codec_params.n_frames.map(|frames| frames as f64 / sample_rate as f64);

    let mut read_error: Option<String> = None;
    let mut all: Vec<f32> = Vec::new();
    let mut buf: Option<SampleBuffer<f32>> = None;
    let mut last_progress = 0u32;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(symphonia::core::errors::Error::IoError(ref e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => {
                log::warn!("whisper audio: error reading packet: {e}");
                read_error = Some(e.to_string());
                break;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                if buf.is_none() {
                    let spec = *decoded.spec();
                    // The container can declare a different rate than the decoder produces (HE-AAC
                    // declares 48 kHz and decodes the 24 kHz core): trust the decoder.
                    channels = spec.channels.count() as u16;
                    sample_rate = spec.rate;
                    buf = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
                }
                if let Some(b) = buf.as_mut() {
                    b.copy_interleaved_ref(decoded);
                    all.extend_from_slice(b.samples());
                }
                if let (Some(report), Some(expected)) = (progress, expected_samples) {
                    let now = ((all.len() as f64 / expected.max(1) as f64) * 100.0) as u32;
                    if now >= last_progress + 10 && now <= 100 {
                        last_progress = now;
                        report(now, &format!("Decoding audio: {now}%"));
                    }
                }
            }
            Err(e) => {
                log::warn!("whisper audio: error decoding packet: {e}");
                continue;
            }
        }
    }
    if let Some(report) = progress {
        report(100, "Decoding complete");
    }
    if all.is_empty() {
        return Err(anyhow!("No audio samples decoded from file"));
    }
    let frames = all.len() / channels.max(1) as usize;
    let decoded_seconds = frames as f64 / sample_rate.max(1) as f64;
    if is_cut_short(decoded_seconds, expected_seconds) {
        return Err(anyhow!(CUT_OFF_MESSAGE));
    }
    // A read error after (nearly) all of the audio is a damaged tail, not a lost recording.
    if let Some(e) = read_error {
        if expected_seconds.map_or(true, |expected| decoded_seconds < expected * COMPLETE_FRACTION) {
            return Err(anyhow!("{CUT_OFF_MESSAGE} ({e})"));
        }
    }
    Ok(DecodedAudio {
        samples: all,
        sample_rate,
        channels: channels.max(1),
        duration_seconds: frames as f64 / sample_rate as f64,
    })
}

/// Averages the first two channels (a microphone array's other channels can be anti-phase noise).
pub fn to_mono(audio: &[f32], channels: u16) -> Vec<f32> {
    if channels <= 1 {
        return audio.to_vec();
    }
    let used = channels.min(2) as usize;
    audio
        .chunks(channels as usize)
        .map(|frame| frame.iter().take(used).sum::<f32>() / used as f32)
        .collect()
}

fn normalize(mut samples: Vec<f32>) -> Vec<f32> {
    let max_abs = samples.iter().filter(|s| s.is_finite()).fold(0.0f32, |a, s| a.max(s.abs()));
    if max_abs > 1.0 {
        let scale = 1.0 / max_abs;
        samples.iter_mut().for_each(|s| *s *= scale);
    }
    for s in &mut samples {
        *s = if s.is_finite() { s.clamp(-1.0, 1.0) } else { 0.0 };
    }
    samples
}

/// One sinc resampling pass (anti-aliased; linear interpolation made the voice detector miss
/// speech in long recordings, which is why the Tauri app uses sinc too).
pub fn resample(input: &[f32], from: u32, to: u32) -> Result<Vec<f32>> {
    if input.is_empty() || from == to {
        return Ok(input.to_vec());
    }
    let ratio = to as f64 / from as f64;
    let (sinc_len, interpolation, oversampling) = if ratio >= 2.0 {
        (512, SincInterpolationType::Cubic, 512)
    } else if ratio >= 1.5 {
        (384, SincInterpolationType::Cubic, 384)
    } else if ratio > 1.0 {
        (256, SincInterpolationType::Linear, 256)
    } else if ratio <= 0.5 {
        (512, SincInterpolationType::Cubic, 512)
    } else {
        (384, SincInterpolationType::Linear, 384)
    };
    let params = SincInterpolationParameters {
        sinc_len,
        f_cutoff: 0.95,
        interpolation,
        oversampling_factor: oversampling,
        window: WindowFunction::BlackmanHarris2,
    };
    let mut resampler = SincFixedIn::<f32>::new(ratio, 2.0, params, input.len(), 1)
        .map_err(|e| anyhow!("resampler: {e}"))?;
    let out = resampler.process(&[input.to_vec()], None).map_err(|e| anyhow!("resample: {e}"))?;
    Ok(out.into_iter().next().unwrap_or_default())
}

/// Resamples in 60 s pieces with a 100 ms cross-fade, so a long file does not need one huge
/// resampler (memory) while keeping the sinc quality.
fn resample_chunked(input: &[f32], from: u32, to: u32, progress: Option<StepProgress<'_>>) -> Result<Vec<f32>> {
    let chunk = from as usize * 60;
    let overlap_in = from as usize / 10;
    let ratio = to as f64 / from as f64;
    let overlap_out = (overlap_in as f64 * ratio) as usize;
    let mut ranges = Vec::new();
    let mut start = 0usize;
    while start < input.len() {
        ranges.push((start, (start + chunk + overlap_in).min(input.len())));
        start += chunk;
    }
    let total = ranges.len();
    let mut out: Vec<f32> = Vec::with_capacity((input.len() as f64 * ratio) as usize + 1024);
    for (i, (a, b)) in ranges.into_iter().enumerate() {
        let piece = resample(&input[a..b], from, to)?;
        if i == 0 {
            out.extend_from_slice(&piece);
        } else {
            let fade = overlap_out.min(piece.len()).min(out.len());
            if fade > 0 {
                let at = out.len() - fade;
                for k in 0..fade {
                    let t = k as f32 / fade as f32;
                    out[at + k] = out[at + k] * (1.0 - t) + piece[k] * t;
                }
                out.extend_from_slice(&piece[fade..]);
            } else {
                out.extend_from_slice(&piece);
            }
        }
        if let Some(report) = progress {
            let pct = ((i + 1) * 100 / total) as u32;
            report(pct, &format!("Resampling audio: {pct}%"));
        }
    }
    Ok(out)
}

impl DecodedAudio {
    /// 16 kHz mono, in the range -1..1: what Whisper and the segmenter take.
    pub fn to_whisper_format(&self, progress: Option<StepProgress<'_>>) -> Result<Vec<f32>> {
        let mono = normalize(to_mono(&self.samples, self.channels));
        if self.sample_rate == SAMPLE_RATE {
            return Ok(mono);
        }
        const LARGE: usize = 14_400_000;
        let mut out = if mono.len() > LARGE {
            resample_chunked(&mono, self.sample_rate, SAMPLE_RATE, progress)?
        } else {
            let r = resample(&mono, self.sample_rate, SAMPLE_RATE)?;
            if let Some(report) = progress {
                report(100, "Resampling audio: 100%");
            }
            r
        };
        // The sinc resampler overshoots slightly (Gibbs).
        out.iter_mut().for_each(|s| *s = s.clamp(-1.0, 1.0));
        Ok(out)
    }
}

/// Reads a file straight to 16 kHz mono.
pub fn load_16k_mono(path: &Path) -> Result<(Vec<f32>, f64)> {
    let decoded = decode_file(path, None)?;
    let duration = decoded.duration_seconds;
    Ok((decoded.to_whisper_format(None)?, duration))
}

// ---------------------------------------------------------------------------
// Speech segments
// ---------------------------------------------------------------------------

/// A stretch of speech cut out of a file. Times are ms from the start of the file.
#[derive(Debug, Clone, PartialEq)]
pub struct SpeechSegment {
    pub samples: Vec<f32>,
    pub start_ms: f64,
    pub end_ms: f64,
}

/// Longest stretch handed to Whisper at once (it works on 30 s windows).
pub const MAX_SEGMENT_SECONDS: usize = 25;

/// Finds the speech in a 16 kHz mono file with the energy segmenter and cuts anything longer than
/// 25 s at its quietest point. `on_progress(percent, found)` returns `false` to cancel.
pub fn speech_segments(
    samples: &[f32],
    mut on_progress: impl FnMut(u32, usize) -> bool,
) -> Result<Vec<SpeechSegment>> {
    let mut segmenter = Segmenter::for_file();
    let mut found: Vec<SpeechSegment> = Vec::new();
    let sr = SAMPLE_RATE as f64;
    let total = samples.len().max(1);
    let mut done = 0usize;
    let mut last = 0u32;
    let push = |found: &mut Vec<SpeechSegment>, utterances: Vec<crate::recording::segmenter::Utterance>| {
        for u in utterances {
            let start_ms = u.start * 1000.0;
            let end_ms = start_ms + u.samples.len() as f64 / sr * 1000.0;
            found.push(SpeechSegment { samples: u.samples, start_ms, end_ms });
        }
    };
    for piece in samples.chunks(SAMPLE_RATE as usize * 10) {
        let out = segmenter.feed(piece);
        push(&mut found, out);
        done += piece.len();
        let pct = (done * 100 / total) as u32;
        if pct >= last + 5 {
            last = pct;
            if !on_progress(pct, found.len()) {
                return Err(anyhow!("Speech detection cancelled"));
            }
        }
    }
    let rest = segmenter.finish();
    push(&mut found, rest);

    let mut out = Vec::new();
    for segment in found {
        out.extend(split_at_silence(segment, MAX_SEGMENT_SECONDS * SAMPLE_RATE as usize));
    }
    Ok(out)
}

/// Cuts a long segment into pieces of about `max_samples`, each at the quietest 100 ms within 3 s of
/// the target. A hard cut loses the word it lands in; with no quiet spot the pieces overlap by 1 s.
pub fn split_at_silence(segment: SpeechSegment, max_samples: usize) -> Vec<SpeechSegment> {
    const SR: usize = SAMPLE_RATE as usize;
    const WINDOW: usize = SR / 10;
    const RADIUS: usize = SR * 3;
    const SILENT_RMS: f32 = 0.02;
    const OVERLAP: usize = SR;

    let total = segment.samples.len();
    if total <= max_samples {
        return vec![segment];
    }
    let ms_per_sample = (segment.end_ms - segment.start_ms) / total as f64;
    let mut result = Vec::new();
    let mut pos = 0usize;
    while pos < total {
        if total - pos <= max_samples {
            result.push(SpeechSegment {
                samples: segment.samples[pos..].to_vec(),
                start_ms: segment.start_ms + pos as f64 * ms_per_sample,
                end_ms: segment.end_ms,
            });
            break;
        }
        let target = pos + max_samples;
        let search_start = target.saturating_sub(RADIUS).max(pos + SR);
        let search_end = (target + RADIUS).min(total.saturating_sub(WINDOW));
        let mut best_split = target.min(total);
        let mut best_rms = f32::MAX;
        if search_start + WINDOW <= search_end {
            let mut idx = search_start;
            while idx + WINDOW <= search_end {
                let w = &segment.samples[idx..idx + WINDOW];
                let rms = (w.iter().map(|s| s * s).sum::<f32>() / WINDOW as f32).sqrt();
                if rms < best_rms {
                    best_rms = rms;
                    best_split = idx + WINDOW / 2;
                }
                idx += SR / 100;
            }
        }
        let end = if best_rms > SILENT_RMS { (best_split + OVERLAP).min(total) } else { best_split };
        result.push(SpeechSegment {
            samples: segment.samples[pos..end].to_vec(),
            start_ms: segment.start_ms + pos as f64 * ms_per_sample,
            end_ms: segment.start_ms + end as f64 * ms_per_sample,
        });
        pos = end;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(seconds: f64, amp: f32) -> Vec<f32> {
        (0..(seconds * SAMPLE_RATE as f64) as usize).map(|i| amp * (i as f32 * 0.3).sin()).collect()
    }

    fn wav_bytes(declared_seconds: u32, written_seconds: u32) -> Vec<u8> {
        let rate = 8000u32;
        let data = vec![1u8; (rate * written_seconds * 2) as usize];
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + rate * declared_seconds * 2).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(rate * declared_seconds * 2).to_le_bytes());
        b.extend_from_slice(&data);
        b
    }

    #[test]
    fn a_file_that_stops_short_of_its_declared_length_is_cut_off() {
        assert!(is_cut_short(20.0, Some(60.0)));
        assert!(!is_cut_short(59.0, Some(60.0)));
        assert!(!is_cut_short(3.0, Some(4.0)), "a short clip is not judged");
        assert!(!is_cut_short(20.0, None), "no declared length, nothing to compare");
    }

    #[test]
    fn a_complete_file_decodes_and_a_truncated_one_fails() {
        let dir = tempfile::tempdir().unwrap();
        let whole = dir.path().join("whole.wav");
        std::fs::write(&whole, wav_bytes(10, 10)).unwrap();
        assert!(decode_file(&whole, None).is_ok());
        let cut = dir.path().join("cut.wav");
        std::fs::write(&cut, wav_bytes(60, 10)).unwrap();
        let err = decode_file(&cut, None).unwrap_err().to_string();
        assert!(err.contains("cut off") || err.contains("probe"), "{err}");
    }

    #[test]
    fn mono_averages_the_first_two_channels() {
        assert_eq!(to_mono(&[1.0, 0.0, 0.5, 0.5], 2), vec![0.5, 0.5]);
        assert_eq!(to_mono(&[1.0, 0.0, 9.0, 0.5, 0.5, 9.0], 3), vec![0.5, 0.5]);
    }

    #[test]
    fn resampling_changes_the_length_by_the_ratio() {
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.05).sin()).collect();
        let out = resample(&input, 48_000, 16_000).unwrap();
        assert!((out.len() as i64 - 16_000).abs() < 400, "{}", out.len());
    }

    #[test]
    fn speech_is_found_with_its_time_and_silence_is_not() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let mut samples = vec![0.0f32; SAMPLE_RATE as usize * 2];
        samples.extend(tone(3.0, 0.3));
        samples.extend(vec![0.0f32; SAMPLE_RATE as usize * 4]);
        let found = speech_segments(&samples, |_, _| true).unwrap();
        assert_eq!(found.len(), 1);
        assert!((found[0].start_ms - 1800.0).abs() < 300.0, "{}", found[0].start_ms);
        assert!(speech_segments(&vec![0.0; SAMPLE_RATE as usize * 3], |_, _| true).unwrap().is_empty());
    }

    #[test]
    fn a_long_stretch_is_cut_into_pieces_no_longer_than_the_limit() {
        let _backend = crate::recording::segmenter::test_backend::force_energy();
        let samples = tone(70.0, 0.3);
        let found = speech_segments(&samples, |_, _| true).unwrap();
        assert!(found.len() >= 3);
        // The cut is looked for up to 3 s either side of the limit, and a cut through sound keeps 1 s of overlap.
        // On a steady tone every window is equally quiet, so where it lands differs between processors.
        assert!(found.iter().all(|s| s.samples.len() <= (MAX_SEGMENT_SECONDS + 4) * SAMPLE_RATE as usize));
    }

    #[test]
    fn cancelling_stops_the_search() {
        let samples = tone(30.0, 0.3);
        assert!(speech_segments(&samples, |_, _| false).is_err());
    }
}

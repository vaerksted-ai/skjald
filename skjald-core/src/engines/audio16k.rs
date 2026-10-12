//! Decoding an audio file to the mono 16 kHz `f32` samples the ONNX engines take.
//!
//! The recordings the native app makes are already 16 kHz mono WAV (`recording::wav`); imported
//! files are whatever the person picked (m4a, mp3, wav, ...), so they are decoded with Symphonia,
//! mixed down to mono and resampled with rubato.

use anyhow::{anyhow, Result};
use rubato::{FftFixedIn, Resampler};
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

pub const TARGET_RATE: u32 = 16_000;

/// Decodes `path` to mono samples at `TARGET_RATE`. Blocking.
pub fn decode_16k_mono(path: &Path) -> Result<Vec<f32>> {
    let (mono, rate) = decode_mono(path)?;
    resample_to_16k(&mono, rate)
}

/// Decodes to mono at the file's own sample rate.
fn decode_mono(path: &Path) -> Result<(Vec<f32>, u32)> {
    let source = crate::importing::media::open_media_source(path)?;
    let stream = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, stream, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| anyhow!("Could not read '{}' as audio: {e}", path.display()))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("No audio track in '{}'", path.display()))?;
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("Unsupported audio codec: {e}"))?;

    let mut mono: Vec<f32> = Vec::new();
    let mut rate = track.codec_params.sample_rate.unwrap_or(TARGET_RATE);
    let mut buffer: Option<SampleBuffer<f32>> = None;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(anyhow!("Failed to read audio: {e}")),
        };
        if packet.track_id() != track_id {
            continue;
        }
        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            // A damaged packet is skipped, as the desktop decoder does.
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(e) => return Err(anyhow!("Failed to decode audio: {e}")),
        };
        let spec = *decoded.spec();
        rate = spec.rate;
        let channels = spec.channels.count().max(1);
        let needs_new = buffer.as_ref().map_or(true, |b| b.capacity() < decoded.capacity() * channels);
        if needs_new {
            buffer = Some(SampleBuffer::<f32>::new(decoded.capacity() as u64, spec));
        }
        let buf = buffer.as_mut().expect("buffer was just created");
        buf.copy_interleaved_ref(decoded);
        for frame in buf.samples().chunks(channels) {
            mono.push(frame.iter().sum::<f32>() / channels as f32);
        }
    }
    if mono.is_empty() {
        return Err(anyhow!("'{}' has no audio in it", path.display()));
    }
    Ok((mono, rate))
}

/// Resamples mono audio from `rate` to 16 kHz (a no-op when it already is).
pub fn resample_to_16k(samples: &[f32], rate: u32) -> Result<Vec<f32>> {
    if rate == TARGET_RATE || samples.is_empty() {
        return Ok(samples.to_vec());
    }
    const CHUNK: usize = 4096;
    let mut resampler = FftFixedIn::<f32>::new(rate as usize, TARGET_RATE as usize, CHUNK, 2, 1)
        .map_err(|e| anyhow!("Could not set up the resampler: {e}"))?;
    let expected = (samples.len() as f64 * TARGET_RATE as f64 / rate as f64) as usize;
    let mut out: Vec<f32> = Vec::with_capacity(expected + CHUNK);
    let mut pos = 0;
    while samples.len() - pos >= resampler.input_frames_next() {
        let need = resampler.input_frames_next();
        let block = resampler
            .process(&[&samples[pos..pos + need]], None)
            .map_err(|e| anyhow!("Resampling failed: {e}"))?;
        out.extend_from_slice(&block[0]);
        pos += need;
    }
    if pos < samples.len() {
        let block = resampler
            .process_partial(Some(&[&samples[pos..]]), None)
            .map_err(|e| anyhow!("Resampling failed: {e}"))?;
        out.extend_from_slice(&block[0]);
    }
    // The filter delays its output; flush what is still inside it, then drop the delay so the
    // samples line up with the input in time (line timings depend on it).
    let delay = resampler.output_delay();
    while out.len() < expected + delay {
        let block = resampler
            .process_partial(None::<&[&[f32]]>, None)
            .map_err(|e| anyhow!("Resampling failed: {e}"))?;
        if block[0].is_empty() {
            break;
        }
        out.extend_from_slice(&block[0]);
    }
    let skip = delay.min(out.len());
    out.drain(..skip);
    out.truncate(expected);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resampling_48k_to_16k_keeps_the_duration() {
        let input: Vec<f32> = (0..48_000).map(|i| (i as f32 * 0.05).sin()).collect();
        let out = resample_to_16k(&input, 48_000).unwrap();
        assert!((out.len() as i64 - 16_000).abs() < 8, "got {}", out.len());
    }

    #[test]
    fn sixteen_k_passes_through() {
        let input = vec![0.5f32; 100];
        assert_eq!(resample_to_16k(&input, 16_000).unwrap(), input);
    }
}

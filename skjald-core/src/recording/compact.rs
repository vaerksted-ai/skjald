//! Compact audio: the take is a growing 16 kHz WAV while it is recorded (about 115 MB an hour, and a
//! crash loses nothing), and after Stop the host encodes it to AAC in an `.m4a` (a tenth of that).
//! The encoding is the host's (iOS has AVFoundation); this module is the part that must not be
//! wrong: it decodes the encoded file with the core's own decoder, and only when that matches the
//! WAV does the `.m4a` take the WAV's place. Until then the WAV stays, and `find_audio_file`
//! prefers `audio.m4a` only once it exists under that name.

use std::path::{Path, PathBuf};

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::partial::probe_audio_duration;

use super::wav::AUDIO_FILE;

/// What the host writes while encoding. Never called `audio.m4a`, so a crash mid-encode leaves
/// the WAV as the only audio and this as junk to sweep.
pub const COMPACTING_FILE: &str = "audio-compacting.m4a";
/// What the encoded file is called once verified.
pub const COMPACT_FILE: &str = "audio.m4a";
/// AAC adds priming and padding; a good encode is within this of the WAV's length.
const LENGTH_TOLERANCE_SECONDS: f64 = 1.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Compacted {
    pub path: PathBuf,
    pub wav_bytes: u64,
    pub m4a_bytes: u64,
    pub seconds: f64,
}

/// Decodes the whole file and returns the seconds of audio in it, and whether any of it is
/// not silence (an encoder that wrote zeros must not replace the recording).
pub fn decode_seconds(path: &Path) -> Result<(f64, bool), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("cannot open: {e}"))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(&ext.to_lowercase());
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|e| format!("not readable: {e}"))?;
    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or("no audio track")?;
    let id = track.id;
    let rate = track.codec_params.sample_rate.ok_or("unknown sample rate")?;
    let channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(1).max(1);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| format!("no decoder: {e}"))?;

    let mut frames: u64 = 0;
    let mut loud = false;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(SymphoniaError::ResetRequired) => break,
            Err(e) => return Err(format!("read failed: {e}")),
        };
        if packet.track_id() != id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(decoded) => {
                let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, *decoded.spec());
                buf.copy_interleaved_ref(decoded);
                frames += (buf.samples().len() / channels) as u64;
                if !loud {
                    loud = buf.samples().iter().any(|s| s.abs() > 0.002);
                }
            }
            // A damaged packet is a damaged file here: do not trade the recording for it.
            Err(e) => return Err(format!("decode failed: {e}")),
        }
    }
    Ok((frames as f64 / rate as f64, loud))
}

/// The encoded file, checked against the WAV it is to replace, is moved into place and the WAV
/// removed. On any mismatch nothing changes except that the bad encode is deleted.
pub fn finish_compaction(folder: &Path, encoded: &Path) -> Result<Compacted, String> {
    let wav = folder.join(AUDIO_FILE);
    let wav_bytes = std::fs::metadata(&wav).map_err(|_| "There is no WAV to replace.".to_string())?.len();
    let wav_seconds = probe_audio_duration(&wav).ok_or("The WAV's length could not be read.")?;
    let reject = |why: String| {
        let _ = std::fs::remove_file(encoded);
        Err(format!("The compact copy was not used: {why}"))
    };

    let (seconds, loud) = match decode_seconds(encoded) {
        Ok(v) => v,
        Err(e) => return reject(e),
    };
    if (seconds - wav_seconds).abs() > LENGTH_TOLERANCE_SECONDS {
        return reject(format!("it is {seconds:.1} s long and the recording is {wav_seconds:.1} s"));
    }
    if !loud && wav_seconds > 1.0 && wav_has_sound(&wav) {
        return reject("it decodes to silence".to_string());
    }

    let target = folder.join(COMPACT_FILE);
    std::fs::rename(encoded, &target).map_err(|e| format!("Could not move the compact copy into place: {e}"))?;
    // Read it once more from where it now lives, then let go of the WAV.
    match probe_audio_duration(&target) {
        Some(s) if (s - wav_seconds).abs() <= LENGTH_TOLERANCE_SECONDS => {}
        other => {
            let _ = std::fs::remove_file(&target);
            return Err(format!("The compact copy was not used: after moving it reads as {other:?} s"));
        }
    }
    let m4a_bytes = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
    std::fs::remove_file(&wav).map_err(|e| format!("Could not remove the WAV: {e}"))?;
    Ok(Compacted { path: target, wav_bytes, m4a_bytes, seconds: wav_seconds })
}

fn wav_has_sound(wav: &Path) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(wav) else { return false };
    let Ok(len) = f.metadata().map(|m| m.len()) else { return false };
    // Sample a few places rather than the whole file.
    let mut buf = vec![0u8; 32_000];
    for i in 0..8u64 {
        let at = 44 + (len.saturating_sub(44 + 32_000)) * i / 7;
        if f.seek(SeekFrom::Start(at)).is_err() {
            continue;
        }
        let n = f.read(&mut buf).unwrap_or(0);
        if buf[..n].chunks_exact(2).any(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() > 100) {
            return true;
        }
    }
    false
}

/// Removes a half-written encode left by a crash. Safe to call at any time a take is not being
/// encoded.
pub fn sweep_compacting(folder: &Path) {
    let _ = std::fs::remove_file(folder.join(COMPACTING_FILE));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::wav::WavWriter;

    fn tone_wav(folder: &Path, seconds: usize) {
        let mut w = WavWriter::create(&folder.join(AUDIO_FILE), 16_000).unwrap();
        let samples: Vec<f32> = (0..16_000 * seconds).map(|i| 0.3 * (i as f32 * 0.2).sin()).collect();
        w.write_samples(&samples).unwrap();
        w.finish().unwrap();
    }

    /// An `.m4a` made by macOS's own encoder (afconvert ships with every Mac), the same codec the
    /// phone's AVFoundation writes. Skipped where there is no afconvert.
    fn encode_with_afconvert(wav: &Path, out: &Path) -> bool {
        std::process::Command::new("afconvert")
            .args(["-f", "m4af", "-d", "aac", "-b", "32000"])
            .arg(wav)
            .arg(out)
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }

    #[test]
    fn a_good_encode_replaces_the_wav() {
        let dir = tempfile::tempdir().unwrap();
        tone_wav(dir.path(), 12);
        let encoded = dir.path().join(COMPACTING_FILE);
        if !encode_with_afconvert(&dir.path().join(AUDIO_FILE), &encoded) {
            eprintln!("skipped: no afconvert on this machine");
            return;
        }
        let done = finish_compaction(dir.path(), &encoded).unwrap();
        assert!(!dir.path().join(AUDIO_FILE).exists(), "the WAV is gone");
        assert!(dir.path().join(COMPACT_FILE).exists());
        assert!(done.m4a_bytes * 4 < done.wav_bytes, "{} vs {}", done.m4a_bytes, done.wav_bytes);
        assert!((done.seconds - 12.0).abs() < 0.05);
        // Everything that looks for the audio now finds the m4a.
        let found = crate::audio_files::find_audio_file(dir.path()).unwrap();
        assert_eq!(found.file_name().unwrap(), COMPACT_FILE);
        assert!((crate::partial::audio_duration_for_folder(dir.path()).unwrap() - 12.0).abs() < 1.0);
    }

    #[test]
    fn a_broken_encode_leaves_the_wav_alone() {
        let dir = tempfile::tempdir().unwrap();
        tone_wav(dir.path(), 5);
        let encoded = dir.path().join(COMPACTING_FILE);
        std::fs::write(&encoded, vec![7u8; 4000]).unwrap();
        let err = finish_compaction(dir.path(), &encoded).unwrap_err();
        assert!(err.contains("not used"), "{err}");
        assert!(dir.path().join(AUDIO_FILE).exists());
        assert!(!dir.path().join(COMPACT_FILE).exists());
        assert!(!encoded.exists(), "the bad encode is deleted");
    }

    #[test]
    fn an_encode_of_the_wrong_length_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let other = tempfile::tempdir().unwrap();
        tone_wav(dir.path(), 12);
        tone_wav(other.path(), 4);
        let short = dir.path().join(COMPACTING_FILE);
        if !encode_with_afconvert(&other.path().join(AUDIO_FILE), &short) {
            eprintln!("skipped: no afconvert on this machine");
            return;
        }
        let err = finish_compaction(dir.path(), &short).unwrap_err();
        assert!(err.contains("long"), "{err}");
        assert!(dir.path().join(AUDIO_FILE).exists());
    }

    #[test]
    fn a_missing_wav_or_encode_is_an_error_not_a_panic() {
        let dir = tempfile::tempdir().unwrap();
        assert!(finish_compaction(dir.path(), &dir.path().join(COMPACTING_FILE)).is_err());
        tone_wav(dir.path(), 3);
        assert!(finish_compaction(dir.path(), &dir.path().join(COMPACTING_FILE)).is_err());
        assert!(dir.path().join(AUDIO_FILE).exists());
    }
}

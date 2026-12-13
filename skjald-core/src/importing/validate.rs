//! Checking a file before it is imported: extension, size, and its length.

use super::media::open_media_source;
use super::transcript::{is_transcript_extension, parse_transcript, TRANSCRIPT_EXTENSIONS};
use crate::audio_files::AUDIO_EXTENSIONS;
use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Maximum file size: 20 GB (prevents OOM and excessive processing time).
pub const MAX_FILE_SIZE_BYTES: u64 = 20 * 1024 * 1024 * 1024;

/// Longest recording a phone imports. Decoding holds the whole file in memory, so a longer one
/// can run the phone out of memory and be killed with nothing shown.
pub const MAX_PHONE_IMPORT_SECONDS: f64 = 2.0 * 3600.0;

/// Refuses a recording longer than a phone can import, with a message that says what to do.
pub fn check_phone_length(duration_seconds: f64) -> Result<()> {
    if duration_seconds <= MAX_PHONE_IMPORT_SECONDS {
        return Ok(());
    }
    let minutes = (duration_seconds / 60.0).round() as u64;
    Err(anyhow!(
        "This recording is {} h {:02} min long. Skjald imports up to {} hours at a time on a phone. Split it into shorter parts and import them one by one.",
        minutes / 60,
        minutes % 60,
        (MAX_PHONE_IMPORT_SECONDS / 3600.0) as u64
    ))
}

/// Information about a selected audio file or transcript.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AudioFileInfo {
    pub path: String,
    pub filename: String,
    pub duration_seconds: f64,
    pub size_bytes: u64,
    /// Upper-case extension ("M4A", "SRT").
    pub format: String,
}

impl AudioFileInfo {
    pub fn is_transcript(&self) -> bool {
        is_transcript_extension(&self.format)
    }
}

/// Lower-case extension of `path`, or "".
pub fn extension_of(path: &Path) -> String {
    path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).unwrap_or_default()
}

/// Validate a file for import. `fallback_duration` is asked for the length of an audio file
/// whose container header does not say (and whose packets cannot be counted); the Tauri app
/// passes a full ffmpeg-backed decode here, a host without one passes `None`.
pub fn validate_import_file(
    path: &Path,
    fallback_duration: Option<&dyn Fn(&Path) -> Result<f64>>,
) -> Result<AudioFileInfo> {
    if !path.exists() {
        return Err(anyhow!("File does not exist: {}", path.display()));
    }

    let extension = extension_of(path);
    let is_transcript = is_transcript_extension(&extension);
    if !is_transcript && !AUDIO_EXTENSIONS.contains(&extension.as_str()) {
        return Err(anyhow!(
            "Unsupported format: .{}. Supported: {}, {}",
            extension,
            AUDIO_EXTENSIONS.join(", "),
            TRANSCRIPT_EXTENSIONS.join(", ")
        ));
    }

    let size_bytes = std::fs::metadata(path).map_err(|e| anyhow!("Cannot read file: {}", e))?.len();
    if size_bytes == 0 {
        return Err(anyhow!(
            "The file is empty (0 bytes). If it lives in iCloud or another cloud folder, wait for it to finish downloading and try again."
        ));
    }
    if size_bytes > MAX_FILE_SIZE_BYTES {
        return Err(anyhow!(
            "File too large: {:.2}GB. Maximum supported size is {}GB",
            size_bytes as f64 / (1024.0 * 1024.0 * 1024.0),
            MAX_FILE_SIZE_BYTES / (1024 * 1024 * 1024)
        ));
    }

    let filename = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Imported Audio").to_string();
    let format = extension.to_uppercase();

    // A text transcript: parse it now so a bad file fails here, and report its span.
    if is_transcript {
        let bytes = std::fs::read(path).map_err(|e| anyhow!("Cannot read file: {}", e))?;
        let parsed = parse_transcript(&bytes)?;
        return Ok(AudioFileInfo {
            path: path.to_string_lossy().to_string(),
            filename,
            duration_seconds: parsed.duration_seconds(),
            size_bytes,
            format,
        });
    }

    let duration_seconds = match audio_duration(path) {
        Ok(d) => d,
        Err(e) => match fallback_duration {
            Some(fallback) => fallback(path)?,
            None => return Err(e),
        },
    };

    Ok(AudioFileInfo { path: path.to_string_lossy().to_string(), filename, duration_seconds, size_bytes, format })
}

/// Turn a symphonia probe failure into something a person can act on.
fn probe_error(e: symphonia::core::errors::Error) -> anyhow::Error {
    use symphonia::core::errors::Error;
    match &e {
        Error::IoError(io) if io.kind() == std::io::ErrorKind::UnexpectedEof => anyhow!(
            "The audio file is incomplete or damaged (it ends before its header could be read). Re-export or re-download it and try again."
        ),
        Error::Unsupported(_) => anyhow!("This audio format is not recognised: {}", e),
        _ => anyhow!("Failed to probe audio format: {}", e),
    }
}

/// Length of an audio file from its container header, or, when that carries no frame count,
/// by summing its packets' durations (reads the file, decodes nothing).
pub fn audio_duration(path: &Path) -> Result<f64> {
    use symphonia::core::codecs::CODEC_TYPE_NULL;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let source = open_media_source(path)?;
    let mss = MediaSourceStream::new(source, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(probe_error)?;
    let mut format = probed.format;

    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| anyhow!("No audio track found in file"))?;
    let track_id = track.id;
    let sample_rate = track.codec_params.sample_rate.ok_or_else(|| anyhow!("Unknown sample rate"))?;

    if let Some(n_frames) = track.codec_params.n_frames {
        return Ok(n_frames as f64 / sample_rate as f64);
    }

    let mut frames: u64 = 0;
    loop {
        match format.next_packet() {
            Ok(packet) => {
                if packet.track_id() == track_id {
                    frames += packet.dur;
                }
            }
            Err(Error::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(Error::ResetRequired) => break,
            Err(e) => return Err(anyhow!("Could not read the audio file: {}", e)),
        }
    }
    if frames == 0 {
        return Err(anyhow!("Frame count not available in metadata"));
    }
    Ok(frames as f64 / sample_rate as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(seconds: u32) -> Vec<u8> {
        let rate = 8000u32;
        let data = vec![0u8; (rate * seconds * 2) as usize];
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes()); // PCM
        b.extend_from_slice(&1u16.to_le_bytes()); // mono
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&(data.len() as u32).to_le_bytes());
        b.extend_from_slice(&data);
        b
    }

    #[test]
    fn a_recording_over_two_hours_is_refused_with_its_length() {
        assert!(check_phone_length(2.0 * 3600.0).is_ok());
        let e = check_phone_length(3.0 * 3600.0 + 300.0).unwrap_err().to_string();
        assert!(e.contains("3 h 05 min") && e.contains("2 hours") && e.contains("Split"), "{e}");
    }

    #[test]
    fn missing_file() {
        let e = validate_import_file(Path::new("/nonexistent/file.mp4"), None).unwrap_err();
        assert!(e.to_string().contains("does not exist"));
    }

    #[test]
    fn wrong_extension() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.docx");
        std::fs::write(&p, b"x").unwrap();
        assert!(validate_import_file(&p, None).unwrap_err().to_string().contains("Unsupported format"));
    }

    #[test]
    fn empty_file_mentions_icloud() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.m4a");
        std::fs::write(&p, b"").unwrap();
        assert!(validate_import_file(&p, None).unwrap_err().to_string().contains("iCloud"));
    }

    #[test]
    fn wav_duration_from_header() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("memo.wav");
        std::fs::write(&p, wav(3)).unwrap();
        let info = validate_import_file(&p, None).unwrap();
        assert_eq!(info.format, "WAV");
        assert_eq!(info.filename, "memo");
        assert!((info.duration_seconds - 3.0).abs() < 0.01, "{}", info.duration_seconds);
        assert!(!info.is_transcript());
    }

    #[test]
    fn transcript_reports_its_span() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.srt");
        std::fs::write(&p, "1\n00:00:01,000 --> 00:00:04,000\nHello there\n").unwrap();
        let info = validate_import_file(&p, None).unwrap();
        assert!(info.is_transcript());
        assert!((info.duration_seconds - 4.0).abs() < 0.01);
    }

    #[test]
    fn unreadable_audio_uses_the_fallback_when_given() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.caf");
        std::fs::write(&p, b"not really caf").unwrap();
        assert!(validate_import_file(&p, None).is_err());
        let info = validate_import_file(&p, Some(&|_| Ok(42.0))).unwrap();
        assert_eq!(info.duration_seconds, 42.0);
    }
}

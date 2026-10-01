//! Finding the audio file in a session's folder.

use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

/// Supported audio file extensions for import and retranscription.
///
/// Includes native Symphonia formats (MP4, M4A, WAV, MP3, FLAC, OGG, AAC)
/// and FFmpeg-backed formats (MKV, WebM, WMA, CAF, AIFF, Opus, AMR).
/// Files Symphonia cannot decode (e.g. Opus in Ogg) also fall back to FFmpeg.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp4", "m4a", "m4b", "mov", "3gp", "wav", "mp3", "flac", "ogg", "oga", "opus", "aac",
    "aiff", "aif", "caf", "amr", "3ga", "mkv", "webm", "wma",
];

/// Find audio file in meeting folder
/// Tries common names first, then scans for any file with an audio extension
pub fn find_audio_file(folder: &Path) -> Result<PathBuf> {
    let candidates = [
        "audio.mp4", "audio.m4a", "audio.wav", "audio.mp3",
        "audio.flac", "audio.ogg", "recording.mp4",
        "audio.mkv", "audio.webm", "audio.wma",
    ];

    for name in candidates {
        let path = folder.join(name);
        if path.exists() {
            return Ok(path);
        }
    }

    // Fallback: scan folder for any file with an audio extension
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(ext) = path.extension() {
                let ext = ext.to_string_lossy().to_lowercase();
                if AUDIO_EXTENSIONS.contains(&ext.as_str()) {
                    return Ok(path);
                }
            }
        }
    }

    Err(anyhow!("No audio file found in: {}", folder.display()))
}

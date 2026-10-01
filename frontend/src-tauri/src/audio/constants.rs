/// Supported audio file extensions for import and retranscription.
///
/// Includes native Symphonia formats (MP4, M4A, WAV, MP3, FLAC, OGG, AAC)
/// and FFmpeg-backed formats (MKV, WebM, WMA, CAF, AIFF, Opus, AMR).
/// Files Symphonia cannot decode (e.g. Opus in Ogg) also fall back to FFmpeg.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp4", "m4a", "m4b", "mov", "3gp", "wav", "mp3", "flac", "ogg", "oga", "opus", "aac",
    "aiff", "aif", "caf", "amr", "3ga", "mkv", "webm", "wma",
];

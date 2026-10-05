/// Supported audio file extensions for import and retranscription.
///
/// Includes native Symphonia formats (MP4, M4A, WAV, MP3, FLAC, OGG, AAC)
/// and FFmpeg-backed formats (MKV, WebM, WMA, CAF, AIFF, Opus, AMR).
/// Files Symphonia cannot decode (e.g. Opus in Ogg) also fall back to FFmpeg.
pub use skjald_core::audio_files::AUDIO_EXTENSIONS;

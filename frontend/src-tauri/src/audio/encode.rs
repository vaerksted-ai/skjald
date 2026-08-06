// Platform dispatch for audio encoding.
//
// Desktop (Windows/macOS/Linux) spawns the ffmpeg sidecar; iOS forbids
// subprocess spawning, so it uses AVAssetWriter (via cidre) directly in-process.
// See encode_ffmpeg.rs / encode_ios.rs.

#[cfg(not(target_os = "ios"))]
pub use super::encode_ffmpeg::{encode_single_audio, merge_audio_files, AudioInput};

#[cfg(target_os = "ios")]
pub use super::encode_ios::{encode_single_audio, merge_audio_files};

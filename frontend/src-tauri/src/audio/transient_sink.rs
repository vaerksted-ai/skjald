// Phase 3: transient mic-only / system-only WAV sinks used exclusively to feed the
// online-meeting diarization split (see diarization.rs's `online_mode` branch).
//
// These files exist only for the lifetime of one recording + one diarization run: they
// are written outside the meeting folder tree (so `find_audio_file`'s extension-scan
// fallback can never mistake one for the real recording) and are always deleted via
// `TransientAudioGuard`, mirroring `DiarizationGuard`'s RAII single-flight pattern in
// diarization.rs.

use std::collections::HashSet;
use std::fs::File;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use hound::{SampleFormat, WavSpec, WavWriter};
use log::{info, warn};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

const TRANSIENT_SUBDIR: &str = "tmp_diarization";
pub const MIC_ONLY_FILENAME: &str = "mic_only.wav";
pub const SYS_ONLY_FILENAME: &str = "sys_only.wav";

/// Directory holding a given meeting's transient mic/system-only WAV files, e.g.
/// `{app_data_dir}/tmp_diarization/{meeting_folder_name}/`.
pub fn transient_dir(app_data_dir: &Path, meeting_folder_name: &str) -> PathBuf {
    app_data_dir.join(TRANSIENT_SUBDIR).join(meeting_folder_name)
}

/// A single-channel, throwaway WAV writer for one side (mic or system) of an
/// online-meeting recording. Written as 32-bit IEEE float PCM so decoding it later
/// (via `decoder::decode_audio_file`) round-trips the pipeline's `f32` samples exactly.
struct TransientAudioSink {
    writer: WavWriter<BufWriter<File>>,
}

impl TransientAudioSink {
    fn create(path: &Path, sample_rate: u32) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("Failed to create transient audio dir {:?}", parent))?;
        }
        let spec = WavSpec {
            channels: 1,
            sample_rate,
            bits_per_sample: 32,
            sample_format: SampleFormat::Float,
        };
        let writer = WavWriter::create(path, spec)
            .with_context(|| format!("Failed to create transient WAV writer at {:?}", path))?;
        Ok(Self { writer })
    }

    fn write_samples(&mut self, samples: &[f32]) -> Result<()> {
        for &sample in samples {
            self.writer.write_sample(sample)?;
        }
        Ok(())
    }

    fn finalize(self) -> Result<()> {
        self.writer
            .finalize()
            .context("Failed to finalize transient WAV file")
    }
}

/// Spawns a blocking task that drains `receiver` into a `TransientAudioSink` at `path`,
/// finalizing the WAV file once the channel closes (pipeline shutdown/stop_recording).
/// Runs via `spawn_blocking` since `hound::WavWriter` is synchronous I/O.
pub fn spawn_transient_writer(
    mut receiver: mpsc::UnboundedReceiver<Vec<f32>>,
    path: PathBuf,
    sample_rate: u32,
) -> JoinHandle<Result<()>> {
    tokio::task::spawn_blocking(move || {
        let mut sink = TransientAudioSink::create(&path, sample_rate)?;
        while let Some(samples) = receiver.blocking_recv() {
            sink.write_samples(&samples)?;
        }
        sink.finalize()
    })
}

/// RAII guard that deletes a meeting's transient diarization audio directory on drop,
/// so cleanup runs on every exit path of the online-mode diarization branch (success,
/// early `?` return, or panic-unwind) - mirrors `DiarizationGuard` in diarization.rs.
pub struct TransientAudioGuard {
    dir: PathBuf,
}

impl TransientAudioGuard {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }
}

impl Drop for TransientAudioGuard {
    fn drop(&mut self) {
        if self.dir.exists() {
            if let Err(e) = std::fs::remove_dir_all(&self.dir) {
                warn!(
                    "Failed to clean up transient diarization audio at {:?}: {}",
                    self.dir, e
                );
            }
        }
    }
}

/// Clears transient diarization audio left behind by a crash or forced shutdown, except for the
/// meeting folders named in `keep`: those were still being processed, are about to be resumed, and
/// without this audio would be redone from the mixed recording (losing the mic/call split).
/// Called once at app launch, before anything can start a new recording.
pub fn sweep_stale_transient_files(app_data_dir: &Path, keep: &HashSet<String>) {
    let root = app_data_dir.join(TRANSIENT_SUBDIR);
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_str().is_some_and(|name| keep.contains(name)) {
            continue;
        }
        let path = entry.path();
        let removed = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match removed {
            Ok(()) => info!("Swept stale transient diarization audio at {:?}", path),
            Err(e) => warn!("Failed to sweep transient diarization audio at {:?}: {}", path, e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_and_decode_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mic_only.wav");

        let mut sink = TransientAudioSink::create(&path, 48000).unwrap();
        let samples: Vec<f32> = vec![0.0, 0.25, -0.25, 0.5, -0.5];
        sink.write_samples(&samples).unwrap();
        sink.finalize().unwrap();

        let decoded = super::super::decoder::decode_audio_file(&path).unwrap();
        assert_eq!(decoded.sample_rate, 48000);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.samples.len(), samples.len());
        for (a, b) in decoded.samples.iter().zip(samples.iter()) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn sweep_removes_stale_files_without_touching_unrelated_dirs() {
        let app_data_dir = tempfile::tempdir().unwrap();
        let stale = transient_dir(app_data_dir.path(), "old-meeting");
        std::fs::create_dir_all(&stale).unwrap();
        std::fs::write(stale.join(MIC_ONLY_FILENAME), b"stale").unwrap();

        let unrelated = app_data_dir.path().join("models");
        std::fs::create_dir_all(&unrelated).unwrap();
        std::fs::write(unrelated.join("keep.bin"), b"keep").unwrap();

        sweep_stale_transient_files(app_data_dir.path(), &HashSet::new());

        assert!(!stale.exists());
        assert!(unrelated.join("keep.bin").exists());
    }

    #[test]
    fn guard_removes_active_session_dir_on_drop() {
        let app_data_dir = tempfile::tempdir().unwrap();
        let session_dir = transient_dir(app_data_dir.path(), "live-meeting");
        std::fs::create_dir_all(&session_dir).unwrap();
        std::fs::write(session_dir.join(SYS_ONLY_FILENAME), b"live").unwrap();

        {
            let _guard = TransientAudioGuard::new(session_dir.clone());
            assert!(session_dir.exists());
        }

        assert!(!session_dir.exists());
    }

    #[test]
    fn sweep_keeps_the_audio_of_meetings_about_to_be_resumed() {
        let app_data_dir = tempfile::tempdir().unwrap();
        let interrupted = transient_dir(app_data_dir.path(), "interrupted");
        let stale = transient_dir(app_data_dir.path(), "stale");
        for dir in [&interrupted, &stale] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(dir.join(SYS_ONLY_FILENAME), b"audio").unwrap();
        }

        sweep_stale_transient_files(app_data_dir.path(), &HashSet::from(["interrupted".to_string()]));

        assert!(interrupted.join(SYS_ONLY_FILENAME).exists());
        assert!(!stale.exists());
    }
}

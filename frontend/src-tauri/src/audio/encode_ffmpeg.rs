use super::ffmpeg::find_ffmpeg_path;
use super::AudioDevice;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::{
    path::PathBuf,
    process::{Command, Stdio},
};
use tracing::{debug, error};

pub struct AudioInput {
    pub data: Arc<Vec<f32>>,
    pub sample_rate: u32,
    pub channels: u16,
    pub device: Arc<AudioDevice>,
}

pub fn encode_single_audio(
    data: &[u8],
    sample_rate: u32,
    channels: u16,
    output_path: &PathBuf,
) -> anyhow::Result<()> {
    debug!("Starting FFmpeg process for {} bytes of audio data", data.len());

    if data.is_empty() {
        return Err(anyhow::anyhow!("No audio data provided for encoding"));
    }

    let ffmpeg_path = find_ffmpeg_path().ok_or_else(|| {
        anyhow::anyhow!("FFmpeg not found. Please install FFmpeg to save recordings.")
    })?;

    debug!("Using FFmpeg at: {:?}", ffmpeg_path);

    let mut command = Command::new(ffmpeg_path);
    command
        .args([
            "-f",
            "f32le",
            "-ar",
            &sample_rate.to_string(),
            "-ac",
            &channels.to_string(),
            "-i",
            "pipe:0",
            "-c:a",
            "aac",
            "-b:a",
            "192k", // Increased from 64k for better audio quality (especially for speech)
            "-profile:a",
            "aac_low", // Use AAC-LC profile for better compatibility
            "-movflags",
            "+faststart", // Optimize for web streaming
            "-f",
            "mp4",
            output_path.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    // Hide console window on Windows to prevent CMD popup during recording
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    debug!("FFmpeg command: {:?}", command);

    #[allow(clippy::zombie_processes)]
    let mut ffmpeg = command.spawn().expect("Failed to spawn FFmpeg process");
    debug!("FFmpeg process spawned");
    let mut stdin = ffmpeg.stdin.take().expect("Failed to open stdin");

    stdin.write_all(data)?;

    debug!("Dropping stdin");
    drop(stdin);
    debug!("Waiting for FFmpeg process to exit");
    let output = ffmpeg.wait_with_output().unwrap();
    let status = output.status;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    debug!("FFmpeg process exited with status: {}", status);
    debug!("FFmpeg stdout: {}", stdout);
    debug!("FFmpeg stderr: {}", stderr);

    if !status.success() {
        error!("FFmpeg process failed with status: {}", status);
        error!("FFmpeg stderr: {}", stderr);
        return Err(anyhow::anyhow!(
            "FFmpeg process failed with status: {}",
            status
        ));
    }

    Ok(())
}

/// Merge multiple audio files into one, in order, using FFmpeg's concat demuxer
/// with the copy codec (no re-encoding). Used both to finalize a recording from
/// its checkpoints and to recover audio after a crash.
pub async fn merge_audio_files(inputs: &[PathBuf], output: &Path) -> anyhow::Result<()> {
    if inputs.is_empty() {
        return Err(anyhow::anyhow!("No input files to merge"));
    }

    for path in inputs {
        if !path.exists() {
            return Err(anyhow::anyhow!("Input file missing: {}", path.display()));
        }
    }

    let list_file_name = format!(
        ".{}_concat_list.txt",
        output
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("merge")
    );
    let list_file = output
        .parent()
        .map(|p| p.join(&list_file_name))
        .unwrap_or_else(|| PathBuf::from(&list_file_name));

    let mut list_content = String::new();
    for path in inputs {
        // Use absolute path for FFmpeg (required for safe mode)
        let abs_path = path.canonicalize()?;
        list_content.push_str(&format!("file '{}'\n", abs_path.display()));
    }
    std::fs::write(&list_file, &list_content)?;

    let ffmpeg_path = find_ffmpeg_path().ok_or_else(|| {
        anyhow::anyhow!("FFmpeg not found. Please install FFmpeg to finalize recordings.")
    })?;
    debug!("Using FFmpeg at: {:?}", ffmpeg_path);

    let mut command = Command::new(ffmpeg_path);
    command.args(&[
        "-f", "concat",          // Use concat demuxer
        "-safe", "0",            // Allow absolute paths
        "-i", list_file.to_str().unwrap(),
        "-c", "copy",            // Copy codec - no re-encoding!
        "-y",                    // Overwrite output file
        output.to_str().unwrap(),
    ]);

    // Hide console window on Windows to prevent CMD popup during finalization
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let ffmpeg_output = command.output()?;
    let _ = std::fs::remove_file(&list_file);

    if !ffmpeg_output.status.success() {
        let stderr = String::from_utf8_lossy(&ffmpeg_output.stderr);
        error!("FFmpeg merge failed: {}", stderr);
        return Err(anyhow::anyhow!("FFmpeg concat failed: {}", stderr));
    }

    if !output.exists() {
        return Err(anyhow::anyhow!(
            "Merged audio file was not created: {}",
            output.display()
        ));
    }

    debug!(
        "Successfully merged {} files -> {}",
        inputs.len(),
        output.display()
    );

    Ok(())
}

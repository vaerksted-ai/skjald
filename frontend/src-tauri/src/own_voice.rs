//! Teaching Skjald the owner's own voice (onboarding, Settings > Privacy > Voices).
//!
//! The person reads a short prompt; the microphone is captured here, in Rust, for a fixed time (the
//! webview's own microphone permission is a second prompt we do not want), and the core turns the take
//! into the voice print of the fixed "Me" speaker. Nothing is kept but the print.

use crate::state::AppState;
use crate::summary::env::TauriHost;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Runtime, State};

const TARGET_RATE: u32 = 16_000;

/// Linear resample of mono samples to 16 kHz. Good enough for a voice embedding.
fn to_16k(mono: &[f32], rate: u32) -> Vec<f32> {
    if rate == TARGET_RATE || mono.is_empty() {
        return mono.to_vec();
    }
    let ratio = rate as f64 / TARGET_RATE as f64;
    let n = (mono.len() as f64 / ratio) as usize;
    (0..n)
        .map(|i| {
            let pos = i as f64 * ratio;
            let a = pos.floor() as usize;
            let b = (a + 1).min(mono.len() - 1);
            let frac = (pos - a as f64) as f32;
            mono[a] * (1.0 - frac) + mono[b] * frac
        })
        .collect()
}

/// Records the default microphone for `seconds`, as 16 kHz mono.
fn record_mic(seconds: u64) -> Result<Vec<f32>, String> {
    let host = cpal::default_host();
    let device = host.default_input_device().ok_or("No microphone was found.")?;
    let config = device.default_input_config().map_err(|e| format!("The microphone could not be opened: {e}"))?;
    let channels = config.channels() as usize;
    let rate = config.sample_rate().0;
    let format = config.sample_format();
    let mono: Arc<Mutex<Vec<f32>>> = Arc::new(Mutex::new(Vec::with_capacity(rate as usize * seconds as usize)));
    let sink = mono.clone();
    let err = |e| log::warn!("Own-voice capture error: {e}");
    let stream_config: cpal::StreamConfig = config.into();

    let stream = match format {
        SampleFormat::F32 => device.build_input_stream(
            &stream_config,
            move |data: &[f32], _| {
                if let Ok(mut out) = sink.lock() {
                    out.extend(data.chunks(channels).map(|f| f.iter().sum::<f32>() / channels as f32));
                }
            },
            err,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &stream_config,
            move |data: &[i16], _| {
                if let Ok(mut out) = sink.lock() {
                    out.extend(data.chunks(channels).map(|f| f.iter().map(|s| *s as f32 / 32768.0).sum::<f32>() / channels as f32));
                }
            },
            err,
            None,
        ),
        other => return Err(format!("This microphone uses an unsupported format ({other:?}).")),
    }
    .map_err(|e| format!("The microphone could not be opened: {e}. Check that Skjald is allowed to use it."))?;
    stream.play().map_err(|e| format!("The microphone could not be started: {e}"))?;
    std::thread::sleep(std::time::Duration::from_secs(seconds));
    drop(stream);
    let captured = mono.lock().map_err(|_| "The recording failed.".to_string())?.clone();
    Ok(to_16k(&captured, rate))
}

/// Whether the owner has taught Skjald their voice.
#[tauri::command]
pub async fn own_voice_status(state: State<'_, AppState>) -> Result<bool, String> {
    skjald_core::engines::voiceprint::own_voice_known(state.db_manager.pool()).await.map_err(|e| e.to_string())
}

/// Records the microphone for `seconds` (6 to 30) and saves the take as the owner's voice print.
#[tauri::command]
pub async fn own_voice_record<R: Runtime>(app: AppHandle<R>, state: State<'_, AppState>, seconds: u64) -> Result<(), String> {
    let seconds = seconds.clamp(6, 30);
    let samples = tokio::task::spawn_blocking(move || record_mic(seconds)).await.map_err(|e| format!("The recording failed: {e}"))??;
    let host = TauriHost { app };
    skjald_core::engines::voiceprint::enroll_own_voice(&host, state.db_manager.pool(), samples)
        .await
        .map_err(|e| e.to_string())
}

/// Removes the owner's voice print (and what meetings added to it).
#[tauri::command]
pub async fn own_voice_forget(state: State<'_, AppState>) -> Result<(), String> {
    skjald_core::engines::voiceprint::forget_own_voice(state.db_manager.pool()).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::to_16k;

    #[test]
    fn resamples_to_a_third_of_the_length_from_48k() {
        let out = to_16k(&vec![0.5; 48_000], 48_000);
        assert!((out.len() as i64 - 16_000).abs() <= 1);
        assert!(out.iter().all(|s| (*s - 0.5).abs() < 1e-6));
    }
}

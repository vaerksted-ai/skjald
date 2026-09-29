// iOS audio encoding via AVAssetWriter (through the `cidre` bindings).
//
// iOS forbids spawning subprocesses, so unlike encode_ffmpeg.rs this cannot shell out
// to ffmpeg. Instead it mirrors the same interface (raw f32 PCM bytes in, a file on
// disk out) using AVFoundation's native in-process muxer.
//
// `encode_single_audio` builds one CMSampleBuffer covering an entire checkpoint's PCM
// and appends it in a single AVAssetWriter session, matching encode_ffmpeg's
// one-shot-per-checkpoint model.
//
// `merge_audio_files` replaces ffmpeg's `-f concat -c copy`: it re-uses a single
// AVAssetWriter/AVAssetWriterInput across all input files, reading each with
// `outputSettings: nil` (AVFoundation's documented passthrough mode - hand back
// compressed samples unmodified, no decode/re-encode) and writing with
// `outputSettings: nil` too, so audio never gets re-encoded across the merge.
// Each file's samples are re-timed with `set_output_pts` so the merged timeline is
// contiguous instead of every checkpoint restarting at pts=0.

use anyhow::{anyhow, Result};
use cidre::{arc, av, blocks, cat, cm, dispatch, ns};
use log::debug;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Block on a `load_tracks_with_media_type`-style completion callback without going
/// through Rust `async`/`.await`. AVFoundation's ObjC objects are `Send` but not `Sync`
/// (see cidre's `unsafe impl Send for ns::Id`), and an `async fn` that awaits across a
/// suspension point holding a `&T` of one of these needs `T: Sync` too - which fails.
/// Since the callback may fire on an arbitrary GCD thread, hand the *owned* (Send) result
/// across via a Mutex + semaphore instead, so this whole function is plain synchronous
/// code with no suspension points for the compiler to worry about.
fn load_first_audio_track(asset: &av::UrlAsset, path: &Path) -> Result<arc::R<av::asset::Track>> {
    let result: Arc<Mutex<Option<std::result::Result<arc::R<av::asset::Track>, String>>>> =
        Arc::new(Mutex::new(None));
    let sema = dispatch::Semaphore::new(0);

    let result_for_block = result.clone();
    let sema_for_block = sema.clone();
    let mut block = blocks::ResultCh::<ns::Array<av::asset::Track>>::new2(move |tracks, error| {
        let outcome = match (tracks, error) {
            (Some(tracks), _) => tracks.get(0).map_err(|e| e.to_string()),
            (None, Some(err)) => Err(err.to_string()),
            (None, None) => Err("load_tracks_with_media_type returned nothing".to_string()),
        };
        *result_for_block.lock().unwrap() = Some(outcome);
        sema_for_block.signal();
    });

    asset.load_tracks_with_media_type_ch(av::MediaType::audio(), &mut block);
    sema.wait_forever();

    let outcome = result.lock().unwrap().take();
    outcome
        .ok_or_else(|| anyhow!("load_tracks_with_media_type callback never ran for {}", path.display()))?
        .map_err(|e| anyhow!("Failed to load audio tracks for {}: {}", path.display(), e))
}

fn aac_settings(channels: u16) -> arc::R<ns::Dictionary<ns::String, ns::Id>> {
    ns::Dictionary::with_keys_values(
        &[
            av::audio::all_formats_keys::id(),
            av::audio::all_formats_keys::number_of_channels(),
            av::audio::settings::encoder_propery_keys::bit_rate(),
        ],
        &[
            cat::AudioFormat::MPEG4_AAC.as_ref(),
            ns::Number::with_i32(channels as i32).as_ref(),
            // Match the ffmpeg backend's bitrate (encode_ffmpeg.rs) for parity across platforms.
            ns::Number::with_i32(192_000).as_ref(),
        ],
    )
}

fn url_for_path(path: &Path) -> Result<arc::R<ns::Url>> {
    let cf_url = cidre::cf::Url::with_path(path, false)
        .ok_or_else(|| anyhow!("Failed to build URL for path: {}", path.display()))?;
    Ok(cf_url.as_ns().retained())
}

/// Wait (briefly) until an AVAssetWriterInput can accept more data.
fn wait_until_ready(input: &av::AssetWriterInput) -> Result<()> {
    for _ in 0..2000 {
        if input.is_ready_for_more_media_data() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    Err(anyhow!("Timed out waiting for AVAssetWriterInput to become ready"))
}

pub fn encode_single_audio(
    data: &[u8],
    sample_rate: u32,
    channels: u16,
    output_path: &PathBuf,
) -> Result<()> {
    debug!("Starting native AVAssetWriter encode for {} bytes of audio data", data.len());

    if data.is_empty() {
        return Err(anyhow!("No audio data provided for encoding"));
    }

    if output_path.exists() {
        std::fs::remove_file(output_path)?;
    }

    let bytes_per_frame = channels as usize * std::mem::size_of::<f32>();
    if data.len() % bytes_per_frame != 0 {
        return Err(anyhow!(
            "Audio data length {} is not a multiple of the frame size {}",
            data.len(),
            bytes_per_frame
        ));
    }
    let num_samples = data.len() / bytes_per_frame;

    let asbd = cat::audio::StreamBasicDesc::common_f32(sample_rate as f64, channels as u32, true);
    let source_format = cm::AudioFormatDesc::with_asbd(&asbd)
        .map_err(|e| anyhow!("Failed to build source format description: {:?}", e))?;

    let mut block = cm::BlockBuf::with_mem_block(data.len(), None)
        .map_err(|e| anyhow!("Failed to allocate audio block buffer: {:?}", e))?;
    block
        .as_mut_slice()
        .map_err(|e| anyhow!("Failed to get mutable slice of block buffer: {:?}", e))?
        .copy_from_slice(data);

    let timing = cm::SampleTimingInfo {
        duration: cm::Time::new(1, sample_rate as i32),
        pts: cm::Time::zero(),
        dts: cm::Time::invalid(),
    };
    let sample_size = bytes_per_frame;

    let mut sample_buf_out: Option<arc::R<cm::SampleBuf>> = None;
    unsafe {
        cm::SampleBuf::create_in(
            None,
            Some(&block),
            true,
            None,
            std::ptr::null(),
            Some(&source_format),
            num_samples as cm::ItemCount,
            1,
            &timing as *const _,
            1,
            &sample_size as *const usize,
            &mut sample_buf_out,
        )
    }
    .map_err(|e| anyhow!("Failed to create sample buffer: {:?}", e))?;
    let sample_buf = sample_buf_out.ok_or_else(|| anyhow!("Sample buffer creation returned no buffer"))?;

    let dst = url_for_path(output_path)?;
    let mut writer = av::AssetWriter::with_url_and_file_type(&dst, av::FileType::mp4())
        .map_err(|e| anyhow!("Failed to create AVAssetWriter: {}", e))?;

    let settings = aac_settings(channels);
    let mut input = av::AssetWriterInput::with_media_type_output_settings_source_format_hint(
        av::MediaType::audio(),
        Some(settings.as_ref()),
        Some(&source_format),
    )
    .map_err(|e| anyhow!("Failed to create AVAssetWriterInput: {}", e))?;

    writer
        .add_input(&input)
        .map_err(|e| anyhow!("Failed to add writer input: {}", e))?;

    if !writer.start_writing() {
        return Err(anyhow!(
            "AVAssetWriter failed to start writing: {:?}",
            writer.error()
        ));
    }
    writer.start_session_at_src_time(cm::Time::zero());

    wait_until_ready(&input)?;
    input
        .append_sample_buf(&sample_buf)
        .map_err(|e| anyhow!("Failed to append sample buffer: {}", e))?;
    input.mark_as_finished();

    writer.finish_writing();

    match writer.status() {
        av::AssetWriterStatus::Completed => {
            debug!("AVAssetWriter finished: {}", output_path.display());
            Ok(())
        }
        other => Err(anyhow!(
            "AVAssetWriter finished with unexpected status {:?}: {:?}",
            other,
            writer.error()
        )),
    }
}

/// Open an asset's first audio track for passthrough (compressed, no decode) reading.
fn passthrough_reader(
    path: &Path,
) -> Result<(arc::R<av::AssetReader>, arc::R<av::AssetReaderTrackOutput>, arc::R<av::UrlAsset>)> {
    let url = url_for_path(path)?;
    let asset = av::UrlAsset::with_url(&url, None)
        .ok_or_else(|| anyhow!("Failed to open asset: {}", path.display()))?;

    let mut reader = av::AssetReader::with_asset(&asset)
        .map_err(|e| anyhow!("Failed to create AVAssetReader for {}: {}", path.display(), e))?;

    let track = load_first_audio_track(&asset, path)?;

    // `None` output settings == passthrough: AVFoundation hands back the original
    // (compressed) samples unmodified instead of decoding them.
    let mut track_output = av::AssetReaderTrackOutput::with_track(&track, None)
        .map_err(|e| anyhow!("Failed to create track output for {}: {}", path.display(), e))?;
    track_output.set_always_copies_sample_data(false);

    reader
        .add_output(&track_output)
        .map_err(|e| anyhow!("Failed to add reader output for {}: {}", path.display(), e))?;

    Ok((reader, track_output, asset))
}

/// Merge multiple audio files into one, in order, without re-encoding - the native
/// (AVAssetWriter) equivalent of ffmpeg's `-f concat -c copy`.
pub async fn merge_audio_files(inputs: &[PathBuf], output: &Path) -> Result<()> {
    if inputs.is_empty() {
        return Err(anyhow!("No input files to merge"));
    }
    for path in inputs {
        if !path.exists() {
            return Err(anyhow!("Input file missing: {}", path.display()));
        }
    }

    if output.exists() {
        std::fs::remove_file(output)?;
    }

    // First file determines the writer's source format hint (all checkpoints share
    // the same AAC settings since they all came from encode_single_audio above).
    let (mut first_reader, mut first_output, first_asset) = passthrough_reader(&inputs[0])?;
    first_reader
        .start_reading()
        .map_err(|e| anyhow!("Failed to start reading {}: {}", inputs[0].display(), e))?;
    let first_buf = first_output
        .next_sample_buf()
        .map_err(|e| anyhow!("Failed to read first sample buffer: {}", e))?
        .ok_or_else(|| anyhow!("{} contains no audio samples", inputs[0].display()))?;
    let format_hint = first_buf
        .format_desc()
        .ok_or_else(|| anyhow!("First sample buffer has no format description"))?
        .retained();

    let dst = url_for_path(output)?;
    let mut writer = av::AssetWriter::with_url_and_file_type(&dst, av::FileType::mp4())
        .map_err(|e| anyhow!("Failed to create AVAssetWriter: {}", e))?;

    let mut input = av::AssetWriterInput::with_media_type_output_settings_source_format_hint(
        av::MediaType::audio(),
        None, // passthrough on write too - no re-encoding across the merge
        Some(&format_hint),
    )
    .map_err(|e| anyhow!("Failed to create AVAssetWriterInput: {}", e))?;

    writer
        .add_input(&input)
        .map_err(|e| anyhow!("Failed to add writer input: {}", e))?;

    if !writer.start_writing() {
        return Err(anyhow!(
            "AVAssetWriter failed to start writing: {:?}",
            writer.error()
        ));
    }
    writer.start_session_at_src_time(cm::Time::zero());

    let mut cumulative = cm::Time::zero();
    let mut first = true;

    for path in inputs {
        let (mut reader, mut track_output, asset) = if first {
            (first_reader.clone(), first_output.clone(), None)
        } else {
            let (r, o, a) = passthrough_reader(path)?;
            (r, o, Some(a))
        };

        if !first {
            reader
                .start_reading()
                .map_err(|e| anyhow!("Failed to start reading {}: {}", path.display(), e))?;
        }

        let mut next_buf = if first {
            Some(first_buf.clone())
        } else {
            track_output
                .next_sample_buf()
                .map_err(|e| anyhow!("Failed to read sample buffer from {}: {}", path.display(), e))?
        };

        while let Some(buf) = next_buf {
            let output_pts = cumulative.add(buf.pts());
            buf.set_output_pts(output_pts);

            wait_until_ready(&input)?;
            input
                .append_sample_buf(&buf)
                .map_err(|e| anyhow!("Failed to append sample buffer from {}: {}", path.display(), e))?;

            next_buf = track_output
                .next_sample_buf()
                .map_err(|e| anyhow!("Failed to read sample buffer from {}: {}", path.display(), e))?;
        }

        reader.cancel_reading();

        let file_duration = if let Some(asset) = asset {
            asset.duration()
        } else {
            first_asset.duration()
        };
        cumulative = cumulative.add(file_duration);
        first = false;
    }

    input.mark_as_finished();
    writer.finish_writing();

    match writer.status() {
        av::AssetWriterStatus::Completed => {
            debug!(
                "Successfully merged {} files -> {}",
                inputs.len(),
                output.display()
            );
            Ok(())
        }
        other => Err(anyhow!(
            "AVAssetWriter finished with unexpected status {:?}: {:?}",
            other,
            writer.error()
        )),
    }
}

/// Link shims for two symbols cidre (rev a9587fa) references but the iOS SDK does not
/// export: `AVVideoEncoderSpecificationKey` is macOS-only, and
/// `kCAMediaTimingFunctionEaseInOut` does not exist anywhere (QuartzCore's constant is
/// `...EaseInEaseOut`). Neither is reachable from this app - they sit in cidre object
/// files that are pulled into the link for the AVFoundation bindings encode_ios.rs does
/// use - but without a definition the final Xcode link fails with undefined symbols.
/// These placeholders satisfy the linker; nothing reads them. Drop them once cidre is
/// bumped past the fix.
#[allow(non_upper_case_globals)]
mod link_shims {
    #[no_mangle]
    #[used]
    pub static AVVideoEncoderSpecificationKey: usize = 0;
    #[no_mangle]
    #[used]
    pub static kCAMediaTimingFunctionEaseInOut: usize = 0;
}

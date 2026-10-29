#[path = "build/ffmpeg.rs"]
mod ffmpeg;
#[path = "build/onnxruntime.rs"]
mod onnxruntime;

fn main() {
    // GPU Acceleration Detection and Build Guidance
    detect_and_report_gpu_capabilities();

    // NOTE: this must key off CARGO_CFG_TARGET_OS, not `cfg!(target_os = ...)`. A build
    // script is compiled for the *host*, so `#[cfg(target_os = "macos")]` is true whenever
    // the build machine is a Mac - including when cross-compiling to iOS, which would then
    // link Cocoa, a framework that does not exist on iOS.
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    match target_os.as_str() {
        "macos" => {
            println!("cargo:rustc-link-lib=framework=AVFoundation");
            println!("cargo:rustc-link-lib=framework=Cocoa");
            println!("cargo:rustc-link-lib=framework=Foundation");

            // Let the enhanced_macos crate handle its own Swift compilation
            // The swift-rs crate build will be handled in the enhanced_macos crate's build.rs
        }
        "ios" => {
            // Cocoa is AppKit-only; iOS has UIKit instead and does not ship Cocoa at all.
            println!("cargo:rustc-link-lib=framework=AVFoundation");
            println!("cargo:rustc-link-lib=framework=Foundation");
        }
        _ => {}
    }

    // Download and bundle the FFmpeg sidecar at build-time. Skipped on iOS: the sandbox
    // forbids spawning subprocesses, so a bundled ffmpeg executable is unusable there and
    // the download would fetch a macOS binary that can never run on the target anyway.
    if target_os != "ios" {
        forward_calendar_keys();
        ffmpeg::ensure_ffmpeg_binary();
    } else {
        println!("cargo:warning=⏭️  iOS target: skipping FFmpeg sidecar (no subprocess support)");
    }
    onnxruntime::ensure_onnxruntime_runtime();

    tauri_build::build()
}

/// Detects GPU acceleration capabilities and provides build guidance
fn detect_and_report_gpu_capabilities() {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    println!("cargo:warning=🚀 Building Skjald for: {}", target_os);

    match target_os.as_str() {
        "macos" => {
            println!("cargo:warning=✅ macOS: Metal GPU acceleration ENABLED by default");
            #[cfg(feature = "coreml")]
            println!("cargo:warning=✅ CoreML acceleration ENABLED");
        }
        "ios" => {
            println!("cargo:warning=✅ iOS: Metal + CoreML acceleration ENABLED by default");
        }
        "windows" => {
            if cfg!(feature = "cuda") {
                println!("cargo:warning=✅ Windows: CUDA GPU acceleration ENABLED");
            } else if cfg!(feature = "vulkan") {
                println!("cargo:warning=✅ Windows: Vulkan GPU acceleration ENABLED");
            } else if cfg!(feature = "openblas") {
                println!("cargo:warning=✅ Windows: OpenBLAS CPU optimization ENABLED");
            } else {
                println!("cargo:warning=⚠️  Windows: Using CPU-only mode (no GPU or BLAS acceleration)");
                println!("cargo:warning=💡 For NVIDIA GPU: cargo build --release --features cuda");
                println!("cargo:warning=💡 For AMD/Intel GPU: cargo build --release --features vulkan");
                println!("cargo:warning=💡 For CPU optimization: cargo build --release --features openblas");

                // Try to detect NVIDIA GPU
                if which::which("nvidia-smi").is_ok() {
                    println!("cargo:warning=🎯 NVIDIA GPU detected! Consider rebuilding with --features cuda");
                }
            }
        }
        "linux" => {
            if cfg!(feature = "cuda") {
                println!("cargo:warning=✅ Linux: CUDA GPU acceleration ENABLED");
            } else if cfg!(feature = "vulkan") {
                println!("cargo:warning=✅ Linux: Vulkan GPU acceleration ENABLED");
            } else if cfg!(feature = "hipblas") {
                println!("cargo:warning=✅ Linux: AMD ROCm (HIP) acceleration ENABLED");
            } else if cfg!(feature = "openblas") {
                println!("cargo:warning=✅ Linux: OpenBLAS CPU optimization ENABLED");
            } else {
                println!("cargo:warning=⚠️  Linux: Using CPU-only mode (no GPU or BLAS acceleration)");
                println!("cargo:warning=💡 For NVIDIA GPU: cargo build --release --features cuda");
                println!("cargo:warning=💡 For AMD GPU: cargo build --release --features hipblas");
                println!("cargo:warning=💡 For other GPUs: cargo build --release --features vulkan");
                println!("cargo:warning=💡 For CPU optimization: cargo build --release --features openblas");

                // Try to detect NVIDIA GPU
                if which::which("nvidia-smi").is_ok() {
                    println!("cargo:warning=🎯 NVIDIA GPU detected! Consider rebuilding with --features cuda");
                }

                // Try to detect AMD GPU
                if which::which("rocm-smi").is_ok() {
                    println!("cargo:warning=🎯 AMD GPU detected! Consider rebuilding with --features hipblas");
                }
            }
        }
        _ => {
            println!("cargo:warning=ℹ️  Unknown platform: {}", target_os);
        }
    }

    // Performance guidance
    if !cfg!(feature = "cuda") && !cfg!(feature = "vulkan") && !cfg!(feature = "hipblas") && !cfg!(feature = "openblas") && target_os != "macos" && target_os != "ios" {
        println!("cargo:warning=📊 Performance: CPU-only builds are significantly slower than GPU/BLAS builds");
        println!("cargo:warning=📚 See README.md for GPU/BLAS setup instructions");
    }
}

/// Names of the calendar sign-in keys the desktop app compiles in (see src/calendar/credentials.rs).
const CALENDAR_KEYS: [&str; 3] = [
    "SKJALD_GOOGLE_CLIENT_ID",
    "SKJALD_GOOGLE_CLIENT_SECRET",
    "SKJALD_MICROSOFT_CLIENT_ID",
];

/// Where a hand-made build keeps the calendar keys: `KEY=value` lines, gitignored.
const CALENDAR_KEYS_FILE: &str = "desktop-secrets.env";

/// Bakes the calendar sign-in keys into the app so a build opened from Finder or the Start menu
/// has them. Each key comes from the build environment (CI secrets), else from
/// `desktop-secrets.env`. Only whether a key is present is printed, never its value. Skipped on
/// iOS, which has its own `ios-secrets.env` path.
fn forward_calendar_keys() {
    let from_file = std::fs::read_to_string(CALENDAR_KEYS_FILE).unwrap_or_default();
    let file_values: std::collections::HashMap<&str, &str> = from_file
        .lines()
        .filter_map(|line| line.trim().strip_prefix("export ").or(Some(line.trim())))
        .filter(|line| !line.starts_with('#'))
        .filter_map(|line| line.split_once('='))
        .map(|(k, v)| (k.trim(), v.trim().trim_matches(|c: char| c == '"' || c == '\'')))
        .collect();

    for key in CALENDAR_KEYS {
        println!("cargo:rerun-if-env-changed={key}");
        let value = std::env::var(key)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .or_else(|| file_values.get(key).filter(|v| !v.is_empty()).map(|v| v.to_string()));
        match value {
            Some(value) => {
                println!("cargo:rustc-env={key}={value}");
                println!("cargo:warning=🔑 calendar keys: {key} is set");
            }
            None => println!("cargo:warning=⚠️  calendar keys: {key} is NOT set (calendar sign-in will fail unless it is in the environment at run time)"),
        }
    }
    // Only when the file exists: cargo treats a missing rerun-if-changed path as always stale.
    // After creating or editing the file, run `touch build.rs` so the next build picks it up.
    if std::path::Path::new(CALENDAR_KEYS_FILE).exists() {
        println!("cargo:rerun-if-changed={CALENDAR_KEYS_FILE}");
    }
}

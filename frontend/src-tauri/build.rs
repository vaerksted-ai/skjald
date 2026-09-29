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

    link_vulkan_sdk(&target_os);

    // Download and bundle the FFmpeg sidecar at build-time. Skipped on iOS: the sandbox
    // forbids spawning subprocesses, so a bundled ffmpeg executable is unusable there and
    // the download would fetch a macOS binary that can never run on the target anyway.
    if target_os != "ios" {
        ffmpeg::ensure_ffmpeg_binary();
    } else {
        println!("cargo:warning=⏭️  iOS target: skipping FFmpeg sidecar (no subprocess support)");
    }
    onnxruntime::ensure_onnxruntime_runtime();

    tauri_build::build()
}

/// Adds the Vulkan SDK's import-library directory to the link search path on Windows.
///
/// transcribe-cpp-sys (Whisper) links `vulkan-1` by name only and leaves finding it to the
/// consumer; whisper-rs used to add this search path itself. On Linux the loader lives on the
/// system library path, so nothing is needed there.
fn link_vulkan_sdk(target_os: &str) {
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");
    if target_os != "windows" || std::env::var_os("CARGO_FEATURE_VULKAN").is_none() {
        return;
    }
    match std::env::var_os("VULKAN_SDK") {
        Some(sdk) => {
            let lib_dir = std::path::Path::new(&sdk).join("Lib");
            println!("cargo:rustc-link-search=native={}", lib_dir.display());
        }
        None => println!(
            "cargo:warning=⚠️  VULKAN_SDK is not set; linking vulkan-1.lib will fail. Install the Vulkan SDK or set VULKAN_SDK."
        ),
    }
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

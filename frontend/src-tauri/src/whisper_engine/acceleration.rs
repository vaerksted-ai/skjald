use crate::audio::GpuType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhisperCompiledBackend {
    Metal,
    Cuda,
    Vulkan,
    HipBlas,
    Cpu,
}

impl WhisperCompiledBackend {
    pub fn current() -> Self {
        if cfg!(feature = "cuda") {
            Self::Cuda
        } else if cfg!(feature = "vulkan") {
            Self::Vulkan
        } else if cfg!(feature = "hipblas") {
            Self::HipBlas
        } else if cfg!(target_os = "macos") || cfg!(target_os = "ios") || cfg!(feature = "metal") {
            Self::Metal
        } else {
            Self::Cpu
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Metal => "Metal",
            Self::Cuda => "Cuda",
            Self::Vulkan => "Vulkan",
            Self::HipBlas => "HipBlas",
            Self::Cpu => "Cpu",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WhisperContextAcceleration {
    pub compiled_backend: WhisperCompiledBackend,
    pub runtime_detected_gpu: GpuType,
    pub use_gpu: bool,
}

impl WhisperContextAcceleration {
    pub fn status_label(self) -> &'static str {
        match self.compiled_backend {
            WhisperCompiledBackend::Metal => "Metal GPU acceleration",
            WhisperCompiledBackend::Cuda => "CUDA GPU acceleration",
            WhisperCompiledBackend::Vulkan => "Vulkan GPU acceleration",
            WhisperCompiledBackend::HipBlas => "HIP BLAS GPU acceleration",
            WhisperCompiledBackend::Cpu => "CPU processing only",
        }
    }
}

pub fn whisper_context_acceleration_for(
    compiled_backend: WhisperCompiledBackend,
    runtime_detected_gpu: GpuType,
) -> WhisperContextAcceleration {
    // Flash attention and the exact device are chosen by transcribe.cpp's own
    // per-backend policy, so the compiled backend alone decides GPU use.
    WhisperContextAcceleration {
        compiled_backend,
        runtime_detected_gpu,
        use_gpu: !matches!(compiled_backend, WhisperCompiledBackend::Cpu),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acceleration_gpu_backends_keep_gpu_regardless_of_runtime_detection() {
        for backend in [
            WhisperCompiledBackend::Metal,
            WhisperCompiledBackend::Cuda,
            WhisperCompiledBackend::Vulkan,
            WhisperCompiledBackend::HipBlas,
        ] {
            let params = whisper_context_acceleration_for(backend, GpuType::None);
            assert_eq!(params.compiled_backend, backend);
            assert!(params.use_gpu);
        }
    }

    #[test]
    fn acceleration_vulkan_backend_reports_runtime_gpu() {
        let params = whisper_context_acceleration_for(WhisperCompiledBackend::Vulkan, GpuType::Cuda);
        assert_eq!(params.runtime_detected_gpu, GpuType::Cuda);
        assert!(params.use_gpu);
    }

    #[test]
    fn acceleration_cpu_backend_disables_gpu() {
        for runtime_gpu in [GpuType::None, GpuType::Cuda, GpuType::Vulkan] {
            let params = whisper_context_acceleration_for(WhisperCompiledBackend::Cpu, runtime_gpu);
            assert!(!params.use_gpu);
        }
    }
}

# Injected after project() into CMake builds that forward CMAKE_* env vars (llama-helper).
# transcribe-cpp-sys (Whisper) does not; the workflows pass -DGGML_NATIVE=OFF to it via
# TRANSCRIBE_CMAKE_ARGS instead.
# Avoid specializing native code for the CI runner; the x64 baseline retains AVX2.
set(GGML_NATIVE OFF CACHE BOOL "Build without host CPU specialization" FORCE)

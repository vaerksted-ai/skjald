@echo off
REM Skjald GPU-Accelerated Build Script for Windows
REM Automatically detects and builds with optimal GPU features
REM Based on the existing build.bat with GPU detection enhancements

REM Exit on error
setlocal enabledelayedexpansion

REM Check if help is requested
if "%~1" == "help" (
    call :_print_help
    exit /b 0
) else if "%~1" == "--help" (
    call :_print_help
    exit /b 0
) else if "%~1" == "-h" (
    call :_print_help
    exit /b 0
) else if "%~1" == "/?" (
    call :_print_help
    exit /b 0
)

echo.
echo ========================================
echo   Skjald GPU-Accelerated Build
echo ========================================
echo.

echo.

REM Kill any existing processes on port 3118
echo 🧹 Checking for existing processes on port 3118...
for /f "tokens=5" %%a in ('netstat -aon ^| findstr :3118 2^>nul') do (
    echo    Killing process %%a on port 3118
    taskkill /PID %%a /F >nul 2>&1
)

REM Set libclang path for the bindgen-based native crates (llama-cpp-sys-2)
set "LIBCLANG_PATH=C:\Program Files\LLVM\bin"

REM Try to find and setup Visual Studio environment
REM
REM Discovery is delegated to vswhere.exe, which ships with every VS 2017+ install at a
REM fixed location, and then to vcvars64.bat, which sets LIB/INCLUDE/PATH for whatever
REM MSVC toolset and Windows SDK that install actually has. Do NOT hardcode toolset or
REM SDK versions here - an earlier revision of this script called vcvars64.bat and then
REM overwrote its work with pinned 14.44.35207 / 10.0.22621.0 paths, which silently
REM breaks whenever VS or the SDK updates.
echo 🔧 Setting up Visual Studio environment...

set "VSWHERE=%ProgramFiles(x86)%\Microsoft Visual Studio\Installer\vswhere.exe"
if not exist "%VSWHERE%" set "VSWHERE=%ProgramFiles%\Microsoft Visual Studio\Installer\vswhere.exe"

set "VCVARS="
if exist "%VSWHERE%" (
    REM -products * is required: the default product filter excludes Build Tools.
    for /f "usebackq tokens=*" %%i in (`"%VSWHERE%" -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2^>nul`) do (
        if exist "%%i\VC\Auxiliary\Build\vcvars64.bat" set "VCVARS=%%i\VC\Auxiliary\Build\vcvars64.bat"
    )
)

if not defined VCVARS (
    REM Fallback for a machine with no vswhere: scan the conventional install locations.
    REM VS 2022 installs under %ProgramFiles% by default; only Build Tools and older
    REM releases commonly land in %ProgramFiles(x86)%. Both are checked for each edition.
    for %%r in (2022 2019) do (
        for %%e in (BuildTools Community Professional Enterprise) do (
            for %%p in ("%ProgramFiles%" "%ProgramFiles(x86)%") do (
                if not defined VCVARS (
                    if exist "%%~p\Microsoft Visual Studio\%%r\%%e\VC\Auxiliary\Build\vcvars64.bat" (
                        set "VCVARS=%%~p\Microsoft Visual Studio\%%r\%%e\VC\Auxiliary\Build\vcvars64.bat"
                    )
                )
            )
        )
    )
)

if not defined VCVARS (
    echo    ❌ Error: Visual Studio C++ build tools not found
    echo.
    echo    Install "Visual Studio 2022 Build Tools" with the "Desktop development
    echo    with C++" workload, which provides the MSVC toolset and Windows SDK
    echo    that the native crates (transcribe-cpp-sys, llama-cpp-sys-2, ...) need to compile:
    echo      https://visualstudio.microsoft.com/visual-cpp-build-tools/
    exit /b 1
)

echo    Using !VCVARS!
call "!VCVARS!" >nul 2>&1
if errorlevel 1 (
    echo    ❌ Error: vcvars64.bat failed
    exit /b 1
)

REM Export environment variables for the child process
set "RUST_ENV_LIB=%LIB%"
set "RUST_ENV_INCLUDE=%INCLUDE%"

echo.
echo 📦 Building Skjald...
echo.

REM Find package.json location
if exist "package.json" (
    echo    Found package.json in current directory
) else if exist "frontend\package.json" (
    echo    Found package.json in frontend directory
    cd frontend
) else (
    echo    ❌ Error: Could not find package.json
    echo    Make sure you're in the project root or frontend directory
    exit /b 1
)

REM Check if pnpm or npm is available
where pnpm >nul 2>&1
if %errorlevel% equ 0 (
    set "USE_PNPM=1"
) else (
    set "USE_PNPM=0"
)

where npm >nul 2>&1
if %errorlevel% equ 0 (
    set "USE_NPM=1"
) else (
    set "USE_NPM=0"
)

if %USE_PNPM% equ 0 (
    if %USE_NPM% equ 0 (
        echo    ❌ Error: Neither npm nor pnpm found
        exit /b 1
    )
)

REM Detect GPU feature
echo 🔍 Detecting GPU features...
for /f "delims=" %%i in ('node scripts/auto-detect-gpu.js') do set TAURI_GPU_FEATURE=%%i

if defined TAURI_GPU_FEATURE (
    echo ✅ Detected GPU feature: !TAURI_GPU_FEATURE!
) else (
    echo ⚠️ No specific GPU feature detected or forced
)

REM Build llama-helper
echo.
echo 🦙 Building llama-helper sidecar (release)...

set "HELPER_DIR=..\llama-helper"
if not exist "%HELPER_DIR%" (
    echo ❌ Could not find llama-helper directory at %HELPER_DIR%
    exit /b 1
)

set "HELPER_FEATURES="
if defined TAURI_GPU_FEATURE (
    set "HELPER_FEATURES=--features !TAURI_GPU_FEATURE!"
)

echo    Building in %HELPER_DIR% with features: %HELPER_FEATURES%
pushd "%HELPER_DIR%"
call cargo build --release %HELPER_FEATURES%
if errorlevel 1 (
    echo ❌ Failed to build llama-helper
    popd
    exit /b 1
)
popd
echo ✅ llama-helper built successfully

REM Detect target triple
echo.
echo 🎯 Detecting target triple...
for /f "tokens=2" %%i in ('rustc -vV ^| findstr "host:"') do set TARGET_TRIPLE=%%i
echo    Target: !TARGET_TRIPLE!

REM Copy binary
set "BINARIES_DIR=src-tauri\binaries"
if not exist "%BINARIES_DIR%" mkdir "%BINARIES_DIR%"

REM Clean old binaries
del /q "%BINARIES_DIR%\llama-helper*" 2>nul

set "BASE_BINARY=llama-helper.exe"
set "SIDECAR_BINARY=llama-helper-!TARGET_TRIPLE!.exe"
set "SRC_PATH=..\target\release\%BASE_BINARY%"
set "DEST_PATH=%BINARIES_DIR%\%SIDECAR_BINARY%"

if not exist "%SRC_PATH%" (
    REM Fallback check
    set "SRC_PATH=target\release\%BASE_BINARY%"
)

if exist "%SRC_PATH%" (
    copy /Y "%SRC_PATH%" "%DEST_PATH%" >nul
    echo ✅ Copied binary to %DEST_PATH%
) else (
    echo ❌ Binary not found at %SRC_PATH%
    echo ⚠️ Contents of ..\target\release:
    dir "..\target\release"
    exit /b 1
)

REM Build using npm scripts
echo.
echo 📦 Building complete Tauri application...
echo.

if %USE_PNPM% equ 1 (
    call pnpm run tauri:build
) else (
    call npm run tauri:build
)

if errorlevel 1 (
    echo.
    echo ❌ Build failed
    exit /b 1
)

echo.
echo ========================================
echo ✅ Build completed successfully!
echo ========================================
echo.
echo 🎉 Complete Tauri application built with GPU acceleration!
echo.
exit /b 0

:_print_help
echo.
echo ========================================
echo   Skjald GPU Build Script - Help
echo ========================================
echo.
echo USAGE:
echo   build-gpu.bat [OPTION]
echo.
echo OPTIONS:
echo   help      Show this help message
echo   --help    Show this help message
echo   -h        Show this help message
echo   /?        Show this help message
echo.
echo DESCRIPTION:
echo   This script automatically detects your GPU and builds
echo   Skjald with optimal hardware acceleration features:
echo.
echo   - NVIDIA GPU    : Builds with CUDA acceleration
echo   - AMD/Intel GPU : Builds with Vulkan acceleration
echo   - No GPU        : Builds with OpenBLAS CPU optimization
echo.
echo REQUIREMENTS:
echo   - Visual Studio 2022 Build Tools
echo   - Windows SDK 10.0.22621.0 or compatible
echo   - Rust toolchain installed
echo   - LLVM installed at C:\Program Files\LLVM\bin
echo.
echo GPU REQUIREMENTS:
echo   CUDA:   NVIDIA GPU + CUDA Toolkit installed
echo   Vulkan: AMD/Intel GPU + Vulkan SDK installed
echo.
echo MANUAL GPU FEATURES:
echo   If you want to manually specify GPU features:
echo     cd src-tauri
echo     cargo build --release --features cuda
echo     cargo build --release --features vulkan
echo.
echo ========================================
exit /b 0
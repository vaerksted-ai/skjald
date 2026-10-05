#!/usr/bin/env node
/**
 * Auto-detect GPU and run Tauri with appropriate features
 */

const { execSync } = require('child_process');
const path = require('path');
const fs = require('fs');
const os = require('os');

// Get the command (dev or build)
const command = process.argv[2];
if (!command || !['dev', 'build'].includes(command)) {
  console.error('Usage: node tauri-auto.js [dev|build]');
  process.exit(1);
}

// Detect GPU feature
let feature = '';

// Check for environment variable override first
if (process.env.TAURI_GPU_FEATURE) {
  feature = process.env.TAURI_GPU_FEATURE;
  console.log(`🔧 Using forced GPU feature from environment: ${feature}`);
} else {
  try {
    const result = execSync('node scripts/auto-detect-gpu.js', {
      encoding: 'utf8',
      stdio: ['pipe', 'pipe', 'inherit']
    });
    feature = result.trim();
  } catch (err) {
    // If detection fails, continue with no features
  }
}

console.log(''); // Empty line for spacing

// Platform-specific environment variables
const platform = os.platform();
const env = { ...process.env };

if (platform === 'linux' && feature === 'cuda') {
  console.log('🐧 Linux/CUDA detected: Setting CMAKE flags for NVIDIA GPU');
  env.CMAKE_CUDA_ARCHITECTURES = '75';
  env.CMAKE_CUDA_STANDARD = '17';
  env.CMAKE_POSITION_INDEPENDENT_CODE = 'ON';
}

// macOS and Linux: ort and sherpa-onnx must share one ONNX Runtime, or the app aborts when speaker
// separation starts (see stage-desktop-onnx.sh). The script prints `export NAME="value"` lines.
if (platform === 'darwin' || platform === 'linux') {
  try {
    const out = execSync(`bash "${path.join(__dirname, 'stage-desktop-onnx.sh')}"`, {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'inherit'],
    });
    for (const m of out.matchAll(/^export (\w+)="(.*)"$/gm)) env[m[1]] = m[2];
  } catch (err) {
    console.error('⚠️  Could not stage the shared ONNX Runtime; speaker separation may abort at run time.');
  }
}

// Build the tauri command
let tauriCmd = `tauri ${command}`;
if (feature && feature !== 'none') {
  tauriCmd += ` -- --features ${feature}`;
  console.log(`🚀 Running: tauri ${command} with features: ${feature}`);
} else {
  console.log(`🚀 Running: tauri ${command} (CPU-only mode)`);
}
console.log('');

// Execute the command. A dev run is also written to logs/dev.log (the previous one is kept
// as dev.log.prev) so its output can be read or pasted after the fact. No colour codes,
// because the output goes through a pipe.
if (command === 'dev') {
  const { spawn } = require('child_process');
  const logDir = path.join(__dirname, '..', 'logs');
  const logFile = path.join(logDir, 'dev.log');
  fs.mkdirSync(logDir, { recursive: true });
  if (fs.existsSync(logFile)) fs.renameSync(logFile, `${logFile}.prev`);
  const log = fs.createWriteStream(logFile);
  console.log(`📝 Logging to ${logFile}\n`);

  const child = spawn(tauriCmd, { shell: true, env: { ...env, NO_COLOR: '1', CARGO_TERM_COLOR: 'never' } });
  child.stdout.on('data', (d) => { process.stdout.write(d); log.write(d); });
  child.stderr.on('data', (d) => { process.stderr.write(d); log.write(d); });
  child.on('close', (code) => log.end(() => process.exit(code ?? 1)));
  for (const sig of ['SIGINT', 'SIGTERM']) process.on(sig, () => child.kill(sig));
} else {
  try {
    execSync(tauriCmd, { stdio: 'inherit', env });
  } catch (err) {
    process.exit(err.status || 1);
  }
}

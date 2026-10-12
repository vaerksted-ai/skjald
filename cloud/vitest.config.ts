import { defineConfig } from "vitest/config";

export default defineConfig({
  test: {
    // Each test file starts its own embedded Postgres on a fixed port, and some share a helper (and therefore a
    // port): files run one after another. Slower, but no port collisions and no startup storms on a busy machine.
    fileParallelism: false,
    // The worker spawns the real diarizer (a heavy child process, minutes per meeting) whenever its models
    // are installed, which would make every test that runs a job time out on a machine that has them.
    // Off by default here; test/diarize.test.ts switches it on where it tests diarization itself.
    env: { DIARIZE_ENABLED: "0" },
    // Embedded Postgres needs a while to initialise on a busy machine.
    hookTimeout: 120_000,
    testTimeout: 180_000,
  },
});

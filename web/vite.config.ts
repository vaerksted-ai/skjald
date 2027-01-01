import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";
import path from "node:path";

// The pure rules of the Mac app (error classes, status types) are imported from ../frontend/src, not copied,
// so the two stay in step. Only files without React or Tauri imports may be reached this way.
export default defineConfig({
  plugins: [react()],
  resolve: { alias: { "@frontend": path.resolve(__dirname, "../frontend/src") } },
  server: { fs: { allow: [path.resolve(__dirname, "..")] } },
  build: { target: "es2022", sourcemap: false },
  test: { environment: "node", include: ["test/**/*.test.ts"] },
});

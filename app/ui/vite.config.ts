import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// Tauri loads the built files from dist/ (see app/tauri.conf.json).
export default defineConfig({
  plugins: [react()],
  base: "./",
  clearScreen: false,
  // The sample rule profile lives in the repo's profiles/ folder.
  server: { port: 1420, strictPort: true, fs: { allow: ["../.."] } },
  build: { target: "safari15", outDir: "dist", emptyOutDir: true },
  // `npm test`: unit tests for the rule logic and the panel, in a simulated DOM.
  test: { environment: "jsdom", include: ["src/**/*.test.{ts,tsx}"] },
});

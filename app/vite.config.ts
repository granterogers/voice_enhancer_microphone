import { defineConfig } from "vitest/config";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// Tauri expects a fixed dev port and no host overlay; the same config serves the browser demo
// (mock bridge) used by Playwright and the website screenshots.
export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    target: "es2022",
    sourcemap: false,
    // Two pages: the main window and the tray's microphone/speaker picker.
    rollupOptions: { input: { main: "index.html", picker: "picker.html" } },
  },
  test: {
    include: ["src/**/*.test.ts"],
    environment: "node",
  },
});

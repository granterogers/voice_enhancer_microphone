/// <reference types="vitest/config" />
import { defineConfig } from "vite";

// Relative base: the same build works at https://<owner>.github.io/<repo>/ and locally.
export default defineConfig({
  base: "./",
  build: { target: "es2022", assetsInlineLimit: 0 },
  test: { include: ["src/**/*.test.ts"] },
});

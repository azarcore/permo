import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// Dev server proxies the API to a local `permo serve`; PERMO_API overrides.
const api = process.env.PERMO_API ?? "http://127.0.0.1:8080";

export default defineConfig({
  plugins: [react()],
  server: {
    proxy: {
      "/api": { target: api, changeOrigin: false },
    },
  },
  build: {
    // The server long-caches /assets/* (immutable): keep the default
    // directory and hashed file names.
    assetsDir: "assets",
    // Strict CSP: no inline data: URLs for scripts, no workers.
    assetsInlineLimit: 0,
    sourcemap: false,
  },
  test: {
    environment: "jsdom",
    globals: true,
    setupFiles: ["src/test/setup.ts"],
    restoreMocks: true,
  },
});

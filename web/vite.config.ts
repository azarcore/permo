import { fileURLToPath } from "node:url";

import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vitest/config";

// Dev server proxies the API to a local `permo serve`; PERMO_API overrides.
const api = process.env.PERMO_API ?? "http://127.0.0.1:8080";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  resolve: {
    // shadcn/ui's alias: "@/components/ui/button" is src/components/ui/button.
    alias: { "@": fileURLToPath(new URL("./src", import.meta.url)) },
  },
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
    // The lazily loaded 3D view chunk (three.js + react-three-fiber, ~960 kB
    // raw / ~260 kB gzip) is loaded only when the map opens; the app's own
    // entry chunk stays far below this. Raised so a known chunk does not
    // warn; a new chunk this large still does.
    chunkSizeWarningLimit: 1100,
  },
  test: {
    // Unit tests only; web/e2e is Playwright (scripts/e2e.sh).
    include: ["src/**/*.test.{ts,tsx}"],
    environment: "jsdom",
    globals: true,
    setupFiles: ["src/test/setup.ts"],
    restoreMocks: true,
  },
});

import { rmSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig, type Plugin } from "vitest/config";

// Dev server proxies the API to a local `permo serve`; PERMO_API overrides.
const api = process.env.PERMO_API ?? "http://127.0.0.1:8080";

// `pnpm build:demo` (VITE_PERMO_DEMO=1): the same app on recorded sample data,
// served from GitHub Pages under /permo/ (PERMO_BASE overrides).
const demo = process.env.VITE_PERMO_DEMO === "1";

/** The normal build never carries the demo's sample data (public/demo). */
function dropDemoData(): Plugin {
  let outDir = "";
  return {
    name: "permo-drop-demo-data",
    apply: "build",
    configResolved(config) {
      outDir = resolve(config.root, config.build.outDir);
    },
    closeBundle() {
      rmSync(resolve(outDir, "demo"), { recursive: true, force: true });
    },
  };
}

export default defineConfig({
  base: demo ? (process.env.PERMO_BASE ?? "/permo/") : "/",
  plugins: [react(), tailwindcss(), ...(demo ? [] : [dropDemoData()])],
  define: {
    // Always defined, so `DEMO` is a constant and the normal build drops
    // every demo branch.
    "import.meta.env.VITE_PERMO_DEMO": JSON.stringify(demo ? "1" : ""),
  },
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

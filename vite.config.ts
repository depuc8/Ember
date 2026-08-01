import { readFileSync } from "node:fs";
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

const pkg = JSON.parse(
  readFileSync(new URL("./package.json", import.meta.url), "utf8"),
) as { version: string };

// Set by `tauri dev` when the dev server has to be reachable from another host.
const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [react()],

  // package.json is the single source of truth for the version shown in the UI.
  define: {
    __APP_VERSION__: JSON.stringify(pkg.version),
  },

  // Keep Rust compiler output visible when running under `tauri dev`.
  clearScreen: false,

  server: {
    // Tauri's devUrl expects exactly this port.
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host ? { protocol: "ws", host, port: 1421 } : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
});

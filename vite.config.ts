import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, type Plugin } from "vite";
import react from "@vitejs/plugin-react";

const pkg = JSON.parse(
  readFileSync(new URL("./package.json", import.meta.url), "utf8"),
) as { version: string };

// Set by `tauri dev` when the dev server has to be reachable from another host.
const host = process.env.TAURI_DEV_HOST;

/**
 * pdf.js loads fonts, character maps and image decoders on demand. They ship
 * in the npm package; this serves them at `/pdfjs/…` in development and
 * copies them into the build, so PDFs render fully without the internet.
 */
function pdfjsAssets(): Plugin {
  const root = fileURLToPath(new URL("./node_modules/pdfjs-dist/", import.meta.url));
  const folders = ["cmaps", "standard_fonts", "wasm", "iccs"];
  const types: Record<string, string> = {
    wasm: "application/wasm",
    js: "text/javascript",
  };

  return {
    name: "ember:pdfjs-assets",
    configureServer(server) {
      server.middlewares.use("/pdfjs", (request, response, next) => {
        const [, folder, name] = (request.url ?? "").split("?")[0].split("/");
        const file = join(root, folder ?? "", name ?? "");
        // One level only, from the known folders, never a path with `..`.
        if (!folders.includes(folder) || !name || name.includes("..") || !existsSync(file)) {
          return next();
        }
        const extension = name.split(".").pop() ?? "";
        response.setHeader("Content-Type", types[extension] ?? "application/octet-stream");
        response.end(readFileSync(file));
      });
    },
    generateBundle() {
      for (const folder of folders) {
        for (const name of readdirSync(join(root, folder))) {
          this.emitFile({
            type: "asset",
            fileName: `pdfjs/${folder}/${name}`,
            source: readFileSync(join(root, folder, name)),
          });
        }
      }
    },
  };
}

export default defineConfig({
  plugins: [react(), pdfjsAssets()],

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

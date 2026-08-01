# Ember

A desktop app that reads offline knowledge archives (Kiwix `.zim` files such as
Wikipedia, Project Gutenberg or Stack Exchange) and answers questions about them
with a local LLM. Everything runs on your machine; every answer cites the
articles it used.

## Stack

- **Shell:** Tauri 2 (Rust)
- **UI:** React 18, TypeScript, Vite, Tailwind CSS 3, Zustand
- **Helpers:** `kiwix-serve` for ZIM archives and llama.cpp's `llama-server`
  for the model, both spoken to over HTTP on `127.0.0.1` only

## Development

Requirements: Rust (stable), Node.js 20+, and the Tauri system libraries.

On Fedora:

```sh
sudo dnf install webkit2gtk4.1-devel gtk3-devel libsoup3-devel \
  librsvg2-devel libappindicator-gtk3-devel openssl-devel
```

Then:

```sh
npm install
npm run tauri dev
```

Other useful commands:

| Command             | What it does                               |
| ------------------- | ------------------------------------------ |
| `npm run dev`       | Frontend only, in a browser on port 1420   |
| `npm run typecheck` | Type-check the frontend                    |
| `npm run build`     | Type-check and build the frontend          |
| `npm run tauri build` | Build the desktop app and its installers |

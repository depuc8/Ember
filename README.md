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

### Helper programs and model

Ember does not bundle its helpers. It looks for them in its app data folder
(`~/.local/share/io.ember.app/` on Linux, `%APPDATA%\io.ember.app\` on
Windows):

| What             | Where                | From                                         |
| ---------------- | -------------------- | -------------------------------------------- |
| `kiwix-serve`    | `bin/`               | [kiwix-tools](https://download.kiwix.org/release/kiwix-tools/) |
| `llama-server`   | `bin/`, with the library files from the same archive | [llama.cpp releases](https://github.com/ggml-org/llama.cpp/releases) |
| a `.gguf` model  | `models/`            | any Gemma GGUF, e.g. from [ggml-org](https://huggingface.co/ggml-org) |

If something is missing, the app opens on a setup screen that names the file
and the folder, and lets you pick a file elsewhere instead. Both helpers
listen on `127.0.0.1` only, on a port chosen at launch, and are stopped when
Ember exits.

### Libraries and downloads

ZIM archives are used where they are; adding one does not copy it. Archives
placed in `libraries/` under the app data folder, or in the download folder
you choose in the catalog dialog, are listed automatically. Downloads from
the Kiwix catalog are written to a `.part` file, resumed with range requests
after an interruption, and checked against the published SHA-256 before they
are added.

### The article viewer

Articles are shown in an iframe served by a small loopback-only proxy that
Ember runs in front of `kiwix-serve`. The proxy adds one script to each page
so the app can follow where a tab is; everything else, including
`kiwix-serve`'s own content security policy, passes through untouched.
Archived pages never load anything from the internet, and a link that leads
there is only handed to your system browser after you confirm it. PDFs open
in a bundled pdf.js viewer.

### Chat

Questions are answered by the local model through `llama-server`, streamed
as they are written. Each run of Ember makes up a new API key for
`llama-server` and passes it through the environment, so no other program
or web page on the machine can use the model. Conversations are kept in the
app's database; earlier ones can be reopened from the chat panel. Stopping
an answer, or switching conversation while one is being written, keeps the
text written so far.

### Sources and citations

Unless sources are switched off, Ember searches your libraries before
answering: the active one or all of them, chosen above the question box.
`kiwix-serve` requires every search word to match and will not search
archives in different languages together, so each archive is searched on its
own with the question's meaningful words, falling back to single words and
to title suggestions. Follow-up questions are first rewritten by the model
into a standalone search. The best paragraphs of the articles found (scored
with BM25) are given to the model as numbered sources, which it cites as
`[1]`, `[2]`; those become links to the articles. PDFs inside archives are
not searched, as their text cannot be read.

Other useful commands:

| Command             | What it does                               |
| ------------------- | ------------------------------------------ |
| `npm run dev`       | Frontend only, in a browser on port 1420   |
| `npm run typecheck` | Type-check the frontend                    |
| `npm run build`     | Type-check and build the frontend          |
| `npm run tauri build` | Build the desktop app and its installers |
| `cargo test` (in `src-tauri/`) | Run the Rust unit tests           |

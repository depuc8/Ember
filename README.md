<p align="center">
  <img src="public/ember-icon.svg" width="96" height="96" alt="Ember logo: an orange flame on a dark rounded square">
</p>

<h1 align="center">Ember</h1>

<p align="center">
  <strong>Your offline library, with answers that show their sources.</strong>
</p>

Ember is a desktop app for reading offline knowledge archives (Kiwix `.zim`
files such as Wikipedia, Project Gutenberg or Stack Exchange) and asking
questions about them. A local language model answers from the articles in your
library and cites each one it used, so you can click straight through and check.
Nothing leaves your computer: no accounts, no cloud, no internet needed once
your archives and model are in place.

## Features

- **Library:** add `.zim` files from disk, or browse the Kiwix catalog and
  download with pause, resume and checksum verification. Titles, languages,
  article counts and full-text support are read from the archives themselves.
- **Reader:** tabs, back and forward, bookmarks, history, title suggestions
  and full-text search in the address bar, a dark mode that respects pages'
  own dark designs, and a built-in PDF viewer.
- **Chat with citations:** answers stream in as Markdown. Before answering,
  Ember searches the active library (or all of them), picks the paragraphs
  that best match the question, and has the model cite them as `[1]`, `[2]`.
  Each answer lists its sources as cards that open the article.
- **Private by design:** the archive server and the model run as local helper
  programs on `127.0.0.1`; the model requires a key that changes every run, so
  no other program or web page can use it. Links to the internet only open in
  your browser after you confirm.
- **Honest about what it knows:** when the library has nothing relevant, the
  answer says it comes from the model's own knowledge.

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
| `npm test`          | Run the frontend unit tests (Vitest)       |
| `npm run build`     | Type-check and build the frontend          |
| `npm run tauri build` | Build the desktop app and its installers |
| `cargo test` (in `src-tauri/`) | Run the Rust unit tests           |
| `cargo fmt --check` and `cargo clippy --all-targets -- -D warnings` (in `src-tauri/`) | Formatting and lints, as CI checks them |

## Settings

The gear in the header opens Settings: the model (any `.gguf` file in the
models folder, or one elsewhere), its context size, temperature, top p, the
longest answer, how many sources an answer may draw on, and where the helper
programs are. Settings are stored in the app's SQLite database. Changing the
model or context size restarts a running model; the rest apply from the next
question.

## Building installers

Installers do not include `kiwix-serve`, `llama-server` or a model; the first
launch shows where to put them.

**Linux** (AppImage and rpm), on the machine itself:

```sh
npx tauri build --bundles appimage,rpm
```

The files are written to `src-tauri/target/release/bundle/appimage/` and
`src-tauri/target/release/bundle/rpm/`. Building the AppImage downloads
`linuxdeploy` the first time.

**Windows** (NSIS installer): build on Windows with Rust (MSVC toolchain),
Node.js 20+ and the Visual Studio C++ build tools:

```sh
npm ci
npx tauri build --bundles nsis
```

The installer is written to `src-tauri/target/release/bundle/nsis/`. It
installs for the current user. If the WebView2 runtime is missing (it ships
with Windows 11 and current Windows 10), the installer downloads it, which
needs an internet connection once.

**On GitHub**, `.github/workflows/build.yml` runs the type check, the
frontend and Rust tests, `rustfmt` and Clippy, and builds all three
installers on every push to `main` and on pull requests. The installers are
attached to each run.

### Releasing

1. Set the same version in `package.json` and `src-tauri/Cargo.toml`, run
   `cargo check` in `src-tauri/` so `Cargo.lock` follows, and commit.
2. Tag that commit and push the tag, e.g. `git tag v0.2.0 && git push origin v0.2.0`.
3. `.github/workflows/release.yml` checks the tag matches both versions,
   runs the tests, builds the installers and attaches them to a **draft**
   GitHub Release. Review it, write the notes and publish it. A tag with a
   `-` in it (`v0.2.0-beta.1`) is marked as a pre-release.

## Troubleshooting

Ember keeps a log of what went wrong (background failures, panics and
errors in the interface) in `ember.log`: in
`~/.local/share/io.ember.app/logs/` on Linux and
`%LOCALAPPDATA%\io.ember.app\logs\` on Windows. **Settings → Open log
folder** opens it. The output of the helper programs is in the log drawer,
opened from their status badges at the bottom of the window.

Only one copy of Ember runs at a time; launching it again brings the open
window forward.

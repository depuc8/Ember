# Ember

Desktop app (Tauri 2 + React) for reading Kiwix ZIM archives and asking a
local model about them. See README.md for architecture and commands.

## Git

- Commit as `depuc8 <praveendeepak8koripalli@gmail.com>`: set
  `git config user.name` / `user.email` to these before the first commit.
- Never add `Co-Authored-By` or `Claude-Session` trailers to commit
  messages, and no generated-by footer in PR descriptions.

## Checks before committing

- `npm run typecheck` and `npm test`
- In `src-tauri/`: `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test --lib`

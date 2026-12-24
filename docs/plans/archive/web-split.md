Status: done 2026-12-24

# Split `web.rs`
**Goal:** break the 2,900-line `octo-server/src/web.rs` into one file per part, with no change in behavior.
## Decisions
- Same layout as `octo-core`'s `engine/`: `web.rs` keeps the types and `WebControl`; `web/` has one file per part, and `web/tests/` the tests.
- First a pure move: only visibility, imports, indentation and the path to `index.html` change.
- Then a `Context` struct holds what every request needs, instead of 8 to 10 arguments. `accept`, `serve` and `answer` no longer need `allow(clippy::too_many_arguments)`.
- No ADR: it is easy to reverse.
## Touches
- `crates/octo-server/src/web.rs` (modify), `crates/octo-server/src/web/` (new files)
- `docs/architecture.md`, `docs/conventions.md` (modify)

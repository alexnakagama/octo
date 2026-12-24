Status: done 2026-12-24

# Split `engine.rs`
**Goal:** break the 5,200-line `octo-core/src/engine.rs` into one file per part, with no change in behavior.
## Decisions
- Same layout as `octo-tui`'s `app/`: `engine.rs` keeps the types and what the parts share; `engine/` has one `impl Engine` file per part, and `engine/tests/` one test file per part.
- A pure move. Only visibility (`pub(super)`), imports and indentation change, plus one doc comment put back on the constant it describes (`MAX_DIFF_BYTES`).
- The public API of `octo-core` stays the same.
- No ADR: it is easy to reverse.
## Touches
- `crates/octo-core/src/engine.rs` (modify), `crates/octo-core/src/engine/` (new)
- `docs/architecture.md`, `docs/conventions.md` (modify)

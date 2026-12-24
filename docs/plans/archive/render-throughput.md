Status: done 2026-12-24

# Render and output throughput
**Goal:** use less CPU while agents stream output, with no visible change in behavior: optimized release builds, bulk byte encoding, and at most 60 output-driven redraws per second.
## Decisions
- Thin LTO with `codegen-units = 1` — most of the gain without fat LTO's build times. Panic strategy stays the default (unwind), so a panicking thread can't abort the daemon.
- `serde_bytes` on the four `data: Vec<u8>` message fields — bulk copies instead of one serde call per byte; field types stay the same, so callers don't change.
- A byte-exact test is written against the current encoding first. If it passes after the change, `PROTOCOL_VERSION` stays; if not, stop and ask.
- Only server messages are rate-limited. Input, the 100 ms tick and connection changes draw at once, so typing never waits on the cap for its own redraw.
- A skipped draw sets a deadline that wakes the loop, so the last output is always shown.
- The gate is a pure struct that takes `now` as an argument — testable without a terminal.
- Measure with a manual Python script (stdlib only), not in CI — timings vary by machine.
## Assumptions
- `python3` is fine for a developer-only script (`script(1)` isn't installed here; Python's `pty` module replaces it).
- ⚠ `serde_bytes` 0.11 isn't in the local cargo cache: task 3 needs network access.
- No ADR: every choice here is easy to reverse.
## Touches
- `scripts/bench-output.py` (new), `crates/octo-tui/src/frame_gate.rs` (new)
- `Cargo.toml`, `Cargo.lock`, `crates/octo-protocol/Cargo.toml` (modify)
- `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/frame.rs` (modify)
- `crates/octo-tui/src/lib.rs`, `docs/architecture.md` (modify)
## Risks
- A missed wake-up would leave stale output on screen until the next tick (at most 100 ms).
- Sizes must still be sent on every loop pass, even when the draw is skipped, or panes resize late.
- Flooded clients can lag and resync, which adds noise: compare the paced run first.

## Results
Medians of 3 runs of `scripts/bench-output.py`, release build before -> after.

- Paced output (1 line/ms in 4 panes, 10 s): client CPU 9.40 s -> 2.00 s, daemon CPU 1.51 s -> 1.26 s, client bytes written 4859131 -> 330202.
- Flood: client CPU 1.75 s -> 1.22 s, daemon CPU 10.20 s -> 9.73 s, client bytes 66007 -> 59517. The daemon CPU and byte differences are within run-to-run noise: no clear gain.
- Binary: 18251648 -> 14504440 bytes.
- By hand: typing during a flood echoed in under 25 ms; last line, resize, scroll and spinner were fine.

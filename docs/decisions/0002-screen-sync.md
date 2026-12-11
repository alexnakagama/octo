# ADR 0002: Screen synchronization and terminal emulation

Status: Proposed
Date: 2026-12-11

## Context

With a daemon owning the PTYs (ADR 0001), each client must show an accurate, current
picture of every pane. The emulator must render agent TUIs correctly (colors,
alternate screen, cursor movement). It must also answer terminal queries agents send,
such as cursor-position reports, or some agents hang waiting for a reply.

Constraints: low latency in the focused pane; a slow client must never slow down the
agents or other clients; a client that attaches late must see the current screen at
once; a few dozen panes producing bursts of output.

Checked facts (crate sources, 2026-12-11):
- `vt100` 0.18.1: `Screen::state_formatted()` returns escape codes that reproduce the
  full screen and input modes; `contents_diff`/`state_diff` exist; `Callbacks` reports
  bell, title, and unhandled CSI/OSC sequences (the hook for answering queries).
- `tui-term` 0.3.4 depends on `vt100` 0.16, not 0.18. Its `Screen`/`Cell` traits allow
  other backends, but Rust's orphan rule means wrapping 0.18 types in newtypes. The
  vt100 adapter inside tui-term is about 120 lines.
- `alacritty_terminal` 0.26: more complete emulation, heavier API, no snapshot-as-bytes
  helper.

## Options considered

### A. Server-rendered diffs only
The server diffs screens (`contents_diff`) per frame for each client. Clients stay
thin, but the server does work per client per frame, which grows with clients × panes.
Diffing also adds latency (one frame's worth of batching).

### B. Snapshot on attach, then raw PTY bytes (recommended)
The server and each client run a `vt100` parser per pane. On attach, or after falling
behind, a client receives a **snapshot** (`state_formatted()` plus the size and a
sequence number), then the **raw output bytes** with increasing per-pane sequence
numbers. The client feeds both into its own parser and renders it.
- The cost on the server is one parse per pane, regardless of the number of clients.
- Latency is minimal: bytes are forwarded as they arrive.
- Lag recovery is simple: a client that falls behind drops the backlog and asks for a
  new snapshot. The snapshot doubles as the recovery mechanism.
- Cost: every client parses every byte (cheap), and scrollback from before the attach
  isn't sent (the snapshot covers the visible screen only).

### C. alacritty_terminal instead of vt100
Better fidelity, but no snapshot helper, so we'd have to write snapshot serialization
ourselves. The emulator should stay swappable behind a small module either way.

## Decision

**Option B with `vt100` 0.18 on both sides, and octo's own ratatui widget** instead of
`tui-term`. The widget is a small adapter that copies cells and styles into a ratatui
`Buffer`, which avoids pinning an old `vt100` and a duplicate dependency.

Correctness rules:
- Each pane has a monotonically increasing `seq`. Parsing output and publishing it
  happen under the pane's lock, and snapshots are taken under the same lock. So
  "snapshot at seq S, then every chunk with seq > S" is exactly the screen state.
- Output reaches connections through a bounded broadcast channel. A lagging
  connection (`RecvError::Lagged`) resynchronizes with fresh snapshots. Agents never
  block on clients.
- Only the server answers terminal queries (cursor position `CSI 6n`, status `CSI 5n`,
  device attributes `CSI c` / `CSI > c`), via `unhandled_csi`. Clients ignore them.

## Consequences

- Gains: O(panes) server work, near-zero added latency, simple and testable resync.
- Costs / risks: no scrollback history on attach (later: send scrollback rows on
  request); vt100 may mis-render some sequences (it's isolated in one module, so
  switching emulators is contained).
- Revisit if: profiling shows client parsing is a bottleneck with many panes; or
  agent TUIs render incorrectly (evaluate `alacritty_terminal`).

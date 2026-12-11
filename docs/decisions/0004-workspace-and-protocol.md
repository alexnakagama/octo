# ADR 0004: Workspace layout and wire protocol

Status: Proposed
Date: 2026-12-11

## Context

Maintainability depends on boundaries the compiler enforces: the TUI must not be able
to reach PTYs, and the core must not depend on sockets or ratatui. The client/server
split (ADR 0001) also needs a wire format that is fast, compact, and versioned.

Checked facts (crates.io, 2026-12-11): `postcard` 1.2.0 (serde, compact, stable wire
format); `bincode` 3.0.0 is the end of that line, so it's not a candidate;
`tokio-util` 0.7.20 has `LengthDelimitedCodec`; `serde` 1.0.230.

## Options considered

### A. One crate with modules
Least overhead, but module privacy can't stop `ui` from importing `core` internals
once they're `pub(crate)`. The boundary is enforced only by review.

### B. Cargo workspace with crates per layer (recommended)
```
crates/
  octo-protocol   messages, ids, framing, protocol version     (serde, postcard)
  octo-core       session engine: panes, PTYs, vt100, agent state (no sockets, no UI)
  octo-server     daemon: socket listener, connections → core
  octo-client     connects to the socket, starts the daemon if needed, typed messages
  octo-tui        ratatui app: layout, input, pane mirrors, terminal widget
  octo            binary: CLI (attach, server, hook, ls, kill-server)
```
Dependency direction: `protocol ← core ← server`, `protocol ← client ← tui`, and the
binary on top. `octo-tui` can't depend on `octo-core` at all, so the boundary is
enforced by the compiler.

### C. Protobuf/gRPC
Language-neutral, but heavy (code generation, HTTP/2) for a local Unix socket.
Not needed until there's a non-Rust client.

## Decision

**Option B**, with this wire protocol:
- Frames: `u32` big-endian length prefix, then a `postcard`-encoded message.
  Maximum frame size 16 MiB.
- Two message enums: `ClientMsg` and `ServerMsg`.
- Handshake: the client's first message is `Hello { protocol_version, kind }`. The
  server answers `Welcome`, or `Error` and closes if the version doesn't match. The
  version is bumped on every incompatible change. A mismatch tells the user to restart
  the server (`octo kill-server`).
- The socket is at `$XDG_RUNTIME_DIR/octo/<session>.sock`, falling back to
  `/tmp/octo-<uid>/<session>.sock`. The directory has mode 0700, so only the user can
  connect.

## Consequences

- Gains: the compiler enforces the layers; each crate is small and testable; the
  protocol is a documented, versioned seam.
- Costs: more `Cargo.toml` files; shared dependency versions are declared once in
  `[workspace.dependencies]`.
- Revisit if: a non-Rust client appears (consider a schema-based format), or a crate
  becomes too small to justify its existence (merge it).

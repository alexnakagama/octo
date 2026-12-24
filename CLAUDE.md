# octo

A terminal multiplexer for coding agents (Claude Code, Codex, …). It runs agents
side by side in a background daemon and shows what each one is doing (working,
waiting for you, idle, exited). Named after the octopus: many arms, each partly
autonomous.

## Stack

Rust 2024 (MSRV 1.88) Cargo workspace · tokio · ratatui 0.30 · portable-pty ·
vt100 0.18 · postcard over a Unix socket. Linux first; macOS should work.

## Layout

`crates/`: `octo-protocol` (wire types) ← `octo-core` (engine) ← `octo-server`
(daemon); `octo-protocol` ← `octo-client` ← `octo-tui`; `octo` is the binary.
Details: [docs/architecture.md](docs/architecture.md).

## Commands

| Task    | Command                                                 |
|---------|---------------------------------------------------------|
| Build   | `cargo build`                                           |
| Run     | `cargo run -p octo` (attach) · `cargo run -p octo -- server` (foreground daemon) |
| Test    | `cargo test`                                            |
| Lint    | `cargo clippy --all-targets -- -D warnings`             |
| Format  | `cargo fmt` (check: `cargo fmt --check`)                |
| Verify  | `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test` |

Use `--session <name>` (or `OCTO_SESSION`) when trying things by hand, so you don't
touch the user's `default` session. Stop it afterwards with `octo --session <name> kill-server`.

## Hard rules

- **`octo-tui` and `octo-client` never depend on `octo-core`.** The UI talks to
  sessions only through `octo-protocol` messages (ADR 0001, 0004).
- **`octo-core` knows nothing about sockets or UI.** Test it in-process.
- **The daemon must not panic:** no `unwrap`/`expect` outside tests (clippy enforces
  it); lock mutexes with `sync::lock`; a failing pane becomes an event.
- **Snapshot/sequence invariant (ADR 0002):** parsing output, bumping `seq` and
  publishing happen under the pane lock; snapshots are taken under the same lock.
- Any incompatible protocol change bumps `PROTOCOL_VERSION`.
- `unsafe` is forbidden workspace-wide.

## Workflow

- Plan before large changes, in `docs/plans/<feature>/` (`PLAN.md` and `TASKS.md`). When
  done, move `PLAN.md` to `docs/plans/archive/<feature>.md` and delete `TASKS.md`.
  Archived plans are history, not current behavior.
- Write an ADR in `docs/decisions/` only for choices that are hard to reverse, not for
  small UI changes, and add it to the [index](docs/decisions/README.md).
- Update the docs a change makes wrong, including "Known limits" in the architecture doc.
- Write or update tests with each change (see [conventions](docs/conventions.md)).
- Run Verify before declaring work done.
- Keep diffs small and focused. Don't commit unless asked.

## Docs

- [Architecture](docs/architecture.md) · [Conventions](docs/conventions.md) ·
  [Decisions, by area](docs/decisions/README.md)
- [User guide](docs/agents.md): agent hooks, `config.toml`, notifications, scripting,
  copying, reviewing changes. It is long: read only the section you need.

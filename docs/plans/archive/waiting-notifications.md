Status: done 2026-12-11
# Waiting notifications
**Goal:** When a pane you aren't looking at starts waiting for you, the attached TUI rings the terminal bell and sends a desktop notification through an escape sequence. Implements the "notifies you" promise in ADR 0003.   **ADR:** `docs/decisions/0003-agent-state.md` (settled; no new ADR needed)

## Decisions
- **Client only.** The daemon stays UI-agnostic (ADR 0001). Nothing notifies while detached, by design for now.
- **Trigger:** `ServerMsg::PaneUpdated` where the previous state wasn't `Waiting`, the new one is (`AgentState::needs_attention`), and the pane isn't `App.focused`. `Welcome`, `Panes` and `PaneAdded` never notify, so attaching or resyncing doesn't produce a burst.
- **Cooldown:** at most one notification per pane every 10 s (`HashMap<PaneId, Instant>` in `App`), because the heuristics can flap between Waiting and Working.
- **Mechanism:** a new `Action::Notify { title, body }`. `App` stays pure; `lib.rs` writes the bytes. The byte encoding is a pure function in a new `notify.rs`.
- **Style:** `NotifyStyle { Off, Bell, Osc9, Osc777 }`, default `Osc777`. Osc9 and Osc777 send BEL plus their OSC sequence; we never send both, because terminals that support both would show two notifications. Chosen with `--notify <style>` / `OCTO_NOTIFY` (clap `env`, same pattern as `--session`).
- **Text:** title `octo`, body `<pane name> is waiting`. Control characters and `;` are removed from the name so it can't break out of the OSC sequence.
- The status bar's existing "N waiting" badge (view.rs:237-244) stays as is. A flash `"<name> is waiting"` is added as an in-app hint.

## Assumptions
- ⚠ Defaulting to OSC 777 suits Fedora's VTE terminals (Ptyxis, GNOME Terminal), foot, Ghostty and WezTerm. iTerm2 and Windows Terminal users need `OCTO_NOTIFY=osc9`.
- ⚠ Inside tmux, OSC sequences are swallowed unless `allow-passthrough` is on. Only the bell gets through. We don't wrap for passthrough in v1.
- Writing raw bytes to stdout between ratatui draws is safe; `SetMouseCapture` already does it (lib.rs:140-141).
- A focused pane never notifies, even when the terminal window itself is unfocused. Tracking terminal focus (crossterm `EnableFocusChange`) is left for later.

## Touches
- `crates/octo-tui/src/notify.rs` (new), `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/lib.rs` (modify)
- `crates/octo/src/main.rs` (modify)
- `docs/agents.md`, `docs/architecture.md` (modify)

## Risks
- The cooldown uses `Instant::now()` directly, so tests can only check "a second transition right away is suppressed", not that it expires. That's acceptable; don't add a clock abstraction for this.

Status: done 2026-12-17
# State-change pulse and context gauge
**Goal:** (1) When an agent starts waiting, finishes or fails, its sidebar row, rail glyph,
card border and pane header briefly glow in the state's color, then fade. (2) Context-window
use is drawn as a bar `▰▰▰▱▱ 62%` (ok → warn → error) in the sidebar and on overview cards.
**ADR:** new `docs/decisions/0068-state-pulse-and-context-gauge.md` (follows 0019, 0021, 0026, 0040, 0067)

## Decisions
- Client only: no protocol, daemon or `PROTOCOL_VERSION` change; everything lives in `octo-tui` plus one config key.
- The pulse is timed in frames (`App.frame`, 100 ms tick): 12 frames ≈ 1.2 s. The loop already redraws every tick (`lib.rs:176`), so no new timer.
- `PaneEntry` stores `pulse: Option<Pulse { kind: PulseKind, start: usize }>`. It stores the kind, not a `Color`, so a theme change during a pulse still works.
- `PulseKind`: `Waiting` (Waiting color, on entering Waiting), `Done` (ok, Working/Starting → Idle, or Exited with code 0/None), `Failed` (error, Exited with code ≠ 0).
- Set only in `App::update` (PaneUpdated), before the focus early return, so the focused pane pulses too. Never in `upsert`, so attaching or restoring doesn't light up every row.
- Fade: amount = 0.35 × (1 − elapsed/12) fed to `Theme::tint(color, amount)` as a background. `tint` returns `None` for non-RGB (`default` theme): there the glyph is drawn REVERSED on even 3-frame blocks.
- Cards: while pulsing, the border takes the pulse color and goes Thick; the selected card's accent border still wins.
- Gauge is `usage::gauge`, a 5-cell bar followed by the existing `compact` text, so the percent/tokens rules stay the same. Bar color: ok < 80 %, warn 80–94, error ≥ 95; empty cells `muted`.
- Card priority on the bottom-right border: changes > PR > gauge; the gauge is the first to drop.
- New config `animations = true` (Config → TuiOptions → `App.animations`, same path as `nerd_font`). When false, no pulse is set.

## Assumptions
- Idle → Waiting → Idle bursts can retrigger a pulse; that's fine, since each one is a real state change.
- ⚠ The bar glyphs `▰▱` (U+25B0/25B1) render in common terminal fonts. If not, use `■□` or `━─`; check by hand.
- The sidebar gives up the `· tokens` part before it gives up the bar (`compact` already drops it when short).

## Touches
- `crates/octo-tui/src/app.rs` (PaneEntry, update, field), `crates/octo-tui/src/view.rs` (sidebar, rail, header, card), `crates/octo-tui/src/usage.rs` (gauge), `crates/octo-tui/src/lib.rs`, `crates/octo/src/config.rs`, `crates/octo/src/main.rs`, `README.md`, new ADR

## Risks
- Sidebar rows have fixed widths (ADR 0021). The gauge must fit `room` exactly, or line 2 jitters.
- view.rs tests snapshot exact strings. Changing sidebar line 2 will break existing expectations that contain `62% · 120k`-style text; update them on purpose rather than loosening them.

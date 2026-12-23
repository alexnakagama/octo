# Tasks: sidebar-pin
Status: not started

- [ ] 1. Add the pin to the wire types
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs` | read: `messages.rs:494-499,754-780`, `lib.rs:14-18`
  - contract: `PaneInfo.pinned: bool` after `order`; `ClientMsg::PinPane { pane: PaneId, pinned: bool }` appended last (after `Seen`); `PROTOCOL_VERSION = 37`
  - done: `cargo test -p octo-protocol`
- [ ] 2. Persist and set the pin in the engine; add `pinned: false` to every other `PaneInfo` literal
  - edit: `crates/octo-core/src/engine.rs`, `crates/octo-core/src/manifest.rs` | read: `engine.rs:356-372,966-995,1959-1973,2086-2100,2794-2826,2887-2902`, `manifest.rs:47-70,150-175`
  - mechanical (beside `order: 0`): `octo-core/src/pane.rs:429`; `octo-server/src/{notify.rs:218,push.rs:340,awake.rs:204,away.rs:144}`; `octo-tui/src/{away.rs:181,status.rs:673,catch_up.rs:121,files.rs:105,board.rs:163,app.rs:4830}`; `octo-tui/src/view.rs:4582,4745,7434`; `octo/src/main.rs:1103`
  - contract: `Engine::pin_pane(&self, id: PaneId, pinned: bool) -> Result<(), CoreError>` — unchanged value sends no event; `SavedPane.pinned` is `#[serde(default)]`; `start_pane` reads it from `restoring`
  - tests: `pin_pane_updates_info_and_saved`, `pin_pane_survives_restart`, a manifest without `pinned` loads as `false`
  - done: `cargo test -p octo-core pin && cargo test -p octo-core manifest`
- [ ] 3. Handle `PinPane` in the daemon
  - edit: `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `connection.rs:285-294`, `attach.rs:1752-1770`
  - contract: `PinPane` → `engine.pin_pane`; test `pin_pane_reaches_clients` expects `PaneUpdated` with `pinned`
  - done: `cargo test -p octo-server --test attach pin_pane`

--- session cut: daemon -> tui ---

- [ ] 4. Order and group pinned panes in `App`
  - edit: `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `app.rs:653-676,713-757,1037-1089,3543-3570,3753-3757,6220-6335`, `view.rs:1205-1251`
  - contract: `SidebarGroup::Pinned` first; `PaneEntry::shown_group(&self) -> SidebarGroup`; `current_panes()` sorts by `(!pinned, order, id)`; `sidebar_order()` and `sidebar_groups()` use `shown_group()`, with pinned ranked by their `current_panes()` position
  - contract: drag `over` and release need equal `pinned`; `group_label(Pinned)` = `(" PINNED", theme.accent)`; add the `Summary` match arm (never built)
  - tests: `pinned_*` for both orders, a waiting pinned pane, manual order within pins, drag across the line
  - done: `cargo test -p octo-tui pinned && cargo test -p octo-tui sidebar`
- [ ] 5. Toggle by key, palette and menu (after: 4)
  - edit: `crates/octo-tui/src/commands.rs`, `crates/octo-tui/src/app.rs`, `crates/octo-tui/src/view.rs` | read: `commands.rs:6-20,76-102,174-275`, `app.rs:273-274,3138-3209,3625-3668,4459-4463,7947-8080`, `view.rs:925-971,7551-7600`
  - contract: `Command::Pin`, key `*`, label `pin`, title `Pin or unpin agent`, `One(C::Pin)` after `Rename`; no focused pane → nothing sent
  - contract: replace `MENU` with `App::menu_items(&self, on: MenuFor) -> &'static [&'static str]`; `menu_pick(..) -> Vec<Action>`, returned by both callers; menu key `p` pins (panes only), `c` still closes
  - tests: key and menu send the opposite of the current `pinned`; the workspace menu keeps two entries
  - done: `cargo test -p octo-tui menu && cargo test -p octo-tui commands && cargo test -p octo-tui pin`
- [ ] 6. Draw pinned rows (after: 4)
  - edit: `crates/octo-tui/src/view.rs` | read: `view.rs:1416-1478,1491-1531,1683-1732,1776-1778,7990-8035`
  - contract: `grouped_height` gets `PaneEntry.group`, not the heading's group; `rail_rows` summary still counts `p.group`; `sidebar_entry` draws `{n}⚑` when pinned, also while renaming
  - tests: PINNED heading and counts, flat marker keeps the row width, rail heading, a click on a pinned row hits it
  - done: `cargo test -p octo-tui pinned && cargo test -p octo-tui rail`; by eye: `cargo run -p octo -- --session pin`, then `octo --session pin kill-server`

## Fresh session
- [ ] 7. Write `docs/decisions/0094-sidebar-pin.md` from `git diff` + `PLAN.md`; update user docs
  - edit: `README.md:83-85,205-222`, `docs/agents.md:617-641`, `docs/architecture.md:249-251`
  - done: records shipped behavior and deviations from `PLAN.md`; Verify from `CLAUDE.md` passes

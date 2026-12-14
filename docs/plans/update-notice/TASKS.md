# Tasks: update notice
Status: not started

- [ ] 1. Add version comparison and cache path to `octo-protocol`
  - edit: `crates/octo-protocol/src/version.rs` (new), `crates/octo-protocol/src/lib.rs`, `crates/octo-protocol/src/paths.rs` | read: `crates/octo-protocol/src/paths.rs:30-70`
  - contract: `pub fn is_newer(candidate: &str, current: &str) -> bool`: strips leading `v`, numeric x.y.z, false if either fails to parse. `pub fn update_cache_path() -> PathBuf` + private `cache_dir(xdg_cache: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf`, mirroring `state_dir` (ignores relative XDG; falls back to `runtime_dir()`)
  - done: `cargo test -p octo-protocol version && cargo test -p octo-protocol paths`
- [ ] 2. Add `ServerMsg::UpdateAvailable` and bump the protocol
  - edit: `crates/octo-protocol/src/messages.rs`, `crates/octo-protocol/src/lib.rs`, `crates/octo-tui/src/app.rs` | read: `crates/octo-protocol/src/messages.rs:588-640`, `crates/octo-tui/src/app.rs:1286-1295`
  - contract: `UpdateAvailable { latest: String }` with a doc comment ("a release newer than the daemon"). `PROTOCOL_VERSION = 20`. In the tui, temporarily add the variant to the ignored arm at `app.rs:1288` so the workspace builds
  - done: `cargo build && cargo test -p octo-protocol`

--- session cut: protocol -> server ---

- [ ] 3. Write the release checker
  - edit: `Cargo.toml` (`ureq` workspace dep), `crates/octo-server/Cargo.toml` (`ureq`, `serde_json`), `crates/octo-server/src/update.rs` (new) | read: `crates/octo-server/src/lib.rs:1-35`
  - contract: `fn parse_latest(body: &str) -> Option<String>` (`tag_name`, `v` stripped); `#[derive(Serialize, Deserialize)] struct Cache { checked_at: u64, latest: Option<String> }`; `pub(crate) fn check(cache: &Path, now: u64, fetch: impl FnOnce() -> Result<String, String>) -> Option<String>`: uses the cache if under 24h old; otherwise fetches; on failure keeps the old `latest` but stores `now`; creates the parent dir; never panics. `fn fetch_latest() -> Result<String, String>` (ureq, 5s timeout, UA)
  - done: `cargo test -p octo-server update::` (tests: fresh cache skips fetch, stale cache fetches, fetch error keeps old value + bumps time, corrupt cache refetches, parse of a sample JSON)
- [ ] 4. Run the checker in the daemon and push the result to clients (after: 3)
  - edit: `crates/octo-server/src/lib.rs`, `crates/octo-server/src/connection.rs`, `crates/octo-server/tests/attach.rs` | read: `crates/octo-server/src/lib.rs:36-50`, `:72-145`, `crates/octo-server/src/connection.rs:19-30`, `:340-400`
  - contract: `ServerConfig.update_cache: Option<PathBuf>` (None = off). `run` makes `watch::channel(None::<String>)`; if enabled, spawns a loop every hour: `spawn_blocking(check(..))`, publishes only if `is_newer(latest, CARGO_PKG_VERSION)`. `serve`/`Attached` take a `watch::Receiver<Option<String>>`: after `welcome` + snapshots send `UpdateAvailable` if `Some`, and add a `select!` arm on `updates.changed()`. Add `update_cache: None` to the 3 `ServerConfig {` sites in `attach.rs` (:25, :765, :986)
  - done: `cargo test -p octo-server --test attach update` (new test: seed the cache file with fresh `checked_at` + `latest: "999.0.0"` → the client receives `UpdateAvailable` after `Welcome`, no network)

--- session cut: server -> binary ---

- [ ] 5. Add the config opt-out and wire the cache path
  - edit: `crates/octo/src/config.rs`, `crates/octo/src/main.rs` | read: `crates/octo/src/config.rs:15-76`, `:290-400`, `crates/octo/src/main.rs:485-505`
  - contract: `Config.update_check: bool` (default true; key `update_check`). `fn update_cache(enabled: bool, no_check_env: Option<OsString>) -> Option<PathBuf>`, used at `main.rs:491` with `std::env::var_os("OCTO_NO_UPDATE_CHECK")`. Extend `every_setting_is_read`
  - done: `cargo test -p octo config && cargo test -p octo update_cache`

--- session cut: binary -> tui ---

- [ ] 6. Store the announced release in the TUI
  - edit: `crates/octo-tui/src/app.rs` | read: `crates/octo-tui/src/app.rs:640-646`, `:1215-1225`, `:4310-4325`
  - contract: `pub latest_version: Option<String>`, set by `on_server(UpdateAvailable)` only if `is_newer(latest, CARGO_PKG_VERSION)` (the client may already be newer than the daemon); remove the temporary ignore from task 2
  - done: `cargo test -p octo-tui update_available`
- [ ] 7. Show the version segment in the status line
  - edit: `crates/octo-tui/src/status.rs` | read: `crates/octo-tui/src/status.rs:209-310`, `:765-930`
  - contract: `fn version_notice(app: &App) -> Option<(Vec<Span>, Color)>`: server_version ≠ client → `daemon {v} · kill-server to upgrade` (warning color); else `latest_version` → `⬆ {v}` (accent). Added to `right_side`, the first segment dropped when `room` is short
  - done: `cargo test -p octo-tui status` (new: `status_shows_update_badge`, `status_warns_on_stale_daemon`, `stale_daemon_wins_over_badge`, `version_notice_drops_when_narrow`)

## Fresh session
- [ ] 8. Document it: `update_check` + `OCTO_NO_UPDATE_CHECK` in `README.md` (next to `nerd_font`), and write `docs/decisions/0050-update-notice.md` from `git diff` + `PLAN.md`
  - done: records shipped behavior, the network call and the opt-out; then the Verify command from `CLAUDE.md`

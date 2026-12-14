# Tasks: Codex tier 2
Status: not started

- [ ] 1. Spike (no code): capture the approval dialog and probe `hooks`
  - do: install codex-cli; run it against a fake OpenAI-compatible server that asks for
    a shell command, a patch, and network access, in `-a on-request`/`untrusted` mode.
    Save each dialog's visible screen (vt100 text) as test fixtures. Read the `hooks`
    docs/config: event names, payload shape and delivery, and whether `-c hooks…` works
    without trust.
  - output: rewrite the PLAN.md Assumptions with the facts found, and decide the gate
    for tasks 5–7.
  - done: fixtures saved under `crates/octo-core/tests/fixtures/codex/`; the gate is decided in PLAN.md

- [ ] 2. Add a pure approval-prompt detector
  - edit: `crates/octo-core/src/prompt.rs` (new), `crates/octo-core/src/lib.rs:6-16`
  - contract: `pub fn codex_approval(screen: &str) -> Option<String>`. Returns a
    one-line summary (for example the command) when a dialog is visible. Returns `None`
    for an ordinary turn, or after the dialog is answered.
  - done: `cargo test -p octo-core prompt`

- [ ] 3. Keep the detected prompt on the pane (after: 2)
  - edit: `crates/octo-core/src/pane.rs`, `crates/octo-core/src/agent.rs`
  - read: `pane.rs:95-140`, `pane.rs:255-275`, `agent.rs:40-76`
  - contract: `AgentTracker::reports_only_turn_ends(&self) -> bool`. New field
    `PaneState.screen_prompt: Option<Activity>`, rescanned after `emulator.process`
    (throttled) in Codex panes only. `refresh` sets
    `info.activity = self.screen_prompt.clone()` instead of `None`. Report a change
    when the prompt appears or goes away.
  - done: `cargo test -p octo-core pane`

- [ ] 4. Engine: hold the queue at a Codex approval (after: 3)
  - edit: `crates/octo-core/src/engine.rs`
  - read: `engine.rs:1138-1170` (hook), `engine.rs:2321-2360` (codex test to copy)
  - contract: `Engine::hook` with `activity == None` keeps `screen_prompt`. New test
    `codex_queue_waits_out_an_approval_dialog`: a scripted pane prints the fixture
    dialog, so activity is Permission and the queue is held; the script clears the
    dialog, so the queue is delivered once.
  - done: `cargo test -p octo-core codex`

--- session cut: core -> hooks (tasks 5–7 only if task 1 opened the gate) ---

- [ ] 5. Inject Codex hooks alongside `notify`
  - edit: `crates/octo-core/src/profile.rs:98-124`
  - contract: the `AgentHooks::Codex` branch also emits the hooks config from task 1,
    with each event running `<octo> hook <Event>`. Keep the quoting tests passing; add
    `profile_codex_hooks_cover_turn_start`.
  - done: `cargo test -p octo-core profile`

- [ ] 6. Parse Codex hook events and payloads
  - edit: `crates/octo/src/hook.rs:25-37`, `hook.rs:123-177`
  - contract: map Codex's event names to `HookEvent::Working` or `HookEvent::Waiting`.
    Its permission event, if any, gives `ActivityKind::Permission`. Still drop
    title-turn payloads with the `has_rollout` check (hook.rs:76-95).
  - done: `cargo test -p octo hook`

- [ ] 7. Give hooked Codex panes the normal tracker
  - edit: `crates/octo-core/src/engine.rs:664-672`, `engine.rs:1401-1412`
  - contract: a pane whose command got the hooks config uses `AgentTracker::new`. A bare
    `codex`, or a custom command without hooks, stays `for_turn_end_hooks`. The screen
    scan stays on for every Codex pane. Update
    `codex_panes_are_the_ones_that_only_report_turn_ends`.
  - done: `cargo test -p octo-core codex`

## Fresh session
- [ ] 8. Write `docs/decisions/0048-codex-approvals.md` from `git diff` and PLAN.md,
  update `docs/agents.md:203-235` (Codex section), and move this plan to
  `docs/plans/archive/codex-tier2.md`
  - done: the ADR records what shipped, the hooks gate result and how it differs from
    the plan; Verify passes

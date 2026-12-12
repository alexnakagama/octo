# ADR 0034: New agent dialog

Status: Accepted, amended by [ADR 0038](0038-workspace-folder.md) (folder field)
Date: 2026-12-12

Amends [ADR 0005](0005-worktree-per-agent.md) (how the worktree is chosen in the
TUI), [ADR 0010](0010-initial-prompt.md) (the TUI now sends a prompt),
[ADR 0018](0018-manual-splits.md) ("new …" in the split picker) and
[ADR 0023](0023-welcome-and-dialogs.md) (spawn list and its keys).

## Context

The TUI could only start an agent with no task and the profile's name. Giving it
work meant waiting for it to come up and typing into its pane; naming it meant a
rename afterwards. The CLI already had `-p` (ADR 0010).

## Decision

`Ctrl-B c`, the welcome screen and the split picker's "new <profile>" rows open one
form: task, agent, name, worktree.

**Keys.**

- Enter starts from any field; Esc drops the form and its text.
- Ctrl-J, Alt-Enter and Shift-Enter add a line to the task. Ctrl-J is the hinted one
  because every terminal sends it.
- Tab/Shift-Tab and ↑/↓ change field, ←/→ change the agent, Space toggles the
  worktree while it has the focus.
- Ctrl-N starts the agent and keeps the form open with an empty task and name, to
  hand out several tasks. Ctrl-Enter isn't distinguishable in many terminals.
- `j`, `k`, `w`, `q` and `1`–`9` are no longer shortcuts here; they type. `Ctrl-B c`,
  Enter still starts the first agent.
- A paste keeps its lines in the task and is flattened into the name.

**Fields.**

- The name is suggested from the task (first words, lowercase, joined by `-`) until
  edited. With no task and no name, the request has none and the server uses the
  profile name.
- The worktree choice starts where the last sent form left it, off at first. It is
  client state, lost on detach.

**Layout.**

- Over panes it is a 64-column popup; with a split its title says which way. On the
  welcome screen it is drawn under the logo without a border, at most 60 columns.
- The task shows its last 6 rows. When height is short, blank rows go first, then
  the fields without the focus.

**Split picker.** "new <profile>" opens the form with that agent chosen, and the
split happens when the agent arrives. The picker lost its own `w` toggle.

**Failed starts.** The form comes back with everything in it, including its split,
if nothing else is open or the open form has no task and no name. Otherwise only the
error is shown.

The form is pure state in `octo-tui/src/spawn.rs`. `Mode` is `Copy`, so it lives in
`App.spawn`, as the reply box does. No protocol, daemon or dependency change.

## Consequences

- The task is not saved anywhere (ADR 0010), so a restored agent doesn't get it.
- Text is edited at the end only, like other octo inputs: no cursor movement.
- `shell` and config profiles get the task typed into the pane, so each line break
  may act as Enter. The TUI doesn't know a profile's prompt mode and doesn't warn.
- `ServerMsg::Error` doesn't say which request failed. An unrelated error while a
  start is pending can reopen the form although the agent starts.
- The form can't be clicked, as in [ADR 0014](0014-mouse-support.md).
- `claude -- <prompt>` was checked against the real agent with a multi-line prompt;
  `codex` was not installed, so it is still unchecked.

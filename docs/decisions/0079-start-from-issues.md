# ADR 0079: Start agents from GitHub issues

Status: Accepted
Date: 2026-12-18

Builds on [ADR 0027](0027-open-pull-request.md) (opening a pull request),
[ADR 0028](0028-pr-tracking.md) (pull request tracking) and
[ADR 0034](0034-new-agent-dialog.md) (the new agent form).

## Context

Much of an agent's work starts as a GitHub issue. Doing that by hand means copying
the issue into the task, naming the worktree and remembering to close the issue
from the pull request.

## Decision

Pick open issues in the UI (`Ctrl-B I`, or "New agents from issues" in the command
palette) or run `octo new --issue N`, and get one agent per issue, each in its own
worktree and prompted with the issue.

- **Read-only toward GitHub.** Only `gh issue list` and `gh issue view` run. octo
  never comments on, labels or assigns an issue.
- **The daemon builds the prompt** (`SpawnRequest.issue`), so the TUI and CLI share
  one path and the TUI never runs `gh`. `PROTOCOL_VERSION` 30 → 31.
- **The prompt** is the title, body, last 5 comments, URL and then the user's note
  (the task field, or `-p`). The body is cut at 20 000 characters and the issue
  text at 100 000 bytes, because it is one command line argument. Control
  characters other than line breaks and tabs are removed. Image links stay as they
  are.
- **Only agents that take the prompt as an argument can start on an issue.** A
  command after `--`, `shell` or any profile that has the prompt typed in is
  refused: others wrote that text, and typed into a shell its lines would run.
- **`ListIssues` and issue spawns run off the connection**, like `OpenPr`. The
  issue is fetched before the workspaces are locked for the spawn. If `gh` fails,
  no pane or worktree is created.
- **Names.** The pane is `issue-<N>-<title-slug>` (the slug is ASCII, at most 40
  characters) and the branch `octo/issue-<N>-<title-slug>`. `--name` replaces it.
- **The number stays on the pane** (`PaneInfo.issue`, `SavedPane.issue`), so it
  survives a daemon restart. The sidebar and overview show `#N` until there is a
  pull request, and the pull request octo creates ends with `Closes #N`.
- **The picker** lists up to 100 open issues and filters them in the client by
  number, title and labels. Space marks, Enter opens the new agent form with the
  issues attached, and submitting sends one `Spawn` per issue.

## Consequences

- Issue text reaches the agent without a preview, so anyone who can write on an
  issue can try to steer the agent.
- A pull request that already exists isn't edited, so it gets no `Closes #N`.
- Space can't be typed in the picker's filter.
- While the picker is loading, any error from the daemon is taken to be its own:
  errors don't say which request they answer.
- A failed issue spawn from the form only shows the error. The form isn't
  reopened, since reopening the wrong issue could start it twice.
- GitHub only, like pull requests. The phone view can't start from issues.

## Deviations from the plan

- Issue spawns are refused for custom commands and typed-prompt profiles.
- Control characters are removed and the whole issue text is capped, not only the
  body.
- In the form, the folder is fixed to the listed repository and the name is hidden,
  as well as the worktree being forced on. `Ctrl-N` starts and closes the form.
- The picker is `App.issues` with a unit `Mode::Issues`, because `Mode` is `Copy`.

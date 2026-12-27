# Agent setup

octo detects agent state with heuristics out of the box (ADR 0003). For exact
state, the agent reports it with `octo hook <event>`. octo sets this up itself for
Claude Code and [Codex](#codex); other agents need a line of config. Every octo pane sets
`OCTO_PANE_ID` and `OCTO_SOCKET`. Outside octo the hook does nothing and exits 0,
so it's safe to configure globally.

Events octo understands (case and separators don't matter):

| octo state | Event names                                                  |
|------------|--------------------------------------------------------------|
| working    | `working`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`    |
| waiting    | `waiting`, `Notification`, `PermissionRequest`, `Stop`, `Interrupt`, `agent-turn-complete` |
| idle       | `idle`, `SessionStart`                                       |

A `Notification` of type `idle_prompt` (Claude Code's reminder that it has been idle)
only ends a turn octo still takes for running, such as one you interrupted. It never
makes an idle agent wait again.

An agent stops waiting when you type, paste or click in its pane. If it only finished
its turn, moving the focus to its pane, or away from it, is enough; one that asks
something keeps waiting. Moving the mouse or turning the wheel over it changes nothing
([ADR 0088](decisions/0088-what-ends-a-wait.md)).

`SubagentStart` (Codex) and `SubagentStop` are also accepted. They only update the
[sub-agent list](#sub-agents) and leave the state as it is.

The `shell` profile is the exception: it isn't an agent, so going quiet means
idle, and output from full-screen programs (editors, pagers) is ignored. A bell
still means waiting. This also applies to an agent you start by hand inside a
shell: without [hooks](#manual-setup) it never shows as waiting unless it rings
the bell.

Once a pane receives any hook event, hooks take over from the heuristics for that
pane. [Codex](#codex) panes without hooks are the exception.

## Activity detail

Along with the state, `octo hook` sends one line about what the agent is doing, built
from the payload Claude Code or Codex pipes to the hook:

| Event                                              | Activity                                    |
|----------------------------------------------------|---------------------------------------------|
| `PreToolUse`                                       | `Edit\|Write\|Read <file>`, `Bash: <cmd>`, `Agent: <description>`, else the tool name |
| `Notification` (`permission_prompt`, or a message mentioning "permission") | the message, as a permission prompt |
| `Notification` (`elicitation_dialog`)              | the message, as a question                  |
| other `Notification`                               | the message                                 |
| `PermissionRequest` (Codex)                        | the command (else the description or tool name), as a permission prompt |
| `Interrupt` (Codex)                                | `Turn interrupted`                          |
| `Stop`, `agent-turn-complete`                      | `Turn finished`                             |
| anything else                                      | none (clears it)                            |

Text is cut to 80 chars. A state change also clears it. It shows in the tile header,
the sidebar (when entries have two lines, [ADR 0021](decisions/0021-ui-polish.md)),
the overview (`Ctrl-B o`), `octo ls` (`DOING` column and `--json`) and
notifications. Panes with a permission prompt come first in `Ctrl-B a` and `o`.
Agents without hooks show none.

The overview shows a card per agent with the end of its screen, without the input
box, and a list if the terminal is too small for cards. Move with the arrows or
`h`/`j`/`k`/`l`, then press Enter or click a card
([ADR 0026](decisions/0026-overview-cards.md)). Shells are left out, unless an agent
started by hand in one reports through its hooks.

Press `r` to reply to the selected agent. At a permission prompt, `1`/`2`/`3`
choose and `d` denies, without Enter (not in the list). Otherwise type one line and
press Enter. `Esc` cancels. After sending, the selection moves to the next waiting
agent ([ADR 0029](decisions/0029-overview-reply.md)). On a working agent the line is
[queued](#initial-prompt-and-octo-send) instead. Agents without hooks never
report a permission prompt, so check the card before pressing Enter: it could accept
one.

**Secrets:** tool input such as a Bash command is shown as is, so it also ends up in
desktop notifications, `OCTO_NOTIFY_BODY` and `octo ls`.

## Todo progress

`octo hook PostToolUse` also follows the agent's todo list, from Claude Code's
`TodoWrite`, `TaskCreate` and `TaskUpdate` calls. It shows as
`▰▰▰▱▱ 3/5 · Writing tests` on the overview cards and in the status bar (focused
pane), as `3/5` in the tile header (after the change stats `+12 −3 ▰▰▰▰▰`,
[ADR 0074](decisions/0074-diff-bar.md)), and in the `TODO` column of `octo ls` (`todos` in
`--json`). A finished list reads `✓ 5/5`. Parts that don't fit are left out.

Claude Code may leave these tools off (2.1.346 does with the 5.5 models), so octo turns
them on with `CLAUDE_CODE_ENABLE_TODO_TOOLS=1` in the `--settings` it passes. That
applies to every Claude session octo sets up, and overrides the same variable in your
user or project settings. Claude decides when a task is worth a list, so short ones may
show no progress; ask it to track its steps as tasks if you want one.

The list is cleared by a new conversation (such as `/clear`) and when the agent exits.
It isn't saved: after a daemon restart, updates to tasks created before it are ignored.
Agents without hooks show no progress
([ADR 0042](decisions/0042-todo-progress.md)).

## Token usage

The sidebar shows how full a Claude Code or Codex agent's context window is and the
session's tokens, as `62% · 120k`. Usage comes from the agent's own transcript, which
octo reads when a hook reports its `transcript_path`, so agents without hooks show none
([ADR 0067](decisions/0067-token-usage.md)).

The transcript doesn't record the size of the context window, so for Claude Code octo
gets it from Claude Code itself, through its status line. octo sets the status line of
the panes it starts to `octo statusline`. That command reports the window size and
Claude Code's `used_percentage`, then runs **your own status line** with the same input
and shows its output, so your status line looks the same as without octo. It is the one in your project's
`.claude/settings.local.json`, else `.claude/settings.json`, else
`~/.claude/settings.json` (or `$CLAUDE_CONFIG_DIR`). Its `padding` and
`refreshInterval` are copied from your user settings when the pane starts. Until the
first report, or if managed settings replace the status line, octo guesses the size
from the model. The gauge shows `used_percentage`, the same number Claude Code's own
status line shows, which counts toward auto-compact rather than the full window. Without
a report it falls back to tokens ÷ window size
([ADR 0069](decisions/0069-context-window-from-claude-code.md),
[ADR 0070](decisions/0070-context-percentage-from-claude-code.md)).

## Sub-agents

`octo hook` follows the sub-agents a Claude Code agent starts with its `Agent` (or
`Task`) tool, including those running in the background. When the sidebar has enough
spare rows for every agent's sub-agents, they are listed under their parent:

```
├ ⠋ Explore · find the hook pipeline
└ ⠋ Plan · design the change
```

Each parent shows at most three, then `└ +N more`. Clicking a row selects the parent.
When there isn't room for all of them, the sidebar shows `⑂2` (the count) instead, as
do the tile header and the overview; a narrow one may leave it out. `octo ls --json`
lists them as `subagents`; the rail and the `octo ls` table don't show them.

A sub-agent leaves the list when it finishes. The end of the parent's turn also drops
any that Claude Code no longer reports as running, and a new conversation or the
parent's exit clears the list. At most 16 are kept. Sub-agents started by another
sub-agent aren't listed, and neither is a finished one that is resumed with a follow-up
message. The list isn't saved across daemon restarts, and agents without hooks show
none ([ADR 0044](decisions/0044-subagent-tree.md)).

## Claude Code

Nothing to set up. When octo starts a pane from the `claude` profile, it passes
the hooks on the command line (`claude --settings '<json>'`) for `SessionStart`,
`UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Notification`, `Stop` and
`SubagentStop`. They call the same `octo` executable the daemon runs from. Your
settings files aren't
touched, and your own hooks keep working. If you already added `octo hook` to them,
you can leave it: reporting an event twice does no harm.

To turn this off, set `OCTO_AGENT_HOOKS=off` (or `0`, `false`). The daemon reads
it when it starts, so a running daemon has to be restarted with
`octo kill-server`, which stops its agents (the panes come back at the next start).

If your Claude Code settings have `disableAllHooks`, or managed settings have
`allowManagedHooksOnly`, the injected hooks are ignored and the pane falls back to
the heuristics.

### Resuming after a restart

When the daemon restarts, a Claude or Codex pane takes up its conversation again
(`claude --resume <id>`, `codex resume <id>`). The id comes from the hooks. Claude
Code pipes a JSON payload to each one, and `octo hook` forwards its `session_id`; it
waits at most 200 ms for the payload, reads at most 64 KiB, and carries on without an
id if there is none. Codex's hooks do the same; its `notify` passes the payload as an
argument, with a `thread-id` ([Codex](#codex)).

A pane starts a new conversation instead if no hook has reported an id, or if the
resumed agent fails within 2 seconds. A pane with a custom command is resumed only if
the command runs the profile's program and doesn't already say which conversation to
continue: `--resume`, `-r`, `--continue` or `-c` for `claude`, `resume` or `--last`
for `codex`.

Shell panes are restarted in the same directory, without their history.
To start with no panes at all, stop the daemon with `octo kill-server --forget`.

### Initial prompt and `octo send`

In the TUI, `Ctrl-B c` (and the welcome screen, and "new …" in the split picker)
opens a form with a task, an agent, a name, a folder and a worktree toggle. Enter
starts the agent on the task; Ctrl-N starts it and keeps the form open for the next
one. Ctrl-J (or Alt-Enter, Shift-Enter) adds a line to the task, Tab and ↑/↓ change
field, ←/→ change the agent, Space toggles the worktree and Esc cancels. The name is
suggested from the task until you edit it
([ADR 0034](decisions/0034-new-agent-dialog.md)).

The folder is where the agent starts: the focused pane's, else the workspace's, else
the one octo was launched from. A shell's folder follows its `cd` (Linux only), so
you can `cd` to a project and press `Ctrl-B c`. From an agent in its own worktree you
get the main repository. You can edit the folder: `~` is your home directory, a
relative path is inside the default, and Ctrl-U empties the field (or the name). A
folder that doesn't exist is an error
([ADR 0038](decisions/0038-workspace-folder.md)).

From the command line, `octo new claude -p "fix the failing test"` starts the agent
already working on a task. `-p` is octo's own flag and is not passed on to the agent.
The prompt is not saved, so a restored pane doesn't get it again. For the built-in
`claude` and `codex` profiles it is appended to the command as `-- <prompt>`; for
`shell`, config profiles and custom `-- cmd` commands it is typed into the pane right
after it starts, line breaks included, followed by Enter, so a program such as a shell
may run each line on its own.

`octo send <pane> "<text>"` types text into a running pane and presses Enter
(`--no-enter` skips it). `<pane>` is a pane id or a name; a name shared by several
panes is an error. It never starts the daemon.

`octo send --queue <pane> "<text>"` instead holds the text in the daemon and sends it
when the agent's turn ends (at once if it is already waiting or idle). Queued prompts
go out one per turn, never while a permission prompt is reported, and only to a program
that takes bracketed paste; shells are refused. In the TUI, `r` in the overview on a
working agent or `Ctrl-B e` queues one, and `Ctrl-B E` clears the queue; `✉ N` counts
what is waiting. The queue is lost if the daemon restarts. Agents without hooks don't
report permission prompts, so a queued prompt could be typed into one
([ADR 0046](decisions/0046-queued-prompts.md)). Codex's approval dialogs are also
[found on the screen](#codex).

### Manual setup

A pane with a custom command (`octo new -- claude …`) runs it unchanged, so it
only reports its state if you add the hooks yourself, in
`~/.claude/settings.json`:

```json
{
  "env": { "CLAUDE_CODE_ENABLE_TODO_TOOLS": "1" },
  "hooks": {
    "SessionStart":     [{ "hooks": [{ "type": "command", "command": "octo hook SessionStart" }] }],
    "UserPromptSubmit": [{ "hooks": [{ "type": "command", "command": "octo hook UserPromptSubmit" }] }],
    "PreToolUse":       [{ "hooks": [{ "type": "command", "command": "octo hook PreToolUse" }] }],
    "PostToolUse":      [{ "hooks": [{ "type": "command", "command": "octo hook PostToolUse" }] }],
    "Notification":     [{ "hooks": [{ "type": "command", "command": "octo hook Notification" }] }],
    "Stop":             [{ "hooks": [{ "type": "command", "command": "octo hook Stop" }] }],
    "SubagentStop":     [{ "hooks": [{ "type": "command", "command": "octo hook SubagentStop" }] }]
  }
}
```

For the real [context window size](#token-usage), also set the status line to
`octo statusline`, with your own status line command as its argument if you have one:

```json
"statusLine": { "type": "command", "command": "octo statusline 'bash ~/.claude/statusline.sh'" }
```

[Todo progress](#todo-progress) needs `PostToolUse` without a `matcher`, or with one
that covers `TodoWrite`, `TaskCreate` and `TaskUpdate`. It also needs the `env` entry
above if your Claude Code [leaves those tools off](#todo-progress).

The [sub-agent list](#sub-agents) needs `SubagentStop`, so add it if you set up the
hooks before octo had the list; without it, a background sub-agent stays listed until
the parent's turn ends. `PreToolUse` and `PostToolUse` also have to cover `Agent` and
`Task`.

## Codex

Nothing to set up. When octo starts a pane from the `codex` profile, it passes Codex's
hooks and the `notify` setting as `-c` overrides on the command line, along with the
trust hashes that let those hooks run without a review. Your `config.toml` gets no
hooks or trust entries from octo, and hooks of your own still run. `OCTO_AGENT_HOOKS=off`
turns this off, as for Claude Code.

The hooks report the start of a turn, tool calls, approval requests, the end or
interruption of a turn, and the start and end of sub-agents
([ADR 0049](decisions/0049-codex-todos-subagents.md)).

**[Todo progress](#todo-progress)** follows Codex's `update_plan` tool. The models tried
don't offer it by default, and octo doesn't turn it on. To get progress, add this to
`~/.codex/config.toml`:

```toml
[tools.update_plan]
enabled = true
```

**[Sub-agents](#sub-agents)** are listed by their type only, such as `default`. One leaves
the list when it finishes or is closed with `close_agent`; the end of the parent's turn
drops none. One stopped with `interrupt_agent` stays listed until a new conversation or
Codex exits, and a finished one that is given more work isn't listed again.

A sub-agent's own tool calls and plan don't change its parent's pane. Its approval requests
do, since the dialog opens there; after you answer, the pane can read waiting until the
parent's next report, and a queued prompt may be sent then.

While in octo, the override hides a `notify` of your own in `config.toml`; your file
isn't touched. Checked with codex-cli 0.177.4, whose `--help` marks `-c` as
deprecated.

**If Codex opens on `Hooks need review`**, either it no longer accepts octo's trust
hashes (probably after an update) or a hook of your own is new or changed. The pane
shows a `Hooks need review` permission prompt and queued prompts wait, but text you
type or `octo send` still reaches the screen. If octo's hooks are the cause, set
`OCTO_AGENT_HOOKS=off` and restart the daemon.

### Approval dialogs

In every Codex pane, hooked or not, octo also looks for an approval dialog on the
visible screen (run a command, edit files, grant permissions, network access, input to
a terminal), and for the `Hooks need review` screen. While one is there, the pane shows a permission prompt and queued prompts
wait. A dialog Codex has reworded isn't found, and the network one has not been tested
against a real screen. Other screens, such as a reply from the overview, are not
guarded.

### Without hooks

A `codex` you run as a custom command gets no hooks, only what you set up yourself.
With `notify`, it reports the end of a turn but not the start. So once you type after
such a report, octo judges the pane by its output again until the next one: working
while it prints, waiting when it goes quiet. A turn that stays quiet then shows as
waiting before it has ended. To set it up, add this to `~/.codex/config.toml`:

```toml
notify = ["octo", "hook", "agent-turn-complete"]
```

### Ignored reports

Codex also reports on the request that names the conversation. `octo hook` ignores a
Codex payload whose conversation has no `-<id>.jsonl` file under
`${CODEX_HOME:-~/.codex}/sessions`, so if Codex saves conversations elsewhere or under
another name, every report is dropped.

## Other agents

Anything that can run a command on an event can call `octo hook working|waiting|idle`.
Without hooks, the heuristics apply: recent output means working; quiet after
output, or a bell, means waiting (`shell` panes differ, see the top of this page).

## Searching scrollback

In scroll mode (prefix `[`), `/` searches the focused pane's history as you type.

| Key     | Action                                                             |
|---------|--------------------------------------------------------------------|
| `/`     | start a search                                                     |
| `Enter` | keep the search                                                    |
| `n`/`N` | older / newer match, wrapping around                               |
| `Esc`   | while typing, go back to where you were; after, clear, then leave  |
| `q`     | leave scroll mode (while typing, it is part of the search)         |

The first match is the nearest one at or above the bottom of the view. Case matters
only if the query has an uppercase letter; there is no regex. A match split across a
wrapped row isn't found. A full-screen program has no history, so only what it shows
is searched.

## Copying text

Drag with the left button inside a pane to select its text, and release to copy it.
The selection stays inside that pane: the sidebar, headers and other splits are never
included. Drag past the top or bottom edge, or turn the wheel, to select more than
fits on screen. A key cancels (Esc does nothing else).

If the program in the pane uses the mouse itself (`vim` with `:set mouse=a`), the drag
goes to it. Enter scroll mode first (prefix `[`) to select there. With `mouse = false`,
selecting works only in scroll mode.

octo writes the text to the clipboard with OSC 52, which also works over SSH, and runs
`pbcopy`, `wl-copy`, `xclip` or `xsel` if there is one. Neither reports failure. If
nothing arrives over SSH or inside tmux, check that your terminal (or tmux's
`set-clipboard`) allows OSC 52.

## Opening links

Ctrl+click an `http` or `https` URL in a pane to open it in your browser, even if the
program in the pane uses the mouse. With `--host` it opens on your machine. If octo
itself runs where there is no display, such as inside an SSH login, the URL is copied
instead. Only a URL written out on screen works, not a link behind other text, and one
that the program broke into lines itself opens only up to the break. With
`mouse = false`, links are left to your terminal.

## Reviewing changes

On a pane with a worktree, prefix `v` shows what the agent changed, new files
included. You can comment on lines and send every comment to the agent as one prompt.

| Key                                  | Action                                          |
|--------------------------------------|-------------------------------------------------|
| `j`/`k`, arrows, PgUp/PgDn, `g`/`G`  | move the line cursor                            |
| `]` / `[`                            | next / previous file                            |
| `v`                                  | mark the file as viewed, or take the mark back  |
| `f`                                  | hide or show the file panel                     |
| `Space`                              | start or drop a range, within one hunk          |
| `c`                                  | comment, or edit the comment ending on the line |
| `x`                                  | delete that comment                             |
| `s`                                  | send the comments                               |
| `R`                                  | refresh the diff                                |
| `m`                                  | merge                                           |
| `Esc` / `q`                          | drop the range or close / close                 |

Each file starts with a bar with its path and added and removed lines, which also says
if it is new, deleted or renamed. Lines are numbered as in the new file, removed ones
as in the old one, and `⋯` starts a hunk. Changed lines are tinted, and the words that
differ are bold; the `default` theme colors the text instead of tinting.

With two or more changed files and at least 90 columns, a panel beside the diff lists
them by directory, with their added and removed lines and comment counts. It
highlights the file the cursor is in; click a file to jump to it.

A viewed file folds to one row, and the cursor moves on to the next file you haven't
viewed. The mark is kept like a comment (see below), and dropped if a refresh finds
the file's changes are different.

A commented line has a `●` in the left column. Comments are kept when you close the
diff, until you send them, close the pane or detach. After a refresh they follow their
code; one whose code is gone is marked outdated and still sent.

octo pastes the review and then presses Enter. It refuses while the agent is showing a
permission prompt or has exited, or if the program doesn't accept pasted text. In a
shell it only pastes, and you press Enter. Anything already typed in the agent's input
box is sent with the review. Agents without hooks don't report permission prompts, so
check the screen before sending to one.

### Updating from the base branch

Prefix `u` merges the branch the worktree started from into it, committing
uncommitted work first. The local branch is used: nothing is fetched. The sidebar
shows `↓N` when the worktree is N commits behind. Updating is refused while the agent
is working or has exited.

If the merge conflicts, the files stay conflicted in the worktree, the sidebar shows
`conflict`, and octo asks whether to send them to the agent (same rules as a review;
a shell pane only gets the file names). Press `u` to be asked again. To give up, run
`git merge --abort` in the worktree. When `m` hits a conflict, it leaves your checkout
as it was and offers the update.

### Overlapping changes

octo warns when two worktrees on the same base branch change the same files, before
either is merged. Committed, uncommitted and new files count, and a rename counts as
both names. The marks can be a couple of seconds behind:

| Where                | Mark                                                      |
|----------------------|-----------------------------------------------------------|
| sidebar              | `⚠3`: three of this agent's files are changed elsewhere too |
| overview (prefix `o`) | the agent sharing the most files, and some of their names |
| diff (prefix `v`)    | `⚠` on the shared files in the file panel                 |

`octo ls --json` lists them as `overlaps`. A warning isn't a conflict, as the two may
have changed different parts of a file, and nothing is blocked. An agent whose pull
request is merged no longer counts. Lockfiles are ignored; see `overlap_ignore` under
[Configuration](#configuration) ([ADR 0039](decisions/0039-overlap-warnings.md)).

### Opening a pull request

Prefix `P` asks for a title, commits uncommitted work, pushes the branch and opens a
GitHub pull request. It needs the [`gh` CLI](https://cli.github.com), logged in
(`gh auth login`), and a remote that is the repository the PR targets. Press `P` again
to push new commits to the same PR; the sidebar shows its number as `#N`. Pushing is
refused while the agent is working or has exited, and is never forced.

**Secrets:** everything not ignored is committed and pushed, new files included. Check
the diff (`v`) first.

git and `gh` can't ask for a password here, and use the environment the daemon started
with. If authentication fails after `SSH_AUTH_SOCK` or `GH_TOKEN` changed, restart it
with `octo kill-server`, which stops its agents (the panes come back at the next
start). Merging (`m`) or discarding (`X`) the pane leaves the PR open on GitHub.

### Following a pull request

octo asks GitHub about each PR once a minute, until it's merged, and marks its number:

| Shown                    | Meaning                         |
|--------------------------|---------------------------------|
| `#7…`                    | checks pending                  |
| `#7✓`                    | checks passing                  |
| `#7✗`                    | a check failed                  |
| `#7±`                    | changes requested               |
| `#7 merged`, `#7 closed` | merged, or closed without merge |
| `#7`                     | no checks, or not known yet     |

A failed check (once none is pending) or a request for changes on the latest commit, by
someone with write access, [notifies you](#notifications) and puts the pane in
`Ctrl-B a` after the waiting agents. It stays out of that queue while the agent is
working or has exited.

Prefix `f` follows up on the focused pane's PR:

- **In trouble:** shows the prompt octo would send, with the end of the failing GitHub
  Actions logs and the unresolved review comments. Scroll with `j`/`k`, PgUp, PgDn,
  `g`/`G` or the wheel; `Enter` sends it (same rules as a
  [review](#reviewing-changes)), `Esc` or `q` cancels.
- **Merged:** asks to clean up, which closes the agent and deletes the worktree and
  branch. Refused if the agent is working, the worktree has uncommitted changes, or it
  has commits the PR doesn't; `X` discards it anyway.
- Otherwise it says where the PR stands.

**Untrusted text:** CI logs and review comments are written by others, and comments can
come from anyone. Read the preview before sending: it can contain instructions aimed at
your agent.

If the mark never appears, check that your `gh` token can read checks; the daemon logs
failed polls only at debug level.

## Scripting

Scripts can drive panes and block until an agent finishes:

```sh
octo new -n fix -p "fix the failing test" claude
octo wait fix --change --timeout 10m    # exit 0 when waiting/idle
case $? in 2) echo timed out;; 3) echo agent exited;; esac
octo capture fix --lines 40             # last 40 lines of the screen
octo diff fix                           # the worktree's changes
octo ls --json | jq '.[] | select(.state == "Waiting") | .name'
```

- `octo wait <pane> [--until working,waiting,idle,exited] [--change] [--timeout 30s]`
  defaults to `waiting,idle`. Exit codes: 0 reached, 1 error or pane closed,
  2 timeout, 3 pane exited (and `exited` wasn't a target).
- Use `--change` right after `send`, or the wait returns at once because the pane
  is still in its old state.
- `octo capture` prints the visible screen; `--scrollback` adds history.
- Without hooks the `waiting` state is a guess (quiet after output), so `wait`
  can return while an agent is still thinking.
- A `wait` that times out or is interrupted leaves a small task in the daemon
  until the state matches or the pane closes.

## Notifications

When a pane you aren't looking at starts waiting, the attached UI rings the
terminal bell, sends a desktop notification (`<pane name> is waiting`, or `<pane name>: <activity>` when the agent reported one) and shows
the same message in a toast at the top right; click it to go to the pane. A pane you
aren't focused on that exits shows a toast too, without the bell or a desktop
notification. The focused pane never notifies, even if the
terminal window itself is in the background. Panes already waiting when you attach
don't notify either. Each pane notifies at most once every 10 seconds, because the
heuristics can flip between waiting and working.

A [pull request in trouble](#following-a-pull-request) notifies too
(`<pane name>: CI failed on PR #7` or `<pane name>: changes requested on PR #7`), once
when the trouble appears, without the 10-second limit. A PR still failing after a
daemon restart notifies again.

Pick the style with `--notify <style>` or `OCTO_NOTIFY`:

| Style              | Sends                  | Use with                              |
|--------------------|------------------------|---------------------------------------|
| `osc777` (default) | bell + OSC 777         | VTE (Ptyxis, GNOME Terminal), foot, Ghostty, WezTerm |
| `osc9`             | bell + OSC 9           | iTerm2, Windows Terminal              |
| `bell`             | bell only              | anything else                         |
| `off`              | nothing (toast only)              |                            |

Inside tmux, desktop notifications are swallowed and only the bell gets through.
octo doesn't wrap its sequences for passthrough yet, so setting tmux's
`allow-passthrough` doesn't change this.

### While detached

When no UI is attached to the session, the daemon notifies you itself: when a pane
starts waiting, it sends a desktop notification (`octo`: `<pane name> is waiting`)
with `notify-send` on Linux or `osascript` on macOS. As in the UI, each pane
notifies at most once every 10 seconds. A pane that is already waiting when you
detach doesn't notify. Pull request trouble that appears while you're detached is
announced the same way.

`OCTO_NOTIFY_CMD` changes this. `--notify` and `OCTO_NOTIFY` only affect the
attached UI.

| `OCTO_NOTIFY_CMD`          | When there is something to tell   |
|----------------------------|-----------------------------------|
| unset or blank             | desktop notification              |
| `off`, `0`, `false`        | nothing                           |
| anything else              | runs it with `sh -c`              |

Your command gets these environment variables:

| Variable            | Value                     |
|---------------------|---------------------------|
| `OCTO_NOTIFY_PANE`  | pane id                   |
| `OCTO_NOTIFY_NAME`  | pane name                 |
| `OCTO_NOTIFY_STATE` | the agent's state: `waiting`; for a pull request, any state |
| `OCTO_NOTIFY_TITLE` | `octo`                    |
| `OCTO_NOTIFY_BODY`  | `<pane name> is waiting`, `<pane name>: <activity>`, or the pull request message |

For example:

```sh
export OCTO_NOTIFY_CMD='echo "$OCTO_NOTIFY_BODY" >> ~/octo-waiting.log'
```

The command's output is discarded, and it is killed after 5 seconds.

The daemon reads `OCTO_NOTIFY_CMD` when it starts, from the environment of whatever
started it (usually your first `octo`). After changing it, restart the daemon with
`octo kill-server`, which stops its agents (the panes come back at the next start).

Failures only show up in the daemon log. In particular, `notify-send` needs a D-Bus
session, so a daemon started over SSH or from a TTY may not be able to show desktop
notifications. A missing notifier program is logged only once.

## Configuration

octo reads `$XDG_CONFIG_HOME/octo/config.toml` (fallback
`~/.config/octo/config.toml`). Without the file, everything keeps its default.

```toml
prefix = "C-a"              # C-<char> or C-Space (default: C-b)
notify_cmd = "notify-send"  # same values as OCTO_NOTIFY_CMD
agent_hooks = true          # false is the same as OCTO_AGENT_HOOKS=off
sidebar_order = "created"   # "created" (default): flat list; or "attention": grouped by state
theme = "tokyo-night"       # colors of octo's UI (default: "default")
nerd_font = false           # powerline status line; needs a Nerd Font
overlap_ignore = ["Cargo.lock", "dist/"]  # replaces the default list; [] ignores nothing

[[profile]]
name = "claude"             # same name as a built-in: replaces it
command = ["claude", "--model", "opus"]
hooks = "claude"            # "none" (default), "claude" or "codex"
prompt = "argument"         # how `-p` is delivered: "argument" or "typed" (default)
env = { FOO = "bar" }

[[profile]]
name = "aider"              # new name: added to the end of the menu
command = ["aider"]

[web]                       # the phone view
enabled = true              # default false: on as soon as the daemon starts
port = 7878                 # default; 0 picks a free port
bind = "0.0.0.0"            # default, every interface; must be an IP address
reply = false               # default; true lets the page type into agents
spawn = false               # default; true (with reply) lets the page start agents

[themes.mine]               # a theme of your own, picked as "mine"
extends = "nord"            # the preset to start from (default: "default")
base = "#101014"            # background of the sidebar and overlays
text = "#e6e6e6"            # main text
muted = "#8a8a99"           # secondary text
tab = "#a0a0b0"             # a workspace in the bar that isn't current
border = "#3a3a48"          # sidebar edge and split dividers
accent = "#ff8800"          # highlights
on_accent = "#101014"       # text on an accent or state-colored background
status_bg = "#181820"       # status line
surface = "#1c1c24"         # workspace bar and unfocused pane headers
selection = "#2c2c3a"       # focused sidebar entry and selected menu row
surface_focused = "#262633" # focused pane header
starting = "#7aa2f7"        # agent states
working = "#e0af68"
waiting = "#f7768e"
idle = "#9ece6a"
ok = "#9ece6a"              # successful exit and added lines
error = "#f7768e"           # failed exit and removed lines
warn = "#e0af68"            # warnings

[themes.mine.syntax]        # code in the diff view
keyword = "#bb9af7"
string = "#9ece6a"
comment = "#6b7089"
number = "#ff9e64"
type = "#2ac3de"
function = "#7aa2f7"
```

- `layout` and `max_tiles` are still accepted but ignored; split with prefix `|` or `-`
  ([ADR 0018](decisions/0018-manual-splits.md)).
- Right-click an agent in the sidebar or on its title bar, or a workspace in the bar,
  for a Rename/Close menu; an agent's also has Pin or Unpin (`p`). Close asks for a
  `y` first (prefix `x` doesn't).
- Rename an agent with prefix `r` (the prompt starts with its current name) or
  `octo rename <pane> <name>`. The name is saved with the pane and survives a restart.
  Agents are renamed in the sidebar and workspaces (prefix `,`) in the bar; a dialog
  asks instead when the entry isn't on screen.
- A workspace created without a name takes the name of the git repository its panes
  are in, and follows a shell's `cd` into another one. Renaming it stops that. `main`
  and workspaces you named are never renamed
  ([ADR 0038](decisions/0038-workspace-folder.md)).
- Prefix `g` lists every workspace with its agents and shells; Enter (or a click)
  goes to the selected one.
- Prefix `:` opens the command palette: type to filter agents, workspaces and
  commands, move with ↑/↓ (or Ctrl-N/Ctrl-P, or the wheel) and press Enter, or
  click. With nothing typed, Enter goes to the agent that most needs you. "Close
  agent" asks for a `y` first ([ADR 0031](decisions/0031-command-palette.md)).
- The sidebar lists agents in creation order. The glyph before each name shows its
  state. When the agent needs you it shows why: `!` it wants permission, `?` it asks
  something, `●` it finished its turn (or gave no reason), `⇡` its pull request is in
  trouble ([ADR 0095](decisions/0095-attention-glyphs.md)). Prefix `S`
  toggles to a list grouped under NEEDS YOU, WORKING and QUIET
  ([ADR 0032](decisions/0032-grouped-sidebar.md)); `sidebar_order` sets the starting
  one.
- Every entry has two lines, whatever its state and whether it is selected; when they
  don't fit, every entry has one. The second says what the agent is doing, or the folder
  a shell is in ([ADR 0098](decisions/0098-equal-sidebar-entries.md)).
- Prefix `*` pins the focused agent or shell, and unpins it. Pinned ones come first in
  their workspace whatever their state: marked `⚑` in the flat list, under a PINNED
  heading in the grouped one. They can be dragged among themselves only. The pin is
  saved with the pane and survives a restart. "Oldest waiting" (prefix `a`), the
  overview, the board and the phone view ignore it
  ([ADR 0094](decisions/0094-sidebar-pin.md)).
- Prefix `s` shrinks the sidebar to a 5-column rail with each agent's state and the
  group counts, and back. Terminals under 70 columns always get the rail, and under
  45 neither is drawn. Agents in the rail can be clicked and right-clicked; if they
  don't all fit, only the counts are shown ([ADR 0033](decisions/0033-slim-sidebar.md)).
- Prefix `t` lists the themes and previews the selected one. Enter (or a click)
  applies it and saves it as `theme`; Esc goes back. Your own themes come after the
  presets, under `custom`, and `✓` marks the saved one. Opening the list reads
  `[themes]` again, so you can edit a color and see it without detaching; if the file
  is invalid, the old themes stay and a toast says why. Picking a theme writes only the
  `theme` key: comments and formatting are kept, and the file is created if missing.
  If saving fails, a toast says why and the theme lasts until you detach
  ([ADR 0020](decisions/0020-theme-picker.md)).
- `theme` is one of `default`, `octo`, `catppuccin-mocha`, `catppuccin-latte` (light),
  `tokyo-night`, `gruvbox-dark`, `rose-pine`, `rose-pine-dawn` (light), `nord`,
  `kanagawa`, `everforest-dark` or the name of one of your own. It colors octo's bars,
  sidebar, headers, menus and diff view, not what the agents print. All but `default`
  need a truecolor
  terminal; without one their colors are approximated or wrong.
- `[themes.<name>]` defines a theme: a preset (`extends`) with some colors changed.
  Every key in the example above is optional, and colors are `#rrggbb`. Custom themes
  can't extend each other or take a preset's name. On `default`, which has no syntax
  colors, setting one turns highlighting on and the others use `text`. Low contrast
  isn't checked ([ADR 0099](decisions/0099-custom-themes.md)).
- `overlap_ignore` lists files that don't count as
  [overlapping](#overlapping-changes). An entry without `/` matches a file name
  anywhere; with one, it is a path from the repository's root and everything below it.
  There are no globs. The default is the lockfiles `Cargo.lock`, `package-lock.json`,
  `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `uv.lock`, `poetry.lock`,
  `Gemfile.lock`, `composer.lock` and `go.sum`. An empty entry is an error.
- `[web]` serves a page with every agent's state and the last lines of its
  screen. Prefix `W` shows its URL and QR code, and `t` there turns it on or off until
  the daemon restarts. It is plain HTTP and the token is in the URL: anyone who can read
  the network's traffic can read both. Use it only on a network you trust, or set `bind`
  to a Tailscale address. To replace the token, delete `<session>.web-token` from
  `~/.local/state/octo/` (or `$XDG_STATE_HOME/octo/`), then turn the page off and on
  ([ADR 0051](decisions/0051-phone-view.md)).
- Each Claude Code or Codex agent on the page shows how full its context is, once known:
  a bar and a percentage, warning from 80% and red from 95%. From 80%, a device that can
  reply also gets a `/compact` chip in the agent view. It takes a second tap, as
  compacting can't be undone; while the agent works, it is queued until the turn ends.
  The percentage can stay high until the agent reports again
  ([ADR 0081](decisions/0081-phone-context-gauge.md)).
- The page only reads unless `reply = true`. Then, under an agent's open screen tail,
  you can send it a prompt (queued until its turn ends) or answer its permission prompt
  with 1, 2, 3 or Deny. Shells and exited agents get no box. **Anyone with the URL can
  then run commands on your computer through your agents**
  ([ADR 0052](decisions/0052-phone-reply.md)).
- When a waiting agent shows a numbered menu (a question, a plan approval, a permission
  prompt), the page lists its options as buttons instead, plus Cancel (Esc). A tap picks
  the option, unless the menu has changed since. Options above 9 can't be picked and
  multi-select menus aren't detected. The 1, 2, 3 keys appear only at a permission prompt
  with no detected menu; check the screen first, as 3 isn't always "No"
  ([ADR 0057](decisions/0057-phone-menu-choice.md)).
- With `spawn = true` and `reply = true`, devices paired as can-reply get a
  "+ New agent" button that starts a configured profile (not `shell`) on a prompt, in an
  existing workspace and without a worktree
  ([ADR 0062](decisions/0062-phone-spawn.md)).
- Profiles are added to the built-ins. A request's own `env` wins over a profile's.
- Precedence: `OCTO_NOTIFY_CMD` and `OCTO_AGENT_HOOKS` win over the file.
- `C-[`, `C-m` and `C-i` are not valid prefixes (they are Esc, Enter and Tab).
- An invalid file (bad TOML, unknown key, empty name or command, duplicate profile,
  bad prefix, unknown theme, a broken `[themes]` table) makes `octo` print the error and exit. `octo hook` and
  `octo kill-server` ignore the file.
- Settings are read once at startup. The daemon uses the profiles, notifier,
  hooks, `[web]` and `overlap_ignore` settings it started with, so after changing them run `octo kill-server`
  (the panes come back at the next start). A new `prefix` or `theme` edited by hand
  applies the next time you attach.
- If a saved pane's profile is no longer in the file, that pane isn't restored (the
  daemon logs it); the others are.

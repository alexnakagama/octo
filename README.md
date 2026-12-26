<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-v2-dark.svg">
    <img src="assets/logo-v2-light.svg" alt="octo" width="480">
  </picture>
</p>

<p align="center">
  <b>A terminal multiplexer for coding agents.</b><br>
  Run Claude Code, Codex and shells side by side, and see at a glance which one needs you.
</p>

<p align="center">
  <a href="https://github.com/alexnakagama/octo/actions/workflows/ci.yml"><img src="https://github.com/alexnakagama/octo/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <a href="https://github.com/alexnakagama/octo/releases/latest"><img src="https://img.shields.io/github/v/release/alexnakagama/octo" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS-informational" alt="Linux and macOS">
  <img src="https://img.shields.io/badge/rust-1.88%2B-orange" alt="Rust 1.88 or newer">
</p>

https://github.com/user-attachments/assets/7a4e6e00-578d-4dba-bfe2-d25c1ce0851f

---

An octopus has many arms, and each one is partly on its own. That is the idea:
several agents working in parallel, one head keeping track of them.

Agents run in a background daemon, so closing the terminal doesn't stop them.
The UI shows what each one is doing, and each can work in its own git worktree,
so they don't overwrite each other's files.

## Contents

- [Features](#features)
- [Install](#install)
- [Quick start](#quick-start)
- [Agent states](#agent-states)
- [Keys](#keys)
- [Reviewing and shipping work](#reviewing-and-shipping-work)
- [Command line](#command-line)
- [Remote sessions](#remote-sessions)
- [Configuration](#configuration)
- [How it works](#how-it-works)
- [Known limits](#known-limits)
- [Development](#development)
- [License](#license)

## Features

**Watching agents**

- Live state for every agent: working, waiting for you, idle or exited.
- A glyph in the sidebar and board for why an agent needs you: `!` permission, `?` a
  question, `●` a finished turn (or no reason given), `⇡` pull request trouble.
- One line on what it is doing, such as `Edit src/pane.rs` or a permission prompt.
- How far an agent is through its todo list, such as `2/5` (Claude Code), in the
  sidebar and the overview.
- How full an agent's context window is, as a thin line such as `━━━╌╌ 62%` (Claude Code
  and Codex), in the sidebar, the overview and the phone view.
- A brief glow when an agent starts waiting, finishes or fails.
- A one-line count of agents by state at the bottom of the sidebar (shown when there
  is room).
- An **attention queue**: one key jumps to whoever has waited longest.
- An **overview** with a card per agent. Reply or answer a permission prompt from there.
- A **board** (prefix `B`) of agents by where their work stands: working, needs you,
  ready to review, PR open and merged. Cards move by themselves.
- A **file view** (prefix `F`) of the files being changed, which agents are on each
  and how long ago.
- Desktop notifications, also while you are detached.
- A **while you were away** list on reattaching: turns each agent finished, who is
  waiting or exited, files touched and pull request changes.
- **Catch me up** (prefix `b`) on one agent: what you last asked, what it did since,
  what it said and what it needs now. Read from its own transcript, with no model call
  (Claude Code and Codex).

**Working in parallel**

- Detach and reattach; agents keep running.
- An empty workspace shows the folder, branch, changed files and open issues (as
  width allows), and warns when `git`, `gh` or the chosen agent isn't ready.
- A git **worktree and branch per agent**, on request.
- Start agents **from GitHub issues**, one per issue, each in its own worktree.
- A warning when two agents' worktrees change the same files.
- Restart or resume an exited agent in place, with the same name and worktree.
- Workspaces, manual splits, zoom and a grouped sidebar. Drag an agent in the
  sidebar to set its order (in the "created" sort), or a workspace in the bar.
  Drag the sidebar's edge to resize it, double-click it to reset.
- Pin an agent or shell (`Ctrl-B *`) to keep it at the top of its workspace's
  sidebar, whatever its state.
- `cd` to a project in a shell and new agents start there (Linux).
- Sessions survive a daemon restart, and Claude resumes its conversation.
- The computer doesn't go to sleep by itself while agents work.

**Finishing the job**

- Review an agent's diff, comment on lines and send the comments back as one prompt.
- Squash-merge, update from the base branch, or discard.
- Open a GitHub pull request, follow its checks and send failures back to the agent.

**Terminal comforts**

- Mouse support, Ctrl+click to open links, scrollback search and copy over SSH (OSC 52).
- [Remote sessions](#remote-sessions): the UI here, the agents on another machine.
- Command palette, eleven themes and [your own](#configuration).
- A scriptable CLI: `new`, `send`, `wait`, `capture`, `diff`, `ls --json`.

## Install

### Requirements

| Needed for            | Tool                                                  |
|-----------------------|-------------------------------------------------------|
| Running agents        | The agent's own CLI (`claude`, `codex`) on your `PATH` |
| Worktrees and review  | `git`                                                 |
| Issues, pull requests | [`gh`](https://cli.github.com), logged in             |

Linux is the primary platform. macOS should work.

### Prebuilt binary

Each [release](https://github.com/alexnakagama/octo/releases/latest) has archives
for x86_64 and aarch64, on Linux (static) and macOS.

```sh
VERSION=v0.22.2
TARGET=x86_64-unknown-linux-musl   # or aarch64-unknown-linux-musl,
                                   #    x86_64-apple-darwin, aarch64-apple-darwin
curl -LO "https://github.com/alexnakagama/octo/releases/download/$VERSION/octo-$VERSION-$TARGET.tar.gz"
tar -xzf "octo-$VERSION-$TARGET.tar.gz"
install -Dm755 "octo-$VERSION-$TARGET/octo" ~/.local/bin/octo
```

On macOS, `install` has no `-D`: run `mkdir -p ~/.local/bin` and then
`install -m755`. Each release also has a `SHA256SUMS` file.

### From source

With Rust 1.88 or newer:

```sh
cargo install --git https://github.com/alexnakagama/octo --locked octo
```

## Quick start

```sh
cd your-project
octo
```

This starts the daemon if it isn't running and opens the UI. Then:

1. Press `Ctrl-B c`. Write a task, pick an agent, choose whether it gets its own
   worktree, and press Enter.
2. Start as many more as you like. `Ctrl-N` in the form starts one and keeps the
   form open.
3. Press `Ctrl-B a` to jump to the agent that has waited longest.
4. On an agent with a worktree, press `Ctrl-B v` to review what it changed.
5. Press `Ctrl-B d` to detach. Run `octo` again to come back.

To stop the daemon and every agent, press `Ctrl-B q` or run `octo kill-server`.
The panes come back at the next start.

## Agent states

| State   | Meaning                                  |
|---------|------------------------------------------|
| working | The agent is busy                        |
| waiting | It needs you: a question, a permission prompt or a finished turn |
| idle    | Nothing going on                         |
| exited  | The process ended                        |

An agent stops waiting when you type, paste or click in its pane. If it only finished
its turn, moving the focus to or away from it is enough. Moving the mouse or turning
the wheel over it changes nothing.

**Claude Code** and **Codex** need no setup: octo passes the hooks on the command
line, and your settings files aren't touched. See [Codex](docs/agents.md#codex) for
what it reports.

**Other agents** are judged by their output (recent output means
working, quiet or a bell means waiting). For exact state, have them call
`octo hook working|waiting|idle`. See [Agent setup](docs/agents.md).

## Keys

Press the prefix, `Ctrl-B`, then a key. The menu in the UI lists them all, and
`Ctrl-B :` opens a command palette.

`Ctrl-↑` and `Ctrl-↓` switch to the previous or next agent without the prefix.
Agents don't receive these two keys.

On an exited agent that shows its summary card, `r` restarts it in place (Claude
resumes its conversation) and `R` starts a new conversation. Neither needs the
prefix. "Restart agent" in the command palette does the same as `r`.

If you reattach after 5 minutes or more and something happened, the "While you were
away" list opens: `j`/`k` or the arrows choose, `Enter` jumps to the agent and `Esc`
closes. "While you were away" in the command palette opens it again. The daemon
collects it only while no client is attached, and loses it if it restarts.

| Agents                       |     | Splits and workspaces       |       |
|------------------------------|-----|-----------------------------|-------|
| New agent                    | `c` | Split right / down          | `\|` `-` |
| Rename / close               | `r` `x` | Unsplit / zoom          | `0` `z` |
| Next / previous              | `n` `p` | Move / resize           | arrows / Shift-arrows |
| Oldest waiting               | `a` | New workspace               | `C`   |
| Go to any agent              | `g` | Rename / close workspace    | `,` `&` |
| Overview                     | `o` | Switch workspace            | `1`–`9`, `(` `)` |
| Help (every key)             | `?` |                             |       |
| New agents from issues       | `I` |                             |       |
| Catch me up                  | `b` |                             |       |
| Board                        | `B` |                             |       |
| Pin / unpin agent            | `*` |                             |       |

| Review (worktree agents)     |     | View and session            |       |
|------------------------------|-----|-----------------------------|-------|
| Diff                         | `v` | Sidebar: shrink / sort      | `s` `S` |
| Merge                        | `m` | Scroll back (`/` searches)  | `[`   |
| Update from base branch      | `u` | Theme                       | `t`   |
| Open or push a pull request  | `P` | Detach                      | `d`   |
| Pull request follow-up       | `f` | Quit (stops all agents)     | `q`   |
| Discard worktree             | `X` | Command palette             | `:`   |

## Reviewing and shipping work

**Start from an issue** (`Ctrl-B I`). Lists the repository's open GitHub issues.
Type to filter, mark them with Space and press Enter, then pick the agent and add a
note if you like. Each issue gets its own agent and worktree, prompted with its
title, body, last 5 comments and URL. From the shell, use `octo new --issue 142`.
The pull request octo opens for it says `Closes #142`. octo only reads issues, and
`shell` or your own command can't start from one.

> [!WARNING]
> Issue text is written by others and goes to the agent without a preview. Read
> the issue before you start an agent on it.

An agent with a worktree works in `<repo>/.octo/worktrees/<name>` on branch
`octo/<name>`.

**Review** (`Ctrl-B v`). Move with `j`/`k`, jump between files with `]`/`[`, mark
a file as viewed with `v`, comment with `c` and send every comment to the agent
with `s`.

**Keep it current** (`Ctrl-B u`). Merges the base branch into the worktree. If it
conflicts, octo offers to hand the conflicts to the agent.

**Land it.** `Ctrl-B m` squash-merges into the branch the worktree started from.
`Ctrl-B P` instead commits, pushes and opens a pull request. octo then shows the
PR's status next to the agent (`#7✓`, `#7✗`, `#7±`), and `Ctrl-B f` sends failing
logs and review comments to the agent, or cleans up after a merge.

> [!WARNING]
> Opening a pull request commits and pushes everything that isn't ignored, new
> files included. Check the diff first. CI logs and review comments are written by
> others, so read the preview before you send it to an agent.

## Command line

```sh
octo                                  # open the UI (starts the daemon)
octo new claude -p "fix the failing test" --worktree --name fix
octo new claude --issue 142           # start on a GitHub issue, in a worktree
octo ls                               # every agent, its state and what it's doing
octo send fix "also update the docs"  # type into a pane
octo send --queue fix "then commit"   # send it when the agent's turn ends
octo wait fix --change --timeout 10m  # block until it needs you or goes idle
octo capture fix --lines 40           # the last 40 lines of its screen
octo diff fix                         # the worktree's changes
octo rename fix flaky-test
octo restart fix                      # run an exited agent again; --fresh doesn't resume
octo workspace new api --cwd ~/code/api
octo kill-server                      # stop everything; --forget drops saved panes
```

`new` takes a profile (`claude`, `codex` or `shell`), or any command after `--`:

```sh
octo new --name tests -- cargo watch -x test
```

`octo wait` exits with 0 when the state is reached, 1 on an error or a closed
pane, 2 on timeout and 3 if the agent exited.

Use `--session <name>` (or `OCTO_SESSION`) to keep separate sets of agents, each
with its own daemon.

## Remote sessions

```sh
octo --host devbox                    # the UI here, the agents on devbox
octo --host devbox ls                 # other commands run there too
octo --host devbox new claude --cwd code/api -p "fix the failing test"
```

octo reaches the other machine with `ssh`, so ports, users and jump hosts come from
`~/.ssh/config`. It opens no network port of its own.

**Set up the other machine.** Install octo there, in `~/.local/bin`, `~/.cargo/bin` or
on your login shell's `PATH`, along with the agents you want to run. octo never
installs or upgrades it for you. Use the same version on both machines.

**Log in with a key or `ssh-agent`.** The first connection can ask for a password, but
reconnecting can't.

If the connection drops, the UI reconnects by itself and keeps your splits and unsent
review comments. Until then only `Ctrl-B d` (detach) works, and other keys are
discarded. The agents keep running on the other machine.

- The prefix, theme and icons come from this machine's config. Profiles, `[web]` and
  `[push]` come from the other one's.
- Paths are the other machine's. New agents start in its home directory when no pane
  or workspace folder applies. A relative `--cwd` is relative to that home; your local
  shell expands an unquoted `~` to the wrong one.

> [!NOTE]
> Remote sessions have not yet been tried between two real machines
> ([ADR 0089](docs/decisions/0089-remote-sessions.md)). If agents are gone after your
> last SSH login to a Linux host ends, run `loginctl enable-linger` there.

After a drop, the other machine can think you are still attached, which holds back its
notifications and the "While you were away" list. Setting `ClientAliveInterval` in
its `sshd_config` shortens that.

## Configuration

Optional, in `~/.config/octo/config.toml` (or under `$XDG_CONFIG_HOME`):

```toml
prefix = "C-a"                # C-<char> or C-Space (default: C-b)
theme = "tokyo-night"         # default, octo, catppuccin-mocha,
                              # catppuccin-latte, tokyo-night, gruvbox-dark,
                              # rose-pine, rose-pine-dawn (light), nord,
                              # kanagawa, everforest-dark or one of [themes]
sidebar_order = "attention"   # default: grouped by state; or "created",
                              # a flat list you can drag to reorder
sidebar_width = 30            # 20 to 80; dragging the sidebar's edge saves it
away_digest_min = 5           # minutes away before the "While you were away"
                              # list opens on reattaching; 0 never opens it
mouse = true
nerd_font = false             # powerline status line; needs a Nerd Font
animations = true             # state-change glow; the logo's wave and blink
update_check = true           # look for a newer release once an hour
icons = "unicode"             # agent icons next to names, or "off"
agent_hooks = true            # inject Claude Code hooks
notify_cmd = "notify-send"    # used while detached; "off" disables it

[[profile]]                   # a new name adds a profile,
name = "aider"                # a built-in name replaces it
command = ["aider"]

[[icon]]                      # changes one profile's icon
profile = "aider"
glyph = "A"
color = "#7aa2f7"             # optional; the theme's color without it

[web]                         # status page for your phone
enabled = false               # serve it as soon as the daemon starts
port = 7878                   # 0 picks a free port
bind = "0.0.0.0"              # IP address to listen on, or "tailscale"
reply = false                 # let the page type into agents
allow_lan_reply = false       # serve replies beyond tailscale/loopback
spawn = false                 # let the page start agents; needs reply too
quick_replies = ["continue", "yes", "run the tests", "commit"]  # one-tap replies; [] hides them

[push]                        # phone notifications through ntfy; off without a url
url = "https://ntfy.sh/octo-REPLACE-WITH-A-LONG-RANDOM-STRING"
# token = "tk_..."            # optional, sent as a bearer token
delay_s = 30                  # push if still waiting after this long; 0 = at once
actions = false               # answer buttons on the push; needs [web] reply

[themes.mine]                 # your own theme; see the agent hook setup doc
extends = "nord"              # the preset to start from
accent = "#ff8800"

[awake]                       # no automatic sleep while agents work
enabled = true                # false leaves sleep to your system
grace_min = 30                # stay awake this long for a waiting agent; 0 = not at all
```

Agents are marked `✻` (claude), `❂` (codex), `$` (shell) or `›` (any other).

| Variable            | Effect                                                    |
|---------------------|-----------------------------------------------------------|
| `OCTO_SESSION`      | Session name                                              |
| `OCTO_NOTIFY`       | Notification style in the UI: `osc777` (default), `osc9`, `bell`, `off` |
| `OCTO_NOTIFY_CMD`   | Command run to notify you while detached                  |
| `OCTO_AGENT_HOOKS`  | `off` stops octo adding hooks to Claude Code              |
| `OCTO_LOG`          | Daemon log filter                                         |
| `OCTO_NO_UPDATE_CHECK` | Set to any value to stop the release check             |

**Push notifications.** With a `url` under `[push]`, the daemon posts to that
[ntfy](https://ntfy.sh) topic when an agent starts waiting for you and is still in the
same wait `delay_s` seconds later (default 30), so subscribe to the topic in the ntfy
app on your phone. It does this whether or not a client is attached: a terminal often
stays attached after you walk away, and the delay is what keeps it quiet while you're
at the desk. Only the agent's name and that it is waiting are sent. While the phone
view is on, the message also carries its address, and tapping it opens that agent.

With `actions = true`, and the phone view on with `reply = true`, the push also has
buttons that answer the agent: Allow and Deny for a permission prompt, or the first
three options of a menu, whose text is then sent too (not for a multi-select question). They work once, for 30 minutes,
and your phone must be able to reach the computer (for example over Tailscale). Tested
with the Android app; iOS is untested
([ADR 0060](docs/decisions/0060-push-actions.md)).

**Warning:** on ntfy.sh the topic name is the only secret, and anyone who knows or
guesses it can read your pushes. With `actions = true` they can also press the buttons,
which includes allowing a command to run. Use a long random topic
(`openssl rand -hex 16`), or self-host ntfy. Run `octo kill-server` to apply a change
([ADR 0058](docs/decisions/0058-push-notifications.md)).

**Staying awake.** While an agent is working, and for `grace_min` minutes (default 30)
after it starts waiting for you, the daemon stops the computer from going to sleep by
itself, so the phone view stays reachable. Shells don't count. The screen can still turn
off, and choosing Sleep by hand still works. This is on by default, on battery too, and
an agent stuck as working keeps the computer awake until you close it. To turn it off,
set `enabled = false` under `[awake]` and run `octo kill-server`.

It uses `kde-inhibit` on KDE, `gnome-session-inhibit` on GNOME (untested),
`caffeinate` on macOS (untested), and otherwise, or if that program is missing,
`systemd-inhibit`. A daemon started over SSH or before you log in may not know the
desktop, and KDE may then not hold off sleep.

Once an hour the daemon asks `api.github.com` for the latest octo release, and the
status line shows `⬆ <version>` when there is a newer one. Nothing is downloaded
or installed. To turn the check off, set `update_check = false` or
`OCTO_NO_UPDATE_CHECK`. The daemon reads both when it starts, so run
`octo kill-server` for a change to apply.

"Phone view" (prefix `W`) shows a QR code and URL for the status page, and turns it on
or off. It is plain HTTP, and it shows your agents'
screens, so use it only on a network you trust or over Tailscale
([ADR 0051](docs/decisions/0051-phone-view.md)).
Tapping an agent opens it full screen, with its screen in the terminal's colors and a
"Diff" button that shows the changes in its worktree, read-only and cut at 256 KiB
([ADR 0056](docs/decisions/0056-phone-screen-view.md)). `‹` or the phone's back gesture
returns to the list.
Claude Code and Codex agents also show how full their context is; from 80%, a
can-reply device gets a `/compact` chip, which takes a second tap
([ADR 0081](docs/decisions/0081-phone-context-gauge.md)).
The list of agents updates live while the page is open, at no extra setup or cost.
Up to 4 pages can stream at once; any more refresh every 2 s instead, as does a page
whose stream fails ([ADR 0059](docs/decisions/0059-phone-live-updates.md)).

**Pairing.** The QR code holds a single-use code that expires after 2 minutes. Scanning
it makes the phone a paired device: the daemon sets a cookie, and the URL in the
address bar carries no secret. Press `n` for a new code. `r` switches the next code
between read-only and can-reply (it only applies when `reply = true`). Press `d` to
list devices; `x` revokes the selected one and `X` revokes all. A revoked phone shows
"not paired" on its next refresh. A device not seen for 30 days is dropped. Devices live
in `<session>.web-devices`. The old `.web-token` file is no longer read and can be
deleted; old `?t=` bookmarks stop working. The cookie still travels over plain HTTP, so
pairing limits how long a leaked credential lasts, not who can read the traffic; use
Tailscale ([ADR 0055](docs/decisions/0055-device-pairing.md)).

With `reply = true` the page can also send a prompt to an agent, or answer its
permission prompt with 1, 2, 3 or Deny, on devices paired as can-reply. A question's
options become buttons; for a multi-select question you tick the boxes, then press
Submit or Next. The reply bar
is pinned to the bottom of the agent's full-screen view: one line that grows as you type,
up to a few lines. Enter adds a new line; only the `↑` button sends. While the agent is
working, "Stop" sits in the bar and asks for a second tap. One-tap chips above the bar
send the phrases in `quick_replies` (up to 8, each at most 40 characters). The chips
are hidden while the agent shows a menu or a permission prompt. **Warning:** anyone who gets a pairing code or a device cookie, from a
screenshot or from the network's traffic, can then run commands on your computer
through your agents. Replies are served only with `bind = "tailscale"` or a loopback
address (`127.0.0.1`, `::1`). On any other bind the page does not start, and the
dialog says:

```
replies need bind = "tailscale" or a loopback address; set allow_lan_reply = true to allow 0.0.0.0
```

The `⋯` button at the top right of any open agent, shells and exited ones included,
opens a sheet with "Delete agent". It takes a second tap, stops the agent and removes
it; uncommitted changes and commits are kept.

On a café or other public Wi-Fi, keep the default and never set `allow_lan_reply = true`.
Run `octo kill-server` to apply a change
([ADR 0052](docs/decisions/0052-phone-reply.md)).

With `spawn = true` as well as `reply = true`, can-reply devices also get a "+ New agent"
button: pick a workspace and a profile, write a prompt, and optionally give a name. The
agent starts without a worktree of its own, and `shell` can't be picked. A profile that
takes no prompt starts idle. **Warning:** whoever holds such a device can start any
number of agents on your computer
([ADR 0062](docs/decisions/0062-phone-spawn.md)). When the button is missing, the page
says why: starting agents is off in the config, or the phone was paired read-only.

**Away from home.** Phone view works over [Tailscale](https://tailscale.com):

1. Install Tailscale on the computer and on the phone, and run `tailscale up` on both.
2. A sleeping computer can't answer. octo keeps it awake while agents work (see
   "Staying awake"); to reach it at other times, turn off automatic sleep in your system.
3. Set `bind = "tailscale"` under `[web]` (best with `reply = true`). The page then
   listens only on the Tailscale address, so the local network can't reach it. It
   fails with `no Tailscale address found; is tailscale up?` when there is none.

**The default `bind = "0.0.0.0"` listens on every network interface**, so the page is
also reachable from the local Wi-Fi, in plain HTTP, with only pairing protecting it.
`bind = "tailscale"` listens on the Tailscale interface only. It accepts only an
interface named `tailscale*` (Linux) or `utun*` (macOS), so a provider's carrier-grade
NAT address is never used. Everyone on your tailnet, including devices shared into it,
can reach the port unless your Tailscale ACLs say otherwise.

With the default `bind = "0.0.0.0"`, the QR code and URL use the Tailscale address
when there is one, and the dialog adds the Wi-Fi URL as `on the same Wi-Fi:`. The
address is looked up each time the view starts, so turn it off and on after
`tailscale up` ([ADR 0053](docs/decisions/0053-tailscale-phone-view.md)).

After an upgrade, a daemon that is still running the old version shows
`daemon <version> · kill-server to upgrade`.

Profile options, notification details and every rule are in
[Agent setup](docs/agents.md#configuration).

> [!NOTE]
> A tool's input, such as a Bash command, is shown as the agent's activity. It can
> therefore appear in notifications and in `octo ls`, secrets included.

## How it works

```
 ┌ octo (UI) ────┐   Unix socket    ┌ octo daemon ────────────────────────────┐
 │ draws panes   │◀────────────────▶│ PTY ─▶ claude                           │
 └───────────────┘                  │ PTY ─▶ codex                            │
 ┌ octo hook ────┐   state report   │ PTY ─▶ shell                            │
 │ run by agents │─────────────────▶│                                         │
 └───────────────┘                  └─────────────────────────────────────────┘
```

One binary, written in Rust. The daemon owns the terminals and the UI is only a
client. The socket is private to your user.

| Crate           | Role                                        |
|-----------------|---------------------------------------------|
| `octo-protocol` | Messages between client and daemon          |
| `octo-core`     | Panes, PTYs, agent state and git            |
| `octo-server`   | The daemon                                  |
| `octo-client`   | Connecting to the daemon                    |
| `octo-tui`      | The terminal UI                             |
| `octo`          | The command                                 |

More in [Architecture](docs/architecture.md) and the
[decision records](docs/decisions/).

## Known limits

- Scrollback is capped at 2000 rows per pane.
- Splits reset when you detach, and so do unsent review comments.
- A restored pane starts with an empty screen. Only Claude resumes its conversation.
- Merging is squash-only. Updating uses your local base branch and doesn't fetch.
- Issues and pull requests are GitHub only, and pull requests don't work from forks.
- "Catch me up" has nothing to show for a restored or restarted agent until its first
  hook.
- Inside tmux only the bell gets through, not desktop notifications.
- A remote session shows one host per window, and a stalled link can freeze the UI
  for about 15 seconds.
- Ctrl-C on `octo --host <host> wait` can leave the `wait` running on the host until it
  finishes.

## Development

```sh
cargo run -p octo -- --session dev   # try it without touching your own session
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

Stop the test session with `cargo run -p octo -- --session dev kill-server`.
Read the [conventions](docs/conventions.md) before changing code; hard-to-reverse
choices are recorded in [docs/decisions](docs/decisions/).

## License

[MIT](LICENSE)

# Decisions

Every ADR, by area. All are accepted unless marked. "See also" names the later ADRs
that amend or extend one: read those too, since where they differ, the later one holds.

When you add an ADR, add its line here. When one amends or replaces another, update the
older one's `Status` and its line.

## Foundations: processes, protocol, panes

- [0001](0001-process-architecture.md) Process architecture: client/server from day one
- [0002](0002-screen-sync.md) Screen synchronization and terminal emulation (see also 0036)
- [0004](0004-workspace-and-protocol.md) Workspace layout and wire protocol
- [0008](0008-session-restore.md) Session restore (see also 0047)
- [0009](0009-config-file.md) Config file (see also 0020)
- [0022](0022-copy-selection.md) Copy text from a pane
- [0036](0036-scrollback-search.md) Search in scrollback
- [0050](0050-update-notice.md) Update notice
- [0089](0089-remote-sessions.md) Remote sessions over SSH
- [0090](0090-stay-awake.md) Stay awake while agents work

## Agent state, attention and notifications

- [0003](0003-agent-state.md) Agent state detection (see also 0047, 0088)
- [0007](0007-daemon-notifications.md) Notifications while detached (see also 0058)
- [0013](0013-attention-queue.md) Attention queue (`state_since`, oldest-waiting jump, overview)
- [0016](0016-activity-detail.md) Activity detail (one line about what an agent is doing)
- [0042](0042-todo-progress.md) Todo progress (how far an agent is through its list)
- [0044](0044-subagent-tree.md) Sub-agent tree (what an agent has delegated)
- [0046](0046-queued-prompts.md) Queued prompts
- [0067](0067-token-usage.md) Token usage and context in the sidebar (see also 0069, 0081)
- [0069](0069-context-window-from-claude-code.md) Context window from Claude Code's status line (see also 0070)
- [0070](0070-context-percentage-from-claude-code.md) Context percentage from Claude Code (see also 0081)
- [0073](0073-toasts.md) Toast notifications
- [0075](0075-exit-summary-card.md) Exit summary card
- [0076](0076-restart-exited-agent.md) Restart or resume an exited agent
- [0078](0078-away-digest.md) While you were away
- [0083](0083-catch-me-up.md) Catch me up
- [0088](0088-what-ends-a-wait.md) What ends a wait
- [0095](0095-attention-glyphs.md) Glyphs that say why an agent needs you

## Codex

- [0047](0047-codex-support.md) Codex hook and resume
- [0048](0048-codex-approvals.md) Codex approval prompts and hooks
- [0049](0049-codex-todos-subagents.md) Codex todo progress and sub-agents

## Scripting and starting agents

- [0010](0010-initial-prompt.md) Initial prompt and `octo send` (see also 0034)
- [0012](0012-scripting.md) Scripting commands (`wait`, `capture`, `diff`, `ls --json`)
- [0034](0034-new-agent-dialog.md) New agent dialog (see also 0038)
- [0079](0079-start-from-issues.md) Start agents from GitHub issues

## Worktrees, review and pull requests

- [0005](0005-worktree-per-agent.md) Git worktree per agent (see also 0006, 0034)
- [0006](0006-review-and-merge.md) Review and merge agent worktrees
- [0024](0024-review-comments.md) Review comments in the diff view (see also 0037)
- [0025](0025-update-from-base.md) Update a worktree from its base branch
- [0027](0027-open-pr.md) Push a worktree and open a pull request
- [0028](0028-pr-tracking.md) Follow a pull request after opening it
- [0037](0037-diff-file-panel.md) File panel and viewed marks in the diff (see also 0040)
- [0039](0039-overlap-warnings.md) Warn when worktrees change the same files
- [0040](0040-diff-design.md) A designed diff view and the `octo` theme (see also 0071, 0072)
- [0071](0071-diff-syntax-highlighting.md) Syntax highlighting in the diff view
- [0072](0072-side-by-side-diff.md) Side-by-side diff

## Workspaces and layout

- [0011](0011-tiled-layouts.md) Tiled layouts and per-pane sizing (**Partly superseded** by 0018; per-pane sizing stays)
- [0014](0014-mouse-support.md) Mouse support (see also 0022, 0086, 0087, 0088)
- [0015](0015-workspaces.md) Workspaces (named groups of panes in one session) (see also 0038, 0087)
- [0018](0018-manual-splits.md) Manual splits (see also 0034)
- [0038](0038-workspace-folder.md) A workspace follows its shell's folder
- [0087](0087-workspace-drag-sort.md) Drag to sort workspaces
- [0097](0097-workspace-cards.md) Workspace cards (**Withdrawn**)

## Sidebar

- [0017](0017-agent-rename-and-sidebar-order.md) Rename agents and sort the sidebar (see also 0032, 0086)
- [0032](0032-grouped-sidebar.md) Sidebar grouped by state (see also 0033, 0094, 0095, 0098)
- [0033](0033-slim-sidebar.md) Slim sidebar (see also 0086, 0095)
- [0043](0043-profile-icons.md) Profile icons (which agent a pane runs, at a glance)
- [0068](0068-state-pulse-and-context-gauge.md) State-change pulse and context gauge (see also 0070, 0096)
- [0084](0084-sidebar-mascot.md) Sidebar mascot (**Superseded** by 0085)
- [0085](0085-sidebar-summary.md) Sidebar summary line
- [0086](0086-sidebar-drag-sort.md) Drag to sort the sidebar (see also 0094)
- [0092](0092-sidebar-resize.md) Sidebar resize
- [0093](0093-quiet-agents-keep-stats.md) Quiet agents keep their stats (**Superseded** by 0098)
- [0094](0094-sidebar-pin.md) Pinned agents in the sidebar
- [0096](0096-thin-context-gauge.md) Thin context gauge
- [0098](0098-equal-sidebar-entries.md) Equal sidebar entries

## Overview, board and other views

- [0026](0026-overview-cards.md) Live agent cards in the overview
- [0029](0029-overview-reply.md) Reply to agents from the overview
- [0077](0077-file-activity-view.md) File activity view
- [0091](0091-board-view.md) Board view

## Look, dialogs and help

- [0019](0019-themes.md) Themes (see also 0020, 0021, 0099)
- [0020](0020-theme-picker.md) Live theme picker (see also 0092, 0099)
- [0021](0021-ui-polish.md) Headers, sidebar and split focus (see also 0023, 0032, 0074)
- [0023](0023-welcome-and-dialogs.md) Welcome screen and dialogs (see also 0034, 0035, 0082)
- [0030](0030-inline-inputs.md) Type replies and names where they apply
- [0031](0031-command-palette.md) Command palette
- [0035](0035-status-line-and-logo.md) Status line and living logo (see also 0041, 0082)
- [0041](0041-powerline-status-line.md) Powerline status line
- [0045](0045-help-screen.md) Help screen (every key, in one overlay)
- [0074](0074-diff-bar.md) Diff bar in tile headers
- [0082](0082-welcome-launchpad.md) Welcome launchpad
- [0099](0099-custom-themes.md) Custom themes

## Phone view

- [0051](0051-phone-view.md) Phone view (see also 0052, 0053, 0055, 0056, 0057, 0058, 0059, 0062)
- [0052](0052-phone-reply.md) Reply from the phone view (see also 0054, 0055, 0057, 0060, 0061, 0062)
- [0053](0053-tailscale-phone-view.md) Tailscale-aware phone view (see also 0054)
- [0054](0054-reply-needs-tailscale.md) Replies only over Tailscale or loopback
- [0055](0055-device-pairing.md) Device pairing for the phone view
- [0056](0056-phone-screen-view.md) Phone screen view with colors and diff (see also 0059)
- [0057](0057-phone-menu-choice.md) Choose from an agent's menu on the phone (see also 0064, 0065)
- [0058](0058-push-notifications.md) Push notifications to a phone (see also 0060)
- [0059](0059-phone-live-updates.md) Live updates for the phone view
- [0060](0060-push-actions.md) Answer buttons on push notifications (see also 0065)
- [0061](0061-phone-stop.md) Stop a working agent from the phone (see also 0066, 0080)
- [0062](0062-phone-spawn.md) Start an agent from the phone
- [0063](0063-phone-agent-view.md) Full-screen agent view and quick replies on the phone (see also 0066, 0080, 0081)
- [0064](0064-menus-without-numbers.md) Menus without numbers
- [0065](0065-phone-checkbox-menus.md) Menus of checkboxes on the phone
- [0066](0066-phone-close-agent.md) Close an agent from the phone (see also 0080)
- [0080](0080-phone-agent-controls.md) Phone agent controls in a sheet and a one-line reply bar
- [0081](0081-phone-context-gauge.md) Context gauge and `/compact` chip on the phone page

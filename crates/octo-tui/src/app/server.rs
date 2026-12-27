//! Applying what the daemon says.

use std::time::{Duration, Instant};

use octo_client::Welcome;
use octo_protocol::{
    AgentState, BaseStatus, PaneId, PaneInfo, PrTrouble, ServerMsg, Size, WorkspaceId, version,
};

use super::App;
use super::entry::{PaneEntry, Pulse, pulse_for};
use super::modes::{Action, MenuFor, Mode, NavRow, Pending};
use crate::issues::IssuePicker;
use crate::split::Splits;
use crate::toast::ToastKind;

/// Minimum gap between notifications for one pane; state heuristics can flap.
const NOTIFY_COOLDOWN: Duration = Duration::from_secs(10);

impl App {
    /// Applies a pane update, notifying if an unfocused pane started waiting
    /// or its pull request got into trouble.
    fn update(&mut self, info: PaneInfo) {
        let id = info.id;
        let (frame, animations) = (self.frame, self.animations);
        let Some(e) = self.entry_mut(id) else {
            return;
        };
        if animations && let Some(kind) = pulse_for(e.info.state, info.state) {
            e.pulse = Some(Pulse { kind, start: frame });
        }
        let started_waiting = !e.info.state.needs_attention() && info.state.needs_attention();
        let was_exited = matches!(e.info.state, AgentState::Exited { .. });
        let before = e.info.pr_status;
        let trouble = info
            .pr_status
            .and_then(|status| status.new_trouble(before.as_ref()));
        e.info = info;
        e.settle(octo_protocol::now_ms());
        if self.focused == Some(id) {
            return;
        }
        let cooling = self
            .notified
            .get(&id)
            .is_some_and(|at| at.elapsed() < NOTIFY_COOLDOWN);
        let Some(info) = self.panes.iter().map(|p| &p.info).find(|i| i.id == id) else {
            return;
        };
        // Trouble appears once, so it needs no cooldown.
        let (body, kind) = if started_waiting && !cooling {
            self.notified.insert(id, Instant::now());
            (format!("{} is waiting", info.name), ToastKind::Waiting)
        } else if let (Some(trouble), Some(pr)) = (trouble, &info.pr) {
            let what = match trouble {
                PrTrouble::ChecksFailed => "CI failed",
                PrTrouble::ChangesRequested => "changes requested",
            };
            let body = format!("{}: {what} on PR #{}", info.name, pr.number);
            (body, ToastKind::Warn)
        } else {
            // An exit is only shown in octo: it sends no desktop notification.
            let exit = match info.state {
                AgentState::Exited { code } if !was_exited => Some(code),
                _ => None,
            };
            let name = info.name.clone();
            match exit {
                Some(None | Some(0)) => {
                    self.toast(format!("{name} finished"), ToastKind::Done, Some(id));
                }
                Some(Some(code)) => {
                    let text = format!("{name} failed (exit {code})");
                    self.toast(text, ToastKind::Failed, Some(id));
                }
                None => {}
            }
            return;
        };
        self.toast(body.clone(), kind, Some(id));
        self.queued.push(Action::Notify {
            title: "octo".into(),
            body,
        });
    }

    /// The link to the daemon is down: nothing but detaching works until
    /// [`App::resync`].
    pub fn go_offline(&mut self, why: String) {
        // Called again for each failed retry, which must not forget a prefix.
        if self.offline.is_none() {
            self.offline_prefix = self.mode == Mode::Prefix;
            if self.offline_prefix {
                self.mode = Mode::Normal;
            }
        }
        self.offline = Some(why);
        // The mouse events that would end these are ignored from now on.
        self.selection = None;
        self.drag = None;
        self.sidebar_drag = None;
        self.workspace_drag = None;
    }

    /// Catches up with the daemon after reconnecting, keeping what is only
    /// known here. The screens follow as snapshots.
    pub fn resync(&mut self, welcome: Welcome) {
        self.offline = None;
        self.offline_prefix = false;
        // Answers to what was asked before the drop will never come.
        self.sent_sizes.clear();
        self.sent_default = None;
        self.pending_workspace = None;
        self.awaiting_workspace = false;
        self.pending_focus = None;
        self.pending_split = None;
        // The paste may not have arrived, so its Enter must not follow.
        self.pending_enter.clear();
        self.sent_spawns.clear();
        self.launch = None;
        if self.issues.as_ref().is_some_and(IssuePicker::loading) {
            self.close_issues();
        }

        self.server_version = welcome.server_version;
        self.profiles = welcome.profiles;
        if welcome.away.is_some() {
            self.away = welcome.away;
        }
        let gone: Vec<WorkspaceId> = self
            .workspaces
            .iter()
            .map(|w| w.id)
            .filter(|&id| welcome.workspaces.iter().all(|w| w.id != id))
            .collect();
        for info in welcome.workspaces {
            self.on_server(ServerMsg::WorkspaceUpdated(info));
        }
        self.on_server(ServerMsg::Panes(welcome.panes));
        for workspace in gone {
            self.on_server(ServerMsg::WorkspaceRemoved { workspace });
        }
    }

    pub fn on_server(&mut self, msg: ServerMsg) {
        let selected = match self.mode {
            Mode::Overview { selected } => self.overview_order().get(selected).copied(),
            _ => None,
        };
        let file = match self.mode {
            Mode::Files { selected } => self.file_rows().into_iter().nth(selected),
            _ => None,
        };
        self.apply(msg);
        // Nor another file selected.
        if let Some(file) = file {
            self.files_select(&file);
        }
        // A change of order must not leave another card selected.
        if let Some(id) = selected {
            self.overview_select(id);
        }
        if !matches!(self.mode, Mode::Overview { .. }) {
            self.reply = None;
        }
        // A pane that lost the focus, was removed or got covered by the diff
        // is no longer being selected in.
        let covered = self.diff.is_some() || self.pr_preview.is_some() || self.catch_up.is_some();
        let focused = self.focused;
        if self
            .selection
            .as_ref()
            .is_some_and(|s| covered || focused != Some(s.pane()))
        {
            self.selection = None;
        }
    }

    fn apply(&mut self, msg: ServerMsg) {
        match msg {
            ServerMsg::Snapshot {
                pane,
                seq,
                size,
                data,
            } => {
                if let Some(e) = self.entry_mut(pane) {
                    e.mirror.reset(size, seq, &data);
                }
                if self.focused == Some(pane) {
                    self.forget_match();
                }
            }
            ServerMsg::Output { pane, seq, data } => {
                if let Some(e) = self.entry_mut(pane) {
                    e.mirror.apply(seq, &data);
                }
            }
            ServerMsg::PaneAdded(info) => self.upsert(info),
            ServerMsg::PaneUpdated(info) => self.update(info),
            ServerMsg::PaneRemoved { pane } => self.remove(pane),
            ServerMsg::Panes(list) => {
                let keep: Vec<PaneId> = list.iter().map(|i| i.id).collect();
                let gone: Vec<PaneId> = self
                    .panes
                    .iter()
                    .map(|p| p.info.id)
                    .filter(|id| !keep.contains(id))
                    .collect();
                for id in gone {
                    self.remove(id);
                }
                for info in list {
                    self.upsert(info);
                }
            }
            ServerMsg::Spawned { pane } => {
                self.sent_spawns.pop_front();
                if self.panes.iter().any(|p| p.info.id == pane) {
                    self.show_new(pane);
                } else {
                    self.pending_focus = Some(pane);
                }
            }
            ServerMsg::Error { message } => {
                // While the picker waits, the error is taken to be its own.
                if self.mode == Mode::Issues
                    && self.issues.as_ref().is_some_and(IssuePicker::loading)
                {
                    self.close_issues();
                } else {
                    self.pending_split = None;
                    self.reopen_spawn();
                }
                self.set_flash(message);
            }
            ServerMsg::Notice { message } => self.set_flash(message),
            ServerMsg::MergeConflict { pane, files } => {
                self.offer(Pending::Update(pane), pane, &files, "merge");
            }
            ServerMsg::UpdateConflict { pane, files } => {
                // The pane's update may arrive later than this.
                if let Some(e) = self.entry_mut(pane) {
                    let base = e.info.base.get_or_insert_with(|| BaseStatus {
                        branch: "the base branch".to_owned(),
                        behind: 0,
                        conflicts: Vec::new(),
                    });
                    base.conflicts.clone_from(&files);
                }
                self.offer(Pending::Resolve(pane), pane, &files, "update");
            }
            ServerMsg::Diff {
                pane,
                text,
                truncated,
            } => self.open_diff(pane, &text, truncated),
            ServerMsg::WorkspaceAdded(info) | ServerMsg::WorkspaceUpdated(info) => {
                let id = info.id;
                match self.workspaces.iter_mut().find(|w| w.id == id) {
                    Some(w) => *w = info,
                    None => self.workspaces.push(info),
                }
                // A move changes the order of workspaces already listed.
                self.workspaces.sort_by_key(|w| (w.order, w.id));
                if self.pending_workspace == Some(id) {
                    self.pending_workspace = None;
                    self.open_new_workspace(id);
                }
            }
            ServerMsg::WorkspaceRemoved { workspace } => {
                self.workspaces.retain(|w| w.id != workspace);
                self.views.remove(&workspace);
                // The menu hangs off the bar entry: close it when either goes.
                if let Mode::Menu {
                    on: MenuFor::Workspace(ws),
                    ..
                } = self.mode
                    && (ws == workspace || !self.show_bar())
                {
                    self.mode = Mode::Normal;
                }
                if self.current == workspace
                    && let Some(first) = self.workspaces.first().map(|w| w.id)
                {
                    if self.mode == Mode::Scroll {
                        let leave = self.leave_scroll();
                        self.queued.extend(leave);
                    }
                    self.load_view(first);
                }
                if self.mode
                    == (Mode::Navigator {
                        selected: NavRow::Workspace(workspace),
                    })
                {
                    self.mode = Mode::Navigator {
                        selected: NavRow::Workspace(self.current),
                    };
                }
            }
            ServerMsg::Welcome { .. }
            | ServerMsg::Ok
            | ServerMsg::Waited(_)
            | ServerMsg::Captured { .. } => {}
            ServerMsg::Issues { issues } => {
                // A reply to a picker that is gone is dropped.
                if let Some(picker) = self.issues.as_mut() {
                    picker.set_issues(issues);
                }
            }
            ServerMsg::Web(status) => self.web = Some(status),
            ServerMsg::UpdateAvailable { latest } => {
                // This client may already be newer than the daemon.
                if version::is_newer(&latest, env!("CARGO_PKG_VERSION")) {
                    self.latest_version = Some(latest);
                }
            }
            ServerMsg::PrFeedback { pane, feedback } => self.open_pr_preview(pane, &feedback),
            ServerMsg::CatchUp { pane, catch_up } => self.open_catch_up(pane, catch_up),
            ServerMsg::RepoInfo { cwd, info } => {
                if let Some(launch) = self.launch.as_mut().filter(|l| l.cwd == cwd) {
                    launch.repo = Some(info);
                }
            }
            ServerMsg::GithubInfo { cwd, status } => {
                if let Some(launch) = self.launch.as_mut().filter(|l| l.cwd == cwd) {
                    launch.github = Some(status);
                }
            }
            ServerMsg::WorkspaceCreated { workspace } => {
                if !std::mem::take(&mut self.awaiting_workspace) {
                    return;
                }
                if self.workspaces.iter().any(|w| w.id == workspace) {
                    self.open_new_workspace(workspace);
                } else {
                    self.pending_workspace = Some(workspace);
                }
            }
        }
    }

    fn upsert(&mut self, info: PaneInfo) {
        let id = info.id;
        if let Some(e) = self.entry_mut(id) {
            e.info = info;
            e.settle(octo_protocol::now_ms());
        } else {
            let size = self.sent_default.unwrap_or(Size::DEFAULT);
            let pos = self.panes.partition_point(|p| p.info.id < id);
            self.panes.insert(pos, PaneEntry::new(info, size));
        }
        let here = self.workspace_of(id) == Some(self.current);
        if self.pending_focus == Some(id) {
            self.pending_focus = None;
            self.show_new(id);
        } else if self.focused.is_none() && here {
            self.show(id);
        }
    }

    pub(super) fn remove(&mut self, id: PaneId) {
        let Some(pos) = self.panes.iter().position(|p| p.info.id == id) else {
            return;
        };
        if self.mode == Mode::Scroll && self.focused == Some(id) {
            let leave = self.leave_scroll();
            self.queued.extend(leave);
        }
        if self.reviewed_pane() == Some(id) {
            self.leave_review();
        }
        if self.reply.as_ref().is_some_and(|r| r.pane == id) {
            let name = self.panes[pos].info.name.clone();
            self.close_reply();
            self.set_flash(format!("{name} is gone, reply dropped"));
        }
        if matches!(self.mode, Mode::Menu { on: MenuFor::Pane { pane, .. }, .. } if pane == id) {
            self.mode = Mode::Normal;
        }
        let here = self.focused_index().filter(|_| self.focused == Some(id));
        let removed = self.panes.remove(pos);
        if self.mode
            == (Mode::Navigator {
                selected: NavRow::Pane(id),
            })
        {
            self.mode = Mode::Navigator {
                selected: NavRow::Workspace(removed.info.workspace),
            };
        }
        self.notified.remove(&id);
        self.drafts.remove(&id);
        self.viewed.remove(&id);
        self.sent_sizes.remove(&id);
        self.prune_views(id);
        if self.splits.as_ref().is_some_and(|t| t.contains(id))
            && let Some(tree) = self.splits.take()
        {
            let (rest, sibling) = tree.remove(id);
            self.splits = rest;
            if self.focused == Some(id) {
                self.focused = sibling;
            }
        }
        if let Some(at) = here
            && self.splits.is_none()
        {
            // The only split: fall back to the sidebar neighbour.
            let ids: Vec<PaneId> = self.current_panes().map(|p| p.info.id).collect();
            self.focused = ids.get(at.min(ids.len().saturating_sub(1))).copied();
            self.splits = self.focused.map(Splits::new);
        }
        if let Mode::Overview { selected } = self.mode {
            let last = self.overview_order().len().saturating_sub(1);
            self.mode = Mode::Overview {
                selected: selected.min(last),
            };
        }
    }

    /// Drops pane `id` from the trees saved for workspaces that are not on
    /// screen, so none keeps a dead leaf.
    fn prune_views(&mut self, id: PaneId) {
        let others: Vec<(WorkspaceId, Option<PaneId>)> = self
            .views
            .iter()
            .filter(|(_, v)| v.splits.as_ref().is_some_and(|t| t.contains(id)))
            .map(|(&w, _)| {
                let first = self
                    .panes
                    .iter()
                    .find(|p| p.info.workspace == w)
                    .map(|p| p.info.id);
                (w, first)
            })
            .collect();
        for (w, first) in others {
            let Some(view) = self.views.get_mut(&w) else {
                continue;
            };
            let (rest, sibling) = view.splits.take().map_or((None, None), |t| t.remove(id));
            // Last leaf gone: fall back to another pane of that workspace.
            view.splits = rest.or_else(|| first.map(Splits::new));
            if view.focused == Some(id) {
                view.focused = sibling.or(first);
            }
        }
    }
}

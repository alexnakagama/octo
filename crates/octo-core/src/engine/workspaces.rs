//! Workspaces: naming, ordering and closing them, and following shells to their folders.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::MutexGuard;
use std::sync::atomic::Ordering;

use octo_protocol::{AgentState, PaneId, SpawnRequest, WorkspaceId, WorkspaceInfo};

use super::{CoreError, Engine, EngineEvent, is_current};
use crate::folder;
use crate::sync::lock;

impl Engine {
    /// The workspaces, in the user's order.
    pub fn workspaces(&self) -> Vec<WorkspaceInfo> {
        Self::in_order(&lock(&self.inner.workspaces))
    }

    pub(super) fn in_order(
        workspaces: &BTreeMap<WorkspaceId, WorkspaceInfo>,
    ) -> Vec<WorkspaceInfo> {
        let mut list: Vec<WorkspaceInfo> = workspaces.values().cloned().collect();
        list.sort_by_key(|w| (w.order, w.id));
        list
    }

    /// Creates a workspace; the name defaults to its id, until a pane gives it
    /// a project's.
    pub fn create_workspace(&self, name: Option<String>, cwd: Option<String>) -> WorkspaceId {
        let mut workspaces = lock(&self.inner.workspaces);
        let id = WorkspaceId(self.inner.next_workspace.fetch_add(1, Ordering::SeqCst));
        let name = name.filter(|n| !n.is_empty());
        if name.is_none() {
            lock(&self.inner.auto_named).insert(id);
        }
        let info = WorkspaceInfo {
            id,
            name: name.unwrap_or_else(|| id.to_string()),
            cwd,
            order: id.0,
        };
        workspaces.insert(id, info.clone());
        let _ = self.inner.events.send(EngineEvent::WorkspaceAdded(info));
        id
    }

    pub fn rename_workspace(&self, id: WorkspaceId, name: String) -> Result<(), CoreError> {
        let mut workspaces = lock(&self.inner.workspaces);
        let ws = workspaces
            .get_mut(&id)
            .ok_or(CoreError::NoSuchWorkspace(id))?;
        if ws.name != name {
            lock(&self.inner.auto_named).remove(&id);
        }
        ws.name = name;
        let _ = self
            .inner
            .events
            .send(EngineEvent::WorkspaceUpdated(ws.clone()));
        Ok(())
    }

    /// Moves workspace `id` to the place of `to`; those in between shift by
    /// one.
    pub fn move_workspace(&self, id: WorkspaceId, to: WorkspaceId) -> Result<(), CoreError> {
        // Held throughout, so that the order changes as one.
        let mut workspaces = lock(&self.inner.workspaces);
        let mut list = Self::in_order(&workspaces);
        let position = |id| {
            list.iter()
                .position(|w| w.id == id)
                .ok_or(CoreError::NoSuchWorkspace(id))
        };
        let (from, target) = (position(id)?, position(to)?);
        if from == target {
            return Ok(());
        }
        // The values are handed out again, so none passes a new workspace's id.
        let orders: Vec<u32> = list.iter().map(|w| w.order).collect();
        let moved = list.remove(from);
        list.insert(target, moved);
        for (info, order) in list.into_iter().zip(orders) {
            if let Some(ws) = workspaces.get_mut(&info.id)
                && ws.order != order
            {
                ws.order = order;
                let _ = self
                    .inner
                    .events
                    .send(EngineEvent::WorkspaceUpdated(ws.clone()));
            }
        }
        Ok(())
    }

    /// Closes the workspace and every pane in it. The last workspace stays.
    pub fn close_workspace(&self, id: WorkspaceId) -> Result<(), CoreError> {
        let mut workspaces = lock(&self.inner.workspaces);
        if !workspaces.contains_key(&id) {
            return Err(CoreError::NoSuchWorkspace(id));
        }
        if workspaces.len() == 1 {
            return Err(CoreError::LastWorkspace);
        }
        workspaces.remove(&id);
        lock(&self.inner.auto_named).remove(&id);
        let _ = self.inner.events.send(EngineEvent::WorkspaceRemoved(id));
        let doomed: Vec<PaneId> = self
            .panes()
            .into_iter()
            .filter(|p| p.workspace == id)
            .map(|p| p.id)
            .collect();
        drop(workspaces);
        for pane in doomed {
            if let Err(e) = self.close(pane) {
                tracing::warn!(%pane, "closing workspace pane: {e}");
            }
        }
        Ok(())
    }

    /// Names workspace `id` after the project `dir` is in, if octo still may.
    /// With `only_numbered`, a name taken from an earlier project stays. Must
    /// not be called with `panes` or a pane's state locked.
    pub(super) fn name_workspace(&self, id: WorkspaceId, dir: &Path, only_numbered: bool) {
        // Read before locking: the filesystem can hang.
        let project = folder::project(dir);
        let Some(base) = project.as_deref().and_then(Path::file_name) else {
            return;
        };
        let base = base.to_string_lossy();
        let mut workspaces = lock(&self.inner.workspaces);
        if !lock(&self.inner.auto_named).contains(&id) {
            return;
        }
        let taken = |name: &str| workspaces.values().any(|w| w.id != id && w.name == name);
        let mut name = base.to_string();
        let mut n = 1u32;
        while taken(&name) {
            n += 1;
            name = format!("{base}-{n}");
        }
        let Some(ws) = workspaces.get_mut(&id) else {
            return;
        };
        if ws.name == name || (only_numbered && ws.name != id.to_string()) {
            return;
        }
        ws.name = name;
        let _ = self
            .inner
            .events
            .send(EngineEvent::WorkspaceUpdated(ws.clone()));
    }

    /// The workspace a request targets and the cwd it resolves to: the
    /// request's own, then the workspace's.
    pub(super) fn resolve_workspace(
        workspaces: &MutexGuard<'_, BTreeMap<WorkspaceId, WorkspaceInfo>>,
        req: &SpawnRequest,
    ) -> Result<(WorkspaceId, Option<String>), CoreError> {
        let ws = match req.workspace {
            Some(id) => workspaces.get(&id).ok_or(CoreError::NoSuchWorkspace(id))?,
            None => workspaces
                .values()
                .min_by_key(|w| (w.order, w.id))
                .ok_or(CoreError::NoSuchWorkspace(WorkspaceId(1)))?,
        };
        Ok((ws.id, req.cwd.clone().or_else(|| ws.cwd.clone())))
    }

    /// Sets `cwd` of every running shell to the folder it is in now. Agents
    /// keep the folder they were started in.
    pub(super) fn refresh_folders(&self) {
        for pane in self.pane_list() {
            let Some(pid) = pane.pid else {
                continue;
            };
            let last = {
                let st = lock(&pane.state);
                let followed = st.profile == "shell"
                    && st.requested_command.is_empty()
                    && !matches!(st.info.state, AgentState::Exited { .. });
                if !followed {
                    continue;
                }
                st.info.cwd.clone()
            };
            // No lock is held while the filesystem is read.
            let Some(dir) = folder::live(pid) else {
                continue;
            };
            let Some(cwd) = dir.to_str() else {
                continue;
            };
            // A deleted folder isn't a directory: the last good one stays.
            if last.as_deref() == Some(cwd) || !dir.is_dir() {
                continue;
            }
            // Holding the map keeps this update ahead of any `PaneRemoved`.
            let panes = lock(&self.inner.panes);
            if !is_current(&panes, &pane) {
                continue;
            }
            let mut st = lock(&pane.state);
            st.info.cwd = Some(cwd.to_string());
            let workspace = st.info.workspace;
            self.publish(&st);
            drop(st);
            drop(panes);
            self.name_workspace(workspace, &dir, false);
        }
    }
}

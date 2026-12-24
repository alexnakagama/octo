//! What agents report through their hooks: state, transcripts, todo lists, sub-agents and files.

use std::path::Path;
use std::time::Instant;

use octo_protocol::{Activity, CatchUp, HookEvent, PaneId, Subagent, SubagentOp, TodoItem, TodoOp};

use super::{CoreError, Engine, MAX_ACTIVITY_CHARS, deliver};
use crate::pane::progress;
use crate::sync::lock;
use crate::usage::UsageReader;
use crate::{catch_up, touch};

/// Most todo items kept per pane.
pub(super) const MAX_TODOS: usize = 100;

/// Most running sub-agents kept per pane.
pub(super) const MAX_SUBAGENTS: usize = 16;

impl Engine {
    /// A state report from the agent's hooks. `session` is its conversation
    /// id, if the report carried one. `activity` replaces the current one, so
    /// `None` clears it; a state change clears it first. An approval dialog
    /// found on the screen outlasts a report without one.
    pub fn hook(
        &self,
        pane: PaneId,
        event: HookEvent,
        session: Option<String>,
        activity: Option<Activity>,
    ) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        let news = st.tracker.on_hook(event);
        let mut changed = st.refresh(Instant::now());
        let new_session = session.is_some() && st.agent_session != session;
        if new_session {
            st.agent_session = session;
            st.transcript = None;
            // Another conversation has another todo list, sub-agents and usage.
            st.todos.clear();
            st.info.todos = None;
            st.info.usage = None;
            st.info.subagents.clear();
            changed = Some(st.info.clone());
        }
        let activity = activity
            .map(|a| Activity {
                text: a.text.chars().take(MAX_ACTIVITY_CHARS).collect(),
                ..a
            })
            .or_else(|| st.screen_prompt.clone());
        if news && st.info.activity != activity {
            st.info.activity = activity;
            changed = Some(st.info.clone());
        }
        if deliver(&pane, &mut st, Instant::now()) {
            changed = Some(st.info.clone());
        }
        if changed.is_some() {
            self.publish(&st);
        }
        drop(st);
        if new_session {
            lock(&pane.usage).restart();
        }
        Ok(())
    }

    /// Reads what the agent has added to its transcript at `path`, as named
    /// by its hooks, and publishes the pane's token usage if that changed.
    pub fn transcript(&self, pane: PaneId, path: &Path) -> Result<(), CoreError> {
        let target = self.pane(pane)?;
        let mut reader = lock(&target.usage);
        {
            let mut st = lock(&target.state);
            // Kept for `catch_up`, which also reads after the agent exits.
            st.transcript = Some(path.to_owned());
            if st.info.state.is_exited() {
                *reader = UsageReader::default();
                return Ok(());
            }
        }
        // The read happens without the pane lock (ADR 0002).
        let Some(usage) = reader.poll(path)? else {
            return Ok(());
        };
        let mut st = lock(&target.state);
        if st.info.state.is_exited() || st.info.usage.as_ref() == Some(&usage) {
            return Ok(());
        }
        st.info.usage = Some(usage);
        self.publish(&st);
        Ok(())
    }

    /// What the pane's agent did since its latest prompt, read from the
    /// transcript its hooks named.
    pub fn catch_up(&self, pane: PaneId) -> Result<CatchUp, CoreError> {
        let pane = self.pane(pane)?;
        let (path, cwd) = {
            let st = lock(&pane.state);
            (st.transcript.clone(), st.info.cwd.clone())
        };
        // Reads the filesystem, so not under the lock.
        let mut catch_up = catch_up::read(&path.ok_or(CoreError::NoConversation)?)?;
        let worktree = pane.worktree.as_ref().map(|wt| wt.path.as_path());
        let roots: Vec<&Path> = worktree
            .into_iter()
            .chain(cwd.as_deref().map(Path::new))
            .collect();
        for file in &mut catch_up.files {
            *file = touch::relative(file, &roots);
        }
        Ok(catch_up)
    }

    /// The agent's context window, as Claude Code reported it to
    /// `octo statusline` (ADR 0069, 0070). A size replaces the window guessed
    /// from the model, now and for the rest of the agent's run; the
    /// percentage replaces the one computed from the tokens.
    pub fn context_window(
        &self,
        pane: PaneId,
        window: Option<u64>,
        used: Option<u8>,
    ) -> Result<(), CoreError> {
        let target = self.pane(pane)?;
        // Held until the usage is published, so an older one can't follow.
        let mut reader = lock(&target.usage);
        if lock(&target.state).info.state.is_exited() {
            return Ok(());
        }
        let Some(usage) = reader.set_reported(window, used) else {
            return Ok(());
        };
        let mut st = lock(&target.state);
        if st.info.state.is_exited() || st.info.usage.as_ref() == Some(&usage) {
            return Ok(());
        }
        st.info.usage = Some(usage);
        self.publish(&st);
        Ok(())
    }

    /// A change to the agent's running sub-agents, as reported by its hooks.
    /// Changes to sub-agents it doesn't have are ignored.
    pub fn subagent(&self, pane: PaneId, op: SubagentOp) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        if !apply_subagent(&mut st.info.subagents, op) {
            return Ok(());
        }
        self.publish(&st);
        Ok(())
    }

    /// A change to the agent's todo list, as reported by its hooks. Changes
    /// to items it doesn't have are ignored.
    pub fn todo(&self, pane: PaneId, op: TodoOp) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let mut st = lock(&pane.state);
        apply_todo(&mut st.todos, op);
        let todos = progress(&st.todos);
        if st.info.todos == todos {
            return Ok(());
        }
        st.info.todos = todos;
        self.publish(&st);
        Ok(())
    }

    /// A file the agent is changing, as reported by its hooks.
    pub fn touch(&self, pane: PaneId, path: &str) -> Result<(), CoreError> {
        let pane = self.pane(pane)?;
        let cwd = lock(&pane.state).info.cwd.clone();
        let worktree = pane.worktree.as_ref().map(|wt| wt.path.as_path());
        let roots: Vec<&Path> = worktree
            .into_iter()
            .chain(cwd.as_deref().map(Path::new))
            .collect();
        // Reads the filesystem, so not under the lock.
        let path = touch::relative(path, &roots);
        let mut st = lock(&pane.state);
        touch::record(&mut st.info.touched, path, octo_protocol::now_ms());
        self.publish(&st);
        Ok(())
    }
}

/// Applies `op` and says whether the list changed.
fn apply_subagent(subs: &mut Vec<Subagent>, op: SubagentOp) -> bool {
    let cut = |text: String| text.chars().take(MAX_ACTIVITY_CHARS).collect::<String>();
    let before = subs.len();
    match op {
        SubagentOp::Start { id, kind, text } => {
            let new = Subagent {
                id,
                kind: cut(kind),
                text: cut(text),
                since: octo_protocol::now_ms(),
            };
            if let Some(old) = subs.iter_mut().find(|old| old.id == new.id) {
                let changed = old.kind != new.kind || old.text != new.text;
                if changed {
                    *old = new;
                }
                return changed;
            }
            if before < MAX_SUBAGENTS {
                subs.push(new);
            }
        }
        SubagentOp::Rename { id, to } => {
            return match subs.iter_mut().find(|sub| sub.id == id) {
                Some(sub) if id != to => {
                    sub.id = to;
                    true
                }
                _ => false,
            };
        }
        SubagentOp::Stop { id } => subs.retain(|sub| sub.id != id),
        SubagentOp::Retain { ids } => subs.retain(|sub| ids.contains(&sub.id)),
    }
    subs.len() != before
}

fn apply_todo(todos: &mut Vec<TodoItem>, op: TodoOp) {
    let cut = |text: String| text.chars().take(MAX_ACTIVITY_CHARS).collect::<String>();
    let capped = |item: TodoItem| TodoItem {
        text: cut(item.text),
        ..item
    };
    match op {
        TodoOp::Replace(items) => {
            *todos = items.into_iter().take(MAX_TODOS).map(capped).collect();
        }
        TodoOp::Add(item) => {
            let item = capped(item);
            if let Some(old) = todos.iter_mut().find(|old| old.id == item.id) {
                *old = item;
            } else if todos.len() < MAX_TODOS {
                todos.push(item);
            }
        }
        TodoOp::Update { id, status, text } => {
            if let Some(item) = todos.iter_mut().find(|item| item.id == id) {
                item.status = status.unwrap_or(item.status);
                if let Some(text) = text {
                    item.text = cut(text);
                }
            }
        }
        TodoOp::Remove { id } => todos.retain(|item| item.id != id),
    }
}

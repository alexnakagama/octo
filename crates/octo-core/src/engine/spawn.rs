//! Starting panes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use octo_protocol::{
    AgentState, ENV_PANE_ID, ENV_SOCKET, PaneId, PaneInfo, SpawnRequest, WorkspaceId,
};
use portable_pty::{CommandBuilder, PtySize, native_pty_system};

use super::restore::Reuse;
use super::{CoreError, Engine, EngineEvent};
use crate::agent::AgentTracker;
use crate::claude_settings;
use crate::manifest::SavedPane;
use crate::pane::{Pane, PaneParts, PaneState};
use crate::profile::{self, AgentHooks, AgentProfile, PromptMode};
use crate::sync::lock;
use crate::term::Emulator;
use crate::worktree::{self, Worktree};

/// Environment variables to set for a pane, as name and value.
type Env = Vec<(String, String)>;

/// What a spawn request runs.
pub(super) struct Resolved {
    pub command: Vec<String>,
    pub env: Env,
    /// The initial prompt plus Enter, to write to the PTY after start.
    pub typed: Option<Vec<u8>>,
}

impl Engine {
    pub fn spawn(&self, req: SpawnRequest) -> Result<PaneId, CoreError> {
        let req = match req.issue {
            Some(number) => self.with_issue(req, number)?,
            None => req,
        };
        let config = &self.inner.config;
        let Resolved {
            command,
            env,
            typed,
        } = resolve_command(&req, &config.profiles, config.agent_hooks.as_deref())?;
        let name = req.name.clone().unwrap_or_else(|| req.profile.clone());

        let (workspace, cwd) = Self::resolve_workspace(&lock(&self.inner.workspaces), &req)?;
        // The PTY library would silently start in the home directory instead.
        if let Some(cwd) = &cwd
            && !Path::new(cwd).is_dir()
        {
            return Err(CoreError::NoSuchFolder(cwd.clone()));
        }
        let req = SpawnRequest {
            cwd,
            workspace: Some(workspace),
            ..req
        };

        let worktree = if req.worktree {
            let cwd = match &req.cwd {
                Some(cwd) => PathBuf::from(cwd),
                None => std::env::current_dir()?,
            };
            // Git can take long, so the workspaces aren't locked meanwhile.
            let _creating = lock(&self.inner.creating);
            let wt =
                worktree::create(&cwd, &name).map_err(|e| CoreError::Worktree(e.to_string()))?;
            Some(wt)
        } else {
            None
        };

        let result = self.start_pane(&req, command, env, name, worktree.clone(), None, None);
        if result.is_ok()
            && let Some(cwd) = &req.cwd
        {
            self.name_workspace(workspace, Path::new(cwd), true);
        }
        match (&result, typed) {
            (Ok(id), Some(typed)) => self.write(*id, typed)?,
            (Err(_), _) => {
                if let Some(wt) = &worktree {
                    worktree::cleanup(wt);
                }
            }
            _ => {}
        }
        result
    }

    /// Starts `command` on a new PTY, inside `worktree` if there is one.
    /// `restoring` is the saved pane this one brings back, if any. The pane
    /// gets a new id unless `reuse` gives it one. `req` has to name a workspace.
    /// Must not be called with the workspaces locked.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start_pane(
        &self,
        req: &SpawnRequest,
        command: Vec<String>,
        env: Env,
        name: String,
        worktree: Option<Worktree>,
        restoring: Option<&SavedPane>,
        reuse: Option<Reuse>,
    ) -> Result<PaneId, CoreError> {
        let (program, args) = command.split_first().ok_or(CoreError::EmptyCommand)?;
        let workspace = req
            .workspace
            .ok_or(CoreError::NoSuchWorkspace(WorkspaceId(0)))?;
        // Held until the pane is registered, so the workspace can't vanish. It
        // may have since the caller resolved it.
        let workspaces = lock(&self.inner.workspaces);
        if !workspaces.contains_key(&workspace) {
            return Err(CoreError::NoSuchWorkspace(workspace));
        }
        let cwd = match &worktree {
            Some(wt) => Some(wt.path.to_string_lossy().into_owned()),
            None => req.cwd.clone(),
        };

        let (id, seq, size, order) = match reuse {
            Some(reuse) => (reuse.id, reuse.seq + 1, reuse.size, reuse.order),
            None => {
                let id = PaneId(self.inner.next_id.fetch_add(1, Ordering::SeqCst));
                (id, 0, *lock(&self.inner.size), id.0)
            }
        };

        let pty = native_pty_system()
            .openpty(PtySize {
                rows: size.rows,
                cols: size.cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| CoreError::Pty(e.to_string()))?;

        let mut cmd = CommandBuilder::new(program);
        cmd.args(args);
        if let Some(cwd) = &cwd {
            cmd.cwd(cwd);
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env(ENV_PANE_ID, id.to_string());
        if let Some(socket) = &self.inner.config.socket_path {
            cmd.env(ENV_SOCKET, socket);
        }
        // The request comes last, so it wins over the profile.
        for (k, v) in env.iter().chain(&req.env) {
            cmd.env(k, v);
        }

        let child = pty
            .slave
            .spawn_command(cmd)
            .map_err(|e| CoreError::Pty(format!("failed to start `{program}`: {e}")))?;
        // Drop our copy of the slave so reads see EOF when the child exits.
        drop(pty.slave);
        let reader = pty
            .master
            .try_clone_reader()
            .map_err(|e| CoreError::Pty(e.to_string()))?;
        let writer = pty
            .master
            .take_writer()
            .map_err(|e| CoreError::Pty(e.to_string()))?;

        let config = &self.inner.config;
        let scan_prompts = runs_codex(&config.profiles, req, &command);
        let turn_end_only = reports_only_turn_ends(
            &config.profiles,
            req,
            &command,
            config.agent_hooks.is_some(),
        );
        let spawned_at = octo_protocol::now_ms();
        let info = PaneInfo {
            id,
            workspace,
            name,
            profile: req.profile.clone(),
            command: command.clone(),
            cwd,
            state: AgentState::Starting,
            title: None,
            branch: worktree.as_ref().map(|wt| wt.branch.clone()),
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: restoring.and_then(|saved| saved.pr.clone()),
            pr_status: None,
            restored: restoring.is_some(),
            state_since: spawned_at,
            spawned_at,
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: Vec::new(),
            usage: None,
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: req
                .issue
                .or_else(|| restoring.and_then(|saved| saved.issue)),
            order,
            pinned: restoring.is_some_and(|saved| saved.pinned),
        };
        let state = PaneState {
            emulator: Emulator::new(size),
            seq,
            // A custom command may be an agent, whatever its profile says.
            tracker: if req.profile == "shell" && req.command.is_empty() {
                AgentTracker::for_shell(self.inner.config.heuristics)
            } else if turn_end_only {
                AgentTracker::for_turn_end_hooks(self.inner.config.heuristics)
            } else {
                AgentTracker::new(self.inner.config.heuristics)
            },
            info: info.clone(),
            pr_generation: 0,
            profile: req.profile.clone(),
            requested_command: req.command.clone(),
            // Kept until the agent reports again, in case we restart first.
            agent_session: restoring.and_then(|saved| saved.agent_session.clone()),
            changed_files: Arc::default(),
            todos: Vec::new(),
            transcript: None,
            queue: Default::default(),
            enter_at: None,
            awaiting_turn: false,
            turn_deadline: None,
            screen_prompt: None,
            scan_prompts,
            unscanned: false,
            scanned_at: None,
            chosen: None,
        };

        // Register and announce before the reader starts, so PaneAdded
        // always precedes the pane's first Output.
        let mut panes = lock(&self.inner.panes);
        let _ = self.inner.events.send(EngineEvent::PaneAdded(info));
        let pane = Pane::start(
            PaneParts {
                state,
                master: pty.master,
                child,
                reader,
                writer,
                worktree,
            },
            self.inner.events.clone(),
        )?;
        panes.insert(id, pane);
        drop(panes);
        drop(workspaces);

        tracing::info!(pane = %id, ?command, "spawned");
        Ok(id)
    }
}

/// The command a spawn request runs and the profile's env. The command is the
/// request's own if it has one, otherwise the profile's, with state hooks added
/// when `agent_hooks` is set. The initial prompt goes on the command line if the
/// profile says so, and is otherwise returned to be typed.
pub(super) fn resolve_command(
    req: &SpawnRequest,
    profiles: &[AgentProfile],
    agent_hooks: Option<&Path>,
) -> Result<Resolved, CoreError> {
    let profile = profile::resolve(profiles, &req.profile);
    let prompt = req.prompt.as_deref().filter(|p| !p.is_empty());
    let typed_prompt = |p: &str| format!("{p}\r").into_bytes();
    let (command, env, typed) = if req.command.is_empty() {
        let profile = profile.ok_or_else(|| CoreError::UnknownProfile(req.profile.clone()))?;
        let mut command = profile.command;
        if let Some(octo) = agent_hooks {
            let user_line = (profile.hooks == AgentHooks::Claude)
                .then(claude_settings::user_status_line)
                .flatten();
            command.extend(profile::hook_args(profile.hooks, octo, user_line.as_ref()));
        }
        let mut typed = None;
        if let Some(prompt) = prompt {
            match profile.prompt {
                PromptMode::Argument => {
                    command.extend(profile::prompt_args(profile.prompt, prompt));
                }
                PromptMode::Typed => typed = Some(typed_prompt(prompt)),
            }
        }
        (command, profile.env, typed)
    } else {
        // A custom command doesn't need a known profile, but gets its env.
        (
            req.command.clone(),
            profile.map(|p| p.env).unwrap_or_default(),
            prompt.map(typed_prompt),
        )
    };
    if command.is_empty() {
        return Err(CoreError::EmptyCommand);
    }
    Ok(Resolved {
        command,
        env,
        typed,
    })
}

/// Whether all the pane will hear from its agent is that a turn ended: Codex
/// without the hooks, which go on a profile's own command when `agent_hooks`
/// is set. A `codex` run by hand may have `notify` set up, so it counts too.
pub(super) fn reports_only_turn_ends(
    profiles: &[AgentProfile],
    req: &SpawnRequest,
    command: &[String],
    agent_hooks: bool,
) -> bool {
    let hooked = agent_hooks
        && req.command.is_empty()
        && profile::resolve(profiles, &req.profile)
            .is_some_and(|p| p.hooks == profile::AgentHooks::Codex);
    !hooked && runs_codex(profiles, req, command)
}

/// Whether the pane runs Codex.
pub(super) fn runs_codex(
    profiles: &[AgentProfile],
    req: &SpawnRequest,
    command: &[String],
) -> bool {
    program_name(command).is_some_and(|name| name == "codex")
        || (req.command.is_empty()
            && profile::resolve(profiles, &req.profile)
                .is_some_and(|p| p.hooks == profile::AgentHooks::Codex))
}

pub(super) fn program_name(command: &[String]) -> Option<&std::ffi::OsStr> {
    Path::new(command.first()?).file_name()
}

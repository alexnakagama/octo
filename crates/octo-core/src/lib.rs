//! The octo session engine (ADR 0001): owns panes, their PTYs, a terminal
//! emulator per pane, and agent state. It knows nothing about sockets or
//! user interfaces; callers drive it with method calls and observe it through
//! [`Engine::subscribe`].

pub mod agent;
mod catch_up;
pub mod claude_settings;
mod command;
mod engine;
mod folder;
mod issue;
mod launch;
pub mod manifest;
mod overlap;
mod pace;
mod pane;
mod pr;
pub mod profile;
mod prompt;
mod sync;
pub mod term;
mod touch;
mod usage;
mod worktree;

pub use engine::{CoreError, Engine, EngineConfig, EngineEvent, Snapshot};
pub use overlap::default_ignore;
pub use prompt::{Checks, Menu, MenuOption, asks_for_text};

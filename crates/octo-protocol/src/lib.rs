//! The wire protocol between the octo daemon and its clients (ADR 0004).
//!
//! Every message is a frame: a `u32` big-endian length followed by a
//! `postcard`-encoded [`ClientMsg`] or [`ServerMsg`]. The first client message
//! must be [`ClientMsg::Hello`]; the server answers with
//! [`ServerMsg::Welcome`] or [`ServerMsg::Error`].

mod frame;
mod messages;
pub mod paths;
pub mod version;

pub use frame::{FrameError, MAX_FRAME_LEN, read_msg, write_msg};
pub use messages::*;

/// Bump on every incompatible change to the messages below.
pub const PROTOCOL_VERSION: u32 = 37;

/// The current wall-clock time in Unix epoch milliseconds, or 0 if the clock
/// is before the epoch.
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Environment variable holding the pane id, set in every pane's environment.
pub const ENV_PANE_ID: &str = "OCTO_PANE_ID";
/// Environment variable holding the daemon socket path, set in every pane.
pub const ENV_SOCKET: &str = "OCTO_SOCKET";

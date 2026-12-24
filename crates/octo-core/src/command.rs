//! Running programs that may hang, with a deadline.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

/// The pause between checks on a running command grows from the first to the
/// second: most git commands are done within a few milliseconds.
const FIRST_POLL: Duration = Duration::from_millis(1);
const MAX_POLL: Duration = Duration::from_millis(10);

/// How long a command that ran out of time gets to clean up after itself.
const TERM_GRACE: Duration = Duration::from_secs(2);

/// How a command ended, and what it said.
pub(crate) struct Finished {
    pub status: ExitStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// Runs `command`, feeding it `input`, and returns `None` if it had to be
/// stopped after `timeout`. Input and output go through temporary files: a
/// stopped command can leave children holding its pipes open.
pub(crate) fn run(
    mut command: Command,
    input: &[u8],
    timeout: Duration,
) -> io::Result<Option<Finished>> {
    let stdin = if input.is_empty() {
        Stdio::null()
    } else {
        let mut file = tempfile::tempfile()?;
        file.write_all(input)?;
        file.rewind()?;
        Stdio::from(file)
    };
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let mut child = command
        .stdin(stdin)
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?))
        .spawn()?;
    let Some(status) = wait(&mut child, timeout)? else {
        stop(&mut child);
        return Ok(None);
    };
    Ok(Some(Finished {
        status,
        stdout: contents(&mut stdout)?,
        stderr: contents(&mut stderr)?,
    }))
}

/// Waits for `child` to exit; `None` if it is still running after `timeout`.
fn wait(child: &mut Child, timeout: Duration) -> io::Result<Option<ExitStatus>> {
    let deadline = Instant::now() + timeout;
    let mut pause = FIRST_POLL;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if Instant::now() >= deadline {
            return Ok(None);
        }
        std::thread::sleep(pause);
        pause = (pause * 2).min(MAX_POLL);
    }
}

/// Asks `child` to end before killing it: git then removes its lock files and
/// a half-made worktree.
fn stop(child: &mut Child) {
    if let Ok(pid) = i32::try_from(child.id()) {
        let _ = kill(Pid::from_raw(pid), Signal::SIGTERM);
    }
    if !matches!(wait(child, TERM_GRACE), Ok(Some(_))) {
        let _ = child.kill();
        let _ = child.wait();
    }
}

fn contents(file: &mut File) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn passes_input_and_returns_both_outputs() {
        let script = "cat; echo why >&2; exit 3";
        let done = run(sh(script), b"in", Duration::from_secs(10)).unwrap();
        let done = done.unwrap();
        assert_eq!(done.status.code(), Some(3));
        assert_eq!(done.stdout, b"in");
        assert_eq!(done.stderr, b"why\n");
    }

    #[test]
    fn a_command_out_of_time_can_clean_up() {
        let dir = tempfile::tempdir().unwrap();
        let cleaned = dir.path().join("cleaned");
        let script = format!(
            "trap 'touch {}; exit 1' TERM; while :; do sleep 0.01; done",
            cleaned.display()
        );
        let done = run(sh(&script), b"", Duration::from_millis(300)).unwrap();
        assert!(done.is_none());
        assert!(cleaned.exists());
    }

    #[test]
    fn a_command_that_ignores_the_request_to_end_is_killed() {
        let started = Instant::now();
        let script = "trap '' TERM; while :; do sleep 0.01; done";
        let done = run(sh(script), b"", Duration::from_millis(100)).unwrap();
        assert!(done.is_none());
        assert!(started.elapsed() < TERM_GRACE + Duration::from_secs(3));
    }
}

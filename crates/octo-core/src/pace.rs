//! When to measure a worktree again, and what of the last answer still holds.
//! Asking git takes several processes, so a worktree nobody works in is asked
//! about rarely, and what depends only on git's own files is kept until they
//! change.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use octo_protocol::BaseStatus;

use crate::worktree::Worktree;

/// A worktree is still measured every time for this long after the last sign
/// of work: a program can change files after its last output.
const SETTLE: Duration = Duration::from_secs(10);

/// How often a quiet worktree is measured, for changes made by a program octo
/// doesn't see. Also how long [`Refs`] are trusted.
pub(crate) const QUIET_EVERY: Duration = Duration::from_secs(30);

/// The state of the files where git keeps a worktree's index, `HEAD` and
/// branches. As long as it is the same, so are the answers in [`Refs`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stamp(Vec<Option<(u64, u64, i64, i64)>>);

impl Stamp {
    /// Reads no more than a few small files. `None` if the worktree isn't laid
    /// out as expected.
    pub fn read(wt: &Worktree) -> Option<Stamp> {
        let link = fs::read_to_string(wt.path.join(".git")).ok()?;
        let git_dir = wt.path.join(link.strip_prefix("gitdir:")?.trim());
        let common = git_dir.join(fs::read_to_string(git_dir.join("commondir")).ok()?.trim());
        let head = fs::read_to_string(git_dir.join("HEAD")).ok()?;
        let mut files: Vec<PathBuf> = ["HEAD", "MERGE_HEAD", "index"]
            .iter()
            .map(|name| git_dir.join(name))
            .collect();
        files.push(common.join("packed-refs"));
        // Instead of the others, in a repository with the newer ref format.
        files.push(common.join("reftable/tables.list"));
        if let Some(reference) = head.strip_prefix("ref:") {
            files.push(common.join(reference.trim()));
        }
        if let Some(branch) = &wt.base_branch {
            files.push(common.join("refs/heads").join(branch));
        }
        Some(Stamp(files.iter().map(|file| state(file)).collect()))
    }
}

/// `None` if there is no such file.
fn state(file: &Path) -> Option<(u64, u64, i64, i64)> {
    let meta = fs::metadata(file).ok()?;
    Some((meta.ino(), meta.len(), meta.mtime(), meta.mtime_nsec()))
}

/// What git's own files say about a worktree, whatever is in its checkout.
#[derive(Debug, Clone)]
pub(crate) struct Refs {
    /// The commit its changes are counted from.
    pub fork: String,
    pub base: Option<BaseStatus>,
}

/// Kept per pane between measurements.
#[derive(Debug, Default)]
pub(crate) struct Pace {
    /// The pane's sequence number when last looked at.
    seq: u64,
    stamp: Option<Stamp>,
    /// When there last was a sign of work.
    active_at: Option<Instant>,
    measured_at: Option<Instant>,
    refs: Option<(Stamp, Instant, Refs)>,
}

impl Pace {
    /// Whether to measure now. `seq` grows with the pane's output; `working`
    /// is for an agent that is busy without any.
    pub fn due(&mut self, now: Instant, seq: u64, working: bool, stamp: Option<&Stamp>) -> bool {
        let first = self.measured_at.is_none();
        if first || working || seq != self.seq || stamp != self.stamp.as_ref() {
            self.active_at = Some(now);
        }
        self.seq = seq;
        self.stamp = stamp.cloned();
        let within = |at: Option<Instant>, time| {
            at.is_some_and(|at| now.saturating_duration_since(at) < time)
        };
        let due = within(self.active_at, SETTLE) || !within(self.measured_at, QUIET_EVERY);
        if due {
            self.measured_at = Some(now);
        }
        due
    }

    /// The answers kept for `stamp`, unless they are old.
    pub fn refs(&self, now: Instant, stamp: Option<&Stamp>) -> Option<Refs> {
        let (kept_for, at, refs) = self.refs.as_ref()?;
        let holds = Some(kept_for) == stamp && now.saturating_duration_since(*at) < QUIET_EVERY;
        holds.then(|| refs.clone())
    }

    /// Keeps `refs`, which git gave after `stamp` was read.
    pub fn keep(&mut self, now: Instant, stamp: Option<Stamp>, refs: Refs) {
        self.refs = stamp.map(|stamp| (stamp, now, refs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::worktree;
    use crate::worktree::tests::{repo, run};

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    const TICK: Duration = Duration::from_secs(2);

    /// How many of `ticks` measurements from `start` on are due.
    fn count(pace: &mut Pace, start: Instant, ticks: u32, seq: u64, working: bool) -> usize {
        (0..ticks)
            .filter(|&n| pace.due(start + TICK * n, seq, working, None))
            .count()
    }

    #[test]
    fn a_quiet_worktree_is_measured_rarely() {
        let (mut pace, start) = (Pace::default(), Instant::now());
        // While it settles, at 0 to 8 s.
        assert_eq!(count(&mut pace, start, 5, 0, false), 5);
        // Then once per `QUIET_EVERY`.
        assert_eq!(count(&mut pace, start + TICK * 5, 60, 0, false), 4);
    }

    #[test]
    fn work_brings_the_full_pace_back() {
        let (mut pace, start) = (Pace::default(), Instant::now());
        count(&mut pace, start, 20, 0, false);
        let later = start + TICK * 20;
        assert!(!pace.due(later, 0, false, None));
        // Output, then the time to settle.
        assert_eq!(count(&mut pace, later, 5, 1, false), 5);
        assert!(!pace.due(later + TICK * 5, 1, false, None));
        // An agent that works in silence.
        assert_eq!(count(&mut pace, later + TICK * 6, 30, 1, true), 30);
    }

    #[test]
    fn the_stamp_follows_commits_on_both_branches_and_the_index() -> TestResult {
        let repo = repo()?;
        let wt = worktree::create(repo.path(), "a")?;
        let first = Stamp::read(&wt).ok_or("no stamp")?;
        std::fs::write(wt.path.join("file"), "x")?;
        assert_eq!(Stamp::read(&wt).as_ref(), Some(&first));

        run(&wt.path, &["add", "file"])?;
        let added = Stamp::read(&wt).ok_or("no stamp")?;
        assert_ne!(added, first);
        run(&wt.path, &["commit", "-q", "-m", "work"])?;
        let committed = Stamp::read(&wt).ok_or("no stamp")?;
        assert_ne!(committed, added);
        run(
            repo.path(),
            &["commit", "-q", "--allow-empty", "-m", "base"],
        )?;
        let base_moved = Stamp::read(&wt).ok_or("no stamp")?;
        assert_ne!(base_moved, committed);
        run(repo.path(), &["pack-refs", "--all"])?;
        assert_ne!(Stamp::read(&wt), Some(base_moved));
        Ok(())
    }

    #[test]
    fn refs_hold_for_their_stamp_and_a_while() {
        let (mut pace, now) = (Pace::default(), Instant::now());
        let stamp = Stamp(vec![None]);
        let refs = Refs {
            fork: "abc".into(),
            base: None,
        };
        pace.keep(now, Some(stamp.clone()), refs.clone());
        assert!(pace.refs(now + TICK, Some(&stamp)).is_some());
        assert!(pace.refs(now + TICK, Some(&Stamp(Vec::new()))).is_none());
        assert!(pace.refs(now + TICK, None).is_none());
        assert!(pace.refs(now + QUIET_EVERY, Some(&stamp)).is_none());
        // Without a stamp nothing tells when they stop holding.
        pace.keep(now, None, refs);
        assert!(pace.refs(now, None).is_none());
    }
}

use super::*;
use octo_protocol::{HookEvent, Overlap, PrChecks, PrState, PrStatus};

#[test]
fn refresh_changes_reports_each_change_once() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    engine.refresh_changes();
    std::fs::write(path.join("new.txt"), "work")?;
    let mut rx = engine.subscribe();

    engine.refresh_changes();
    engine.refresh_changes();

    // Nothing ticks the engine here, so only the stat can cause updates.
    assert!(matches!(
        rx.try_recv(),
        Ok(EngineEvent::PaneUpdated(info)) if info.changes.map(|c| c.files) == Some(1)
    ));
    assert!(rx.try_recv().is_err());
    assert_eq!(engine.panes()[0].changes.map(|c| c.files), Some(1));
    engine.shutdown();
    Ok(())
}

#[test]
fn a_quiet_worktree_is_left_alone_until_something_moves() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    engine.spawn(in_worktree(repo.path(), "sleep 30"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    let files = || engine.panes()[0].changes.map(|c| c.files);
    let behind = || engine.panes()[0].base.as_ref().map(|b| b.behind);
    let start = Instant::now();
    let at = |secs| engine.refresh_changes_at(start + Duration::from_secs(secs));
    at(0);
    assert_eq!((files(), behind()), (Some(0), Some(0)));

    // Settled, so a change without a sign of work waits its turn.
    at(12);
    at(14);
    std::fs::write(path.join("new.txt"), "work")?;
    at(24);
    assert_eq!(files(), Some(0));
    at(45);
    assert_eq!(files(), Some(1));

    // The base branch moving is seen at once.
    at(60);
    crate::worktree::tests::run(
        repo.path(),
        &["commit", "-q", "--allow-empty", "-m", "base"],
    )?;
    at(62);
    assert_eq!(behind(), Some(1));
    engine.shutdown();
    Ok(())
}

#[test]
fn refresh_changes_lists_changed_files() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    std::fs::write(path.join("new.txt"), "work")?;
    engine.refresh_changes();
    let mut rx = engine.subscribe();

    // Same size of change, so only the list differs.
    std::fs::rename(path.join("new.txt"), path.join("other.txt"))?;
    engine.refresh_changes();
    engine.refresh_changes();

    assert!(matches!(
        rx.try_recv(),
        Ok(EngineEvent::PaneUpdated(info)) if info.changed_files == ["other.txt"]
    ));
    assert!(rx.try_recv().is_err());
    engine.shutdown();
    Ok(())
}

#[test]
fn refresh_changes_reports_overlaps_between_worktrees() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let a = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let b = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    for info in engine.panes() {
        let path = PathBuf::from(info.cwd.ok_or("no cwd")?);
        std::fs::write(path.join("new.txt"), "work")?;
    }
    let overlaps = |id: PaneId| -> Result<Vec<Overlap>, CoreError> {
        Ok(lock(&engine.pane(id)?.state).info.overlaps.clone())
    };
    let with = |pane| Overlap {
        pane,
        files: vec!["new.txt".into()],
        total: 1,
    };
    engine.refresh_changes();
    assert_eq!(overlaps(a)?, [with(b)]);
    assert_eq!(overlaps(b)?, [with(a)]);

    // Nothing changed, so nothing is published.
    let mut rx = engine.subscribe();
    engine.refresh_changes();
    assert!(rx.try_recv().is_err());

    lock(&engine.pane(b)?.state).info.pr_status = Some(PrStatus {
        state: PrState::Merged,
        checks: PrChecks::None,
        changes_requested: false,
        approved: false,
    });
    engine.refresh_changes();
    assert_eq!(overlaps(a)?, []);
    assert_eq!(overlaps(b)?, []);

    lock(&engine.pane(b)?.state).info.pr_status = None;
    engine.refresh_changes();
    assert_eq!(overlaps(a)?, [with(b)]);
    engine.close(b)?;
    engine.refresh_changes();
    assert_eq!(overlaps(a)?, []);
    engine.shutdown();
    Ok(())
}

#[test]
fn merge_commits_the_work_and_closes_the_pane() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);

    // A refused merge leaves the pane alone.
    assert!(matches!(engine.merge(id), Err(CoreError::Worktree(_))));
    assert_eq!(engine.panes().len(), 1);

    std::fs::write(path.join("new.txt"), "work")?;
    assert!(engine.diff(id)?.0.contains("+++ b/new.txt"));
    let notice = engine.merge(id)?;

    assert!(notice.starts_with("merged octo/test into "), "{notice}");
    assert!(engine.panes().is_empty());
    assert!(repo.path().join("new.txt").exists());
    assert!(!path.exists());
    Ok(())
}

#[test]
fn update_brings_the_base_in_and_reports_conflicts() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let commit = |name: &str, content: &str| -> TestResult {
        std::fs::write(repo.path().join(name), content)?;
        crate::worktree::tests::run(repo.path(), &["add", name])?;
        crate::worktree::tests::run(repo.path(), &["commit", "--quiet", "-m", name])?;
        Ok(())
    };
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    let base = || engine.panes()[0].base.clone().ok_or("not measured");
    assert!(engine.update(id)?.contains(" is up to date with "));

    commit("base.txt", "base")?;
    engine.refresh_changes();
    assert_eq!(base()?.behind, 1);
    engine.hook(id, HookEvent::Working, None, None)?;
    assert!(matches!(
        engine.update(id),
        Err(CoreError::Worktree(m)) if m == "the agent is working"
    ));
    assert!(!path.join("base.txt").exists());
    engine.hook(id, HookEvent::Idle, None, None)?;

    let notice = engine.update(id)?;
    assert!(notice.starts_with("merged 1 commit from "), "{notice}");
    assert!(path.join("base.txt").exists());
    assert_eq!(base()?.behind, 0);

    std::fs::write(path.join("a.txt"), "theirs\n")?;
    commit("a.txt", "ours\n")?;
    for result in [engine.merge(id), engine.update(id)] {
        assert!(
            matches!(result, Err(CoreError::Conflict { ref files }) if files == &["a.txt"]),
            "{result:?}"
        );
    }
    assert_eq!(base()?.conflicts, ["a.txt"]);
    assert!(!engine.panes()[0].state.is_exited());
    engine.shutdown();
    Ok(())
}

#[test]
fn update_refuses_an_exited_pane() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine.spawn(in_worktree(repo.path(), "exit 0"))?;
    wait_for(
        &mut rx,
        |ev| matches!(ev, EngineEvent::PaneUpdated(info) if info.state.is_exited()),
    );

    assert!(matches!(
        engine.update(id),
        Err(CoreError::Worktree(m)) if m == "the pane has exited"
    ));
    Ok(())
}

#[test]
fn discard_deletes_the_work_and_closes_the_pane() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    std::fs::write(path.join("new.txt"), "work")?;

    assert_eq!(engine.discard(id)?, "discarded octo/test");

    assert!(engine.panes().is_empty());
    assert!(!path.exists());
    Ok(())
}

#[test]
fn review_needs_a_worktree() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(sh("sleep 5")).unwrap();
    for result in [
        engine.diff(id).map(drop),
        engine.merge(id).map(drop),
        engine.discard(id).map(drop),
    ] {
        assert!(matches!(result, Err(CoreError::Worktree(m)) if m == "pane has no worktree"));
    }
    assert_eq!(engine.panes().len(), 1);
    engine.shutdown();
}

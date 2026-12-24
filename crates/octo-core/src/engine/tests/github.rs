use super::*;
use std::path::Path;

use octo_protocol::HookEvent;

use crate::engine::github::Publishing;
use crate::profile::{AgentHooks, PromptMode};

#[test]
fn open_pr_opens_one_and_then_pushes_to_it() -> TestResult {
    let f = crate::pr::tests::Fixture::new()?;
    crate::worktree::tests::run(
        f.repo.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "local"],
    )?;
    let config = || EngineConfig {
        gh: f.gh(),
        ..EngineConfig::default()
    };
    let engine = Engine::new(config());
    let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    std::fs::write(path.join("one.txt"), "one\n")?;

    assert_eq!(
        engine.open_pr(id, Some("Title"))?,
        format!(
            "opened PR #7: https://github.com/o/r/pull/7 (includes 1 unpushed commit of {})",
            f.base
        )
    );
    let pr = engine.panes()[0].pr.clone().ok_or("no pr")?;
    assert_eq!((pr.number, pr.branch.as_str()), (7, "octo/test"));

    std::fs::write(path.join("two.txt"), "two\n")?;
    let notice = engine.open_pr(id, None)?;
    assert!(notice.starts_with("pushed to PR #7: "), "{notice}");
    let head = crate::worktree::tests::run(&path, &["rev-parse", "HEAD"])?;
    assert_eq!(f.remote_tip("octo/test")?, head);

    // Saved, and restored with the pane.
    let (_, saved) = engine.saved();
    engine.shutdown();
    let engine = Engine::new(config());
    let id = engine.restore(&saved[0], WorkspaceId(1))?;
    assert_eq!(engine.panes()[0].pr, Some(pr));

    f.set("state", "MERGED")?;
    assert!(matches!(
        engine.open_pr(id, None),
        Err(CoreError::Worktree(m)) if m.starts_with("PR #7 is no longer open")
    ));
    assert_eq!(engine.panes()[0].pr, None);
    assert_eq!(engine.saved().1[0].pr, None);
    engine.shutdown();
    Ok(())
}

/// An engine whose `gh` is the fixture's, with a `fake` agent that prints
/// its arguments.
fn issue_engine(f: &crate::pr::tests::Fixture) -> Engine {
    let mut profiles = profile::builtin();
    let script = "echo \"args:$*\"; sleep 5";
    profiles.push(AgentProfile {
        name: "fake".into(),
        command: ["sh", "-c", script, "sh"].map(String::from).to_vec(),
        hooks: AgentHooks::None,
        env: Vec::new(),
        prompt: PromptMode::Argument,
    });
    Engine::new(EngineConfig {
        gh: f.gh(),
        profiles,
        ..EngineConfig::default()
    })
}

fn from_issue(repo: &Path, profile: &str) -> SpawnRequest {
    SpawnRequest {
        cwd: Some(repo.to_string_lossy().into_owned()),
        issue: Some(142),
        prompt: Some("only the CLI".into()),
        ..SpawnRequest::profile(profile)
    }
}

const ISSUE: &str = r#"{"number":142,"title":"Fix login","body":"It breaks",
        "url":"https://github.com/o/r/issues/142","comments":[]}"#;

#[test]
fn spawn_from_issue_prompts_the_agent_and_remembers_the_issue() -> TestResult {
    let f = crate::pr::tests::Fixture::new()?;
    f.set("issue", ISSUE)?;
    let engine = issue_engine(&f);
    let mut rx = engine.subscribe();

    engine.spawn(from_issue(f.repo.path(), "fake"))?;
    wait_for_output(&mut rx, "only the CLI");
    let pane = engine.panes()[0].clone();
    assert_eq!(pane.name, "issue-142-fix-login");
    assert_eq!(pane.branch.as_deref(), Some("octo/issue-142-fix-login"));
    assert_eq!(pane.issue, Some(142));

    let saved = engine.saved().1;
    assert_eq!(saved[0].issue, Some(142));
    engine.shutdown();
    let engine = issue_engine(&f);
    engine.restore(&saved[0], WorkspaceId(1))?;
    assert_eq!(engine.panes()[0].issue, Some(142));
    engine.shutdown();
    Ok(())
}

#[test]
fn spawn_from_issue_creates_nothing_when_it_fails() -> TestResult {
    let f = crate::pr::tests::Fixture::new()?;
    let engine = issue_engine(&f);
    // `gh` has no such issue.
    assert!(engine.spawn(from_issue(f.repo.path(), "fake")).is_err());

    f.set("issue", ISSUE)?;
    // Its lines would run as commands.
    assert!(matches!(
        engine.spawn(from_issue(f.repo.path(), "shell")),
        Err(CoreError::Issue(_))
    ));
    assert!(engine.panes().is_empty());
    assert!(!f.repo.path().join(".octo").exists());
    Ok(())
}

#[test]
fn open_pr_closes_the_issue_it_was_started_from() -> TestResult {
    let f = crate::pr::tests::Fixture::new()?;
    f.set("issue", ISSUE)?;
    let engine = issue_engine(&f);
    let mut rx = engine.subscribe();
    let id = engine.spawn(from_issue(f.repo.path(), "fake"))?;
    wait_for_output(&mut rx, "only the CLI");
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    std::fs::write(path.join("one.txt"), "one\n")?;
    engine.hook(id, HookEvent::Idle, None, None)?;

    engine.open_pr(id, Some("Title"))?;
    let body = std::fs::read_to_string(f.gh_dir.path().join("body"))?;
    assert!(body.ends_with("\nCloses #142\n"), "{body}");
    engine.shutdown();
    Ok(())
}

fn pr_checks(engine: &Engine) -> Option<octo_protocol::PrChecks> {
    engine.panes()[0].pr_status.map(|status| status.checks)
}

#[test]
fn refresh_prs_publishes_changes_and_stops_at_merged() -> TestResult {
    use octo_protocol::PrChecks;

    let f = crate::pr::tests::Fixture::new()?;
    let engine = Engine::new(EngineConfig {
        gh: f.gh(),
        ..EngineConfig::default()
    });
    let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    std::fs::write(path.join("one.txt"), "one\n")?;
    let answer = |state, checks| crate::pr::tests::graphql(state, "abc", "", checks);
    let failed = r#"{"state":"FAILURE"}"#;
    // Without a pull request there is nothing to ask.
    f.set("graphql", &answer("OPEN", failed))?;
    engine.refresh_prs();
    assert_eq!(pr_checks(&engine), None);
    engine.open_pr(id, Some("Title"))?;
    let mut rx = engine.subscribe();
    let mut published = move || {
        std::iter::from_fn(|| rx.try_recv().ok())
            .filter(|ev| matches!(ev, EngineEvent::PaneUpdated(_)))
            .count()
    };

    engine.refresh_prs();
    engine.refresh_prs();
    assert_eq!(published(), 1);
    assert_eq!(pr_checks(&engine), Some(PrChecks::Failing));

    // A failed poll keeps the old status.
    f.set("graphql", "not json")?;
    engine.refresh_prs();
    assert_eq!(pr_checks(&engine), Some(PrChecks::Failing));

    // A push outdates it.
    engine.open_pr(id, None)?;
    assert_eq!(pr_checks(&engine), None);

    f.set("graphql", &answer("MERGED", ""))?;
    engine.refresh_prs();
    f.set("graphql", &answer("OPEN", failed))?;
    engine.refresh_prs();
    assert_eq!(pr_checks(&engine), Some(PrChecks::None));
    engine.shutdown();
    Ok(())
}

#[test]
fn refresh_prs_drops_an_answer_older_than_a_push() -> TestResult {
    let f = crate::pr::tests::Fixture::new()?;
    let engine = Engine::new(EngineConfig {
        gh: f.gh(),
        ..EngineConfig::default()
    });
    let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    std::fs::write(path.join("one.txt"), "one\n")?;
    engine.open_pr(id, Some("Title"))?;
    // The stand-in blocks on the pipe until the answer is written.
    let pipe = f.gh_dir.path().join("graphql");
    assert!(
        std::process::Command::new("mkfifo")
            .arg(&pipe)
            .status()?
            .success()
    );

    std::thread::scope(|scope| -> TestResult {
        scope.spawn(|| engine.refresh_prs());
        // Opens only once `gh` is reading.
        let mut answer = std::fs::OpenOptions::new().write(true).open(&pipe)?;
        let pushed = engine.open_pr(id, None);
        let old = crate::pr::tests::graphql("OPEN", "abc", "", "");
        std::io::Write::write_all(&mut answer, old.as_bytes())?;
        pushed?;
        Ok(())
    })?;

    assert_eq!(engine.panes()[0].pr_status, None);
    engine.shutdown();
    Ok(())
}

#[test]
fn clean_up_pr_removes_only_what_was_merged() -> TestResult {
    use crate::worktree::tests::run;

    let f = crate::pr::tests::Fixture::new()?;
    let engine = Engine::new(EngineConfig {
        gh: f.gh(),
        ..EngineConfig::default()
    });
    let id = engine.spawn(in_worktree(f.repo.path(), "sleep 5"))?;
    let path = PathBuf::from(engine.panes()[0].cwd.clone().ok_or("no cwd")?);
    let refused = || match engine.clean_up_pr(id) {
        Err(CoreError::Worktree(m)) => m,
        other => format!("{other:?}"),
    };
    let answer = |state, head: &str| crate::pr::tests::graphql(state, head, "", "");
    assert_eq!(refused(), "pane has no pull request");

    std::fs::write(path.join("one.txt"), "one\n")?;
    engine.open_pr(id, Some("Title"))?;
    let pushed = run(&path, &["rev-parse", "HEAD"])?;
    f.set("graphql", &answer("OPEN", &pushed))?;
    assert_eq!(refused(), "PR #7 is not merged");

    f.set("graphql", &answer("MERGED", &pushed))?;
    engine.hook(id, HookEvent::Working, None, None)?;
    assert_eq!(refused(), "the agent is working");
    engine.hook(id, HookEvent::Idle, None, None)?;

    std::fs::write(path.join("two.txt"), "two\n")?;
    assert_eq!(refused(), "the worktree has uncommitted changes");
    run(&path, &["add", "two.txt"])?;
    run(&path, &["commit", "--quiet", "-m", "two"])?;
    assert_eq!(refused(), "the worktree has commits that PR #7 doesn't");
    f.set("graphql", &answer("MERGED", &"0".repeat(40)))?;
    assert_eq!(refused(), "the worktree has commits that PR #7 doesn't");
    run(&path, &["reset", "--quiet", "--hard", &pushed])?;

    f.set("graphql", &answer("MERGED", &pushed))?;
    assert_eq!(
        engine.clean_up_pr(id)?,
        "removed octo/test after PR #7 was merged"
    );
    assert!(engine.panes().is_empty());
    assert!(!path.exists());
    assert_eq!(run(f.repo.path(), &["branch", "--list", "octo/test"])?, "");
    Ok(())
}

#[test]
fn open_pr_refuses_and_can_be_retried() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(in_worktree(repo.path(), "sleep 5"))?;
    let refused = |title| match engine.open_pr(id, title) {
        Err(CoreError::Worktree(m)) => m,
        other => format!("{other:?}"),
    };

    assert_eq!(refused(None), "a pull request needs a title");
    assert_eq!(refused(Some("  ")), "a pull request needs a title");
    engine.hook(id, HookEvent::Working, None, None)?;
    assert_eq!(refused(Some("t")), "the agent is working");
    engine.hook(id, HookEvent::Idle, None, None)?;
    {
        let _first = Publishing::start(&engine.inner.publishing, id).ok_or("taken")?;
        assert_eq!(refused(Some("t")), "already pushing this pane");
        assert_eq!(refused(Some("t")), "already pushing this pane");
    }
    // Every refusal above let go of the pane.
    assert!(refused(Some("t")).contains("has no remote"));
    assert!(refused(Some("t")).contains("has no remote"));
    engine.shutdown();
    Ok(())
}

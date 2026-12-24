use super::*;

#[test]
fn launch_is_asked_once_per_folder() {
    let mut a = app(Vec::new());
    let asks = |cwd: &str| {
        vec![
            Action::Send(ClientMsg::RepoInfo { cwd: cwd.into() }),
            Action::Send(ClientMsg::GithubInfo { cwd: cwd.into() }),
        ]
    };
    a.tick();
    assert_eq!(a.take_actions(), asks("/repo"));
    a.tick();
    assert!(a.take_actions().is_empty());

    a.on_server(ServerMsg::WorkspaceUpdated(WorkspaceInfo {
        cwd: Some("/other".into()),
        ..ws(1, "main")
    }));
    a.tick();
    assert_eq!(a.take_actions(), asks("/other"));

    a.open_spawn(0, None);
    assert_eq!(a.launch, None);
    a.tick();
    assert_eq!(a.take_actions(), asks("/other"));
}

#[test]
fn launch_keeps_only_replies_for_its_folder() {
    let mut a = app(Vec::new());
    a.tick();
    let repo = |cwd: &str| ServerMsg::RepoInfo {
        cwd: cwd.into(),
        info: RepoInfo::default(),
    };
    let github = |cwd: &str| ServerMsg::GithubInfo {
        cwd: cwd.into(),
        status: GithubStatus::OpenIssues(4),
    };
    a.on_server(repo("/old"));
    a.on_server(github("/old"));
    let launch = a.launch.as_ref().unwrap();
    assert_eq!((&launch.repo, &launch.github), (&None, &None));

    a.on_server(repo("/repo"));
    a.on_server(github("/repo"));
    let launch = a.launch.as_ref().unwrap();
    assert_eq!(launch.repo, Some(RepoInfo::default()));
    assert_eq!(launch.github, Some(GithubStatus::OpenIssues(4)));
}

#[test]
fn launch_clears_when_a_pane_appears() {
    let mut a = app(Vec::new());
    a.tick();
    a.take_actions();
    a.on_server(ServerMsg::PaneAdded(info(1, AgentState::Idle)));
    a.tick();
    assert_eq!(a.launch, None);
    assert!(!a.take_actions().iter().any(|x| matches!(
        x,
        Action::Send(ClientMsg::RepoInfo { .. } | ClientMsg::GithubInfo { .. })
    )));
}

#[test]
fn prefix_i_picks_issues_from_the_welcome_form() {
    let mut a = app(Vec::new());
    a.on_key(prefix());
    let actions = a.on_key(press(KeyCode::Char('I')));
    assert_eq!(a.mode, Mode::Issues);
    assert_eq!(a.spawn, None);
    assert!(matches!(
        actions.as_slice(),
        [Action::Send(ClientMsg::ListIssues { .. })]
    ));
}

#[test]
fn prefix_i_keeps_a_typed_task() {
    let mut a = app(Vec::new());
    a.on_key(press(KeyCode::Char('x')));
    a.on_key(prefix());
    assert!(a.on_key(press(KeyCode::Char('I'))).is_empty());
    assert_eq!(a.mode, Mode::Spawn);
    assert_eq!(a.spawn.as_ref().unwrap().task, "x");
    assert_eq!(a.flash(), Some("clear the task to pick issues"));
}

#[test]
fn prefix_i_needs_the_prefix_right_before_it() {
    let mut a = app(Vec::new());
    a.on_key(prefix());
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Spawn, "swallowed");
    a.on_key(press(KeyCode::Char('I')));
    assert_eq!(a.spawn.as_ref().unwrap().task, "I");
}

#[test]
fn prefix_i_is_ignored_by_a_form_over_panes() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.open_spawn(0, None);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('I')));
    assert_eq!(a.spawn.as_ref().unwrap().task, "I");
}

#[test]
fn issue_picker_opens_lists_and_closes() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_key(prefix());
    let actions = a.on_key(press(KeyCode::Char('I')));
    assert_eq!(a.mode, Mode::Issues);
    assert!(matches!(
        actions.as_slice(),
        [Action::Send(ClientMsg::ListIssues { .. })]
    ));
    a.on_server(ServerMsg::Issues {
        issues: vec![issue(142), issue(150)],
    });
    a.on_key(press(KeyCode::Char(' ')));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Char(' ')));
    assert_eq!(a.issues.as_ref().unwrap().picked(), [142, 150]);
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.issues, None);
}

#[test]
fn issue_picker_closes_with_a_flash_when_listing_fails() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.run_command(Command::Issues);
    a.on_server(ServerMsg::Error {
        message: "gh is not logged in".into(),
    });
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.issues, None);
    assert!(format!("{:?}", a.flash()).contains("gh is not logged in"));
}

#[test]
fn issue_picker_spawns_one_agent_per_issue() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.run_command(Command::Issues);
    a.on_server(ServerMsg::Issues {
        issues: vec![issue(142), issue(150)],
    });
    a.on_key(press(KeyCode::Char(' ')));
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Char(' ')));
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Spawn);
    assert_eq!(a.spawn.as_ref().unwrap().issues, [142, 150]);
    a.on_key(press(KeyCode::Char('x')));
    let sent: Vec<_> = a
        .on_key(press(KeyCode::Enter))
        .into_iter()
        .map(|action| match action {
            Action::Send(ClientMsg::Spawn(req)) => req,
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    assert_eq!(
        sent.iter().map(|r| r.issue).collect::<Vec<_>>(),
        [Some(142), Some(150)]
    );
    for req in sent {
        assert!(req.worktree);
        assert_eq!(req.name, None);
        assert_eq!(req.prompt.as_deref(), Some("x"));
    }
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn resync_closes_a_loading_issue_picker() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.open_issues();
    a.go_offline("link down".into());
    a.resync(welcome(
        vec![info(1, AgentState::Idle)],
        vec![ws(1, "main")],
    ));
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.issues.is_none());
}

#[test]
fn empty_session_opens_spawn_menu_and_spawns_in_cwd() {
    let mut a = app(vec![]);
    assert_eq!(a.mode, Mode::Spawn);
    assert_eq!(
        a.spawn,
        Some(SpawnForm::new(0, false, None, Some("/repo".into())))
    );
    a.on_key(press(KeyCode::Right));
    let actions = a.on_key(press(KeyCode::Enter));
    let [Action::Send(ClientMsg::Spawn(req))] = actions.as_slice() else {
        panic!("expected spawn, got {actions:?}")
    };
    assert_eq!(req.profile, "shell");
    assert_eq!(req.cwd.as_deref(), Some("/repo"));
    assert!(!req.worktree);
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn welcome_enter_opens_the_agent_list() {
    let spawn = Mode::Spawn;
    let mut a = app(vec![]);
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.mode, spawn);

    // An empty workspace next to one with a pane.
    let mut a = app(vec![in_ws(1, 1, AgentState::Idle)]);
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    a.workspaces.push(ws(2, "other"));
    a.switch_workspace(WorkspaceId(2));
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.mode, spawn);
}

#[test]
fn spawn_form_sends_the_task_and_a_name() {
    let mut a = app(vec![]);
    // Former shortcuts type into the task, and Ctrl chars are not typed.
    type_text(&mut a, "jkwq1 go");
    a.on_key(ctrl('a'));
    let req = spawned(a.on_key(press(KeyCode::Enter)));
    assert_eq!(req.profile, "claude");
    assert_eq!(req.prompt.as_deref(), Some("jkwq1 go"));
    assert_eq!(req.name.as_deref(), Some("jkwq1-go"));
    assert_eq!((a.mode, a.spawn), (Mode::Normal, None));
}

#[test]
fn spawn_form_adds_lines_without_starting() {
    let mut a = app(vec![]);
    type_text(&mut a, "a");
    assert!(a.on_key(ctrl('j')).is_empty());
    type_text(&mut a, "b");
    for modifiers in [KeyModifiers::ALT, KeyModifiers::SHIFT] {
        assert!(
            a.on_key(KeyEvent::new(KeyCode::Enter, modifiers))
                .is_empty()
        );
    }
    type_text(&mut a, "c");
    let req = spawned(a.on_key(press(KeyCode::Enter)));
    assert_eq!(req.prompt.as_deref(), Some("a\nb\n\nc"));
}

#[test]
fn spawn_form_takes_a_paste_and_starts_without_a_task() {
    let mut a = app(vec![]);
    assert!(a.on_paste("one\r\ntwo".into()).is_empty());
    assert_eq!(a.spawn.as_ref().unwrap().task, "one\ntwo");
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.spawn, None);
    a.on_key(press(KeyCode::Enter));
    let req = spawned(a.on_key(press(KeyCode::Enter)));
    assert_eq!((req.name, req.prompt), (None, None));
}

#[test]
fn spawn_form_stays_open_on_ctrl_n() {
    let mut a = app(vec![]);
    type_text(&mut a, "first");
    a.on_key(press(KeyCode::Tab));
    a.on_key(press(KeyCode::Right));
    a.on_key(press(KeyCode::Tab));
    type_text(&mut a, "x");
    let req = spawned(a.on_key(ctrl('n')));
    assert_eq!(req.prompt.as_deref(), Some("first"));
    assert_eq!(req.name.as_deref(), Some("firstx"));
    assert_eq!(a.mode, Mode::Spawn);
    assert_eq!(
        a.spawn,
        Some(SpawnForm::new(1, false, None, Some("/repo".into())))
    );
}

#[test]
fn spawn_form_remembers_the_worktree_choice() {
    let mut a = app(vec![]);
    a.on_key(press(KeyCode::BackTab));
    a.on_key(press(KeyCode::Char(' ')));
    assert!(spawned(a.on_key(press(KeyCode::Enter))).worktree);
    a.on_key(press(KeyCode::Enter));
    assert!(a.spawn.as_ref().unwrap().worktree);
    // A choice that was not sent is forgotten.
    a.on_key(press(KeyCode::Up));
    a.on_key(press(KeyCode::Char(' ')));
    a.on_key(press(KeyCode::Esc));
    a.on_key(press(KeyCode::Enter));
    assert!(a.spawn.as_ref().unwrap().worktree);
}

fn in_folder(id: u32, cwd: &str) -> PaneInfo {
    PaneInfo {
        cwd: Some(cwd.into()),
        ..info(id, AgentState::Idle)
    }
}

/// The folder a new agent would start in, asked from the prefix.
fn spawn_folder(a: &mut App) -> Option<String> {
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('c')));
    spawned(a.on_key(press(KeyCode::Enter))).cwd
}

#[test]
fn spawn_folder_is_the_focused_panes_before_the_workspaces() {
    let mut a = app(vec![in_folder(1, "/code/app")]);
    a.workspaces[0].cwd = Some("/start".into());
    assert_eq!(spawn_folder(&mut a).as_deref(), Some("/code/app"));
    a.panes[0].info.cwd = None;
    assert_eq!(spawn_folder(&mut a).as_deref(), Some("/start"));
}

#[test]
fn spawn_folder_of_a_worktree_is_its_repository() {
    let worktree = "/code/app/.octo/worktrees/fix";
    let mut a = app(vec![PaneInfo {
        branch: Some("octo/fix".into()),
        ..in_folder(1, worktree)
    }]);
    assert_eq!(spawn_folder(&mut a).as_deref(), Some("/code/app"));
    // A shell that went there by itself stays.
    a.panes[0].info.branch = None;
    assert_eq!(spawn_folder(&mut a).as_deref(), Some(worktree));
}

#[test]
fn spawn_folder_of_an_empty_workspace() {
    let mut a = app(vec![in_folder(1, "/code/app")]);
    a.on_server(ServerMsg::WorkspaceAdded(WorkspaceInfo {
        cwd: Some("/two".into()),
        ..ws(2, "two")
    }));
    a.switch_workspace(WorkspaceId(2));
    assert_eq!(spawn_folder(&mut a).as_deref(), Some("/two"));
}

#[test]
fn spawn_folder_edited_is_sent_and_kept() {
    let mut a = app(vec![]);
    a.home = Some("/home/u".into());
    for _ in 0..3 {
        a.on_key(press(KeyCode::Tab));
    }
    a.on_key(ctrl('u'));
    type_text(&mut a, "~/code");
    let req = spawned(a.on_key(ctrl('n')));
    assert_eq!(req.cwd.as_deref(), Some("/home/u/code"));
    assert_eq!(a.spawn.as_ref().unwrap().folder.as_deref(), Some("~/code"));

    // A failed start brings its form back over what Ctrl-N left.
    type_text(&mut a, "task");
    a.on_key(press(KeyCode::Enter));
    // Both starts are answered.
    a.on_server(ServerMsg::Spawned { pane: PaneId(1) });
    a.on_server(ServerMsg::Spawned { pane: PaneId(1) });
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('c')));
    for _ in 0..3 {
        a.on_key(press(KeyCode::Tab));
    }
    type_text(&mut a, "/nope");
    spawned(a.on_key(ctrl('n')));
    fail(&mut a);
    assert_eq!(
        a.spawn.as_ref().unwrap().folder.as_deref(),
        Some("/repo/nope")
    );
    assert_eq!(a.spawn.as_ref().unwrap().field, Field::Folder);

    // But not over a folder edited since.
    spawned(a.on_key(ctrl('n')));
    a.on_key(press(KeyCode::Tab));
    a.on_key(press(KeyCode::Tab));
    a.on_key(press(KeyCode::Tab));
    type_text(&mut a, "2");
    fail(&mut a);
    assert_eq!(
        a.spawn.as_ref().unwrap().folder.as_deref(),
        Some("/repo/nope2")
    );
}

#[test]
fn spawn_error_brings_the_form_back() {
    let mut a = app(vec![]);
    type_text(&mut a, "task");
    a.on_key(press(KeyCode::Enter));
    fail(&mut a);
    assert_eq!(a.mode, Mode::Spawn);
    assert_eq!(a.spawn.as_ref().unwrap().task, "task");
    assert_eq!(a.flash(), Some("not a git repository"));

    // Over the blank form Ctrl-N leaves, too.
    a.on_key(ctrl('n'));
    fail(&mut a);
    assert_eq!(a.spawn.as_ref().unwrap().task, "task");

    // But never over something typed since.
    a.on_key(ctrl('n'));
    type_text(&mut a, "next");
    fail(&mut a);
    assert_eq!(a.spawn.as_ref().unwrap().task, "next");
    assert_eq!(a.flash(), Some("not a git repository"));
}

#[test]
fn spawn_error_after_the_answer_brings_nothing_back() {
    let mut a = app(vec![]);
    a.on_key(press(KeyCode::Enter));
    a.on_server(ServerMsg::Spawned { pane: PaneId(1) });
    fail(&mut a);
    assert_eq!((a.mode, a.spawn), (Mode::Normal, None));
}

use super::*;

/// An app with no panes, so the agent list is open.
fn welcome_app() -> App {
    let mut app = many(0);
    app.profiles = vec!["claude".into(), "codex".into(), "shell".into()];
    app.mode = Mode::Spawn;
    app.spawn = Some(SpawnForm::new(0, false, None, None));
    app
}

/// A row of the logo that never moves.
const EYES: &str = r"/  o     o  \";

#[test]
fn welcome_logo_waves_its_tentacles() {
    let mut app = welcome_app();
    let rest = screen(&app, 80, 24);
    app.frame = 4;
    let waved = screen(&app, 80, 24);
    let top = rest.lines().position(|l| l.contains(".-----.")).unwrap();
    for (row, (a, b)) in rest.lines().zip(waved.lines()).enumerate() {
        let tentacles = (top + 5..top + 8).contains(&row);
        assert_eq!(a != b, tentacles, "row {row}:\n{rest}\n{waved}");
    }
}

/// [`welcome_app`] in a repository, with everything answered.
fn welcome_launch_app(github: GithubStatus) -> App {
    let mut app = welcome_app();
    app.home = Some("/home/u".into());
    app.launch = Some(Launch {
        cwd: "/home/u/code/octo".into(),
        repo: Some(RepoInfo {
            repo: true,
            branch: Some("master".into()),
            changed: 3,
            ..RepoInfo::default()
        }),
        github: Some(github),
    });
    app
}

#[test]
fn welcome_says_where_you_are() {
    let app = welcome_launch_app(GithubStatus::OpenIssues(4));
    // The sidebar leaves 50 of 80 columns: too few for the issues.
    assert!(screen(&app, 80, 24).contains("master · 3 changed"));
    let text = screen(&app, 100, 24);
    for part in [
        EYES,
        TAGLINE,
        "~/code/octo · ⎇ master · 3 changed · 4 issues (Ctrl-B I)",
        "start an agent",
        "task      ▏",
        "worktree  [ ] off",
    ] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
}

#[test]
fn welcome_info_row_narrows_from_the_end() {
    let app = welcome_launch_app(GithubStatus::OpenIssues(100));
    let row = |width| launch_line(&app, width).unwrap().to_string();
    assert!(row(80).ends_with("100+ issues (Ctrl-B I)"));
    assert_eq!(row(40), "~/code/octo · ⎇ master · 3 changed");
    assert_eq!(row(30), "~/code/octo · ⎇ master");
    assert_eq!(row(18), "…e/octo · ⎇ master");
    for width in 0..20 {
        assert!(self::width(&row(width)) <= width, "{width}");
    }
}

#[test]
fn welcome_omits_what_is_zero() {
    let mut app = welcome_launch_app(GithubStatus::OpenIssues(0));
    app.launch.as_mut().unwrap().repo.as_mut().unwrap().changed = 0;
    let row = launch_line(&app, 80).unwrap().to_string();
    assert_eq!(row, "~/code/octo · ⎇ master");
}

#[test]
fn welcome_reports_the_first_problem() {
    let mut app = welcome_launch_app(GithubStatus::NotLoggedIn);
    let problem = |app: &App| launch_problem(app).map(|l| l.to_string());
    let gh = "gh is not logged in: run gh auth login";
    assert!(screen(&app, 80, 24).contains(gh));

    let repo = |app: &mut App, change: fn(&mut RepoInfo)| {
        change(app.launch.as_mut().unwrap().repo.as_mut().unwrap());
    };
    repo(&mut app, |r| r.missing_profiles = vec!["codex".into()]);
    assert_eq!(problem(&app).as_deref(), Some(gh), "claude is chosen");
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Right);
    let codex = "the command for codex is not installed";
    assert_eq!(problem(&app).as_deref(), Some(codex));
    repo(&mut app, |r| r.git_missing = true);
    assert_eq!(problem(&app).as_deref(), Some("git is not installed"));

    app.launch.as_mut().unwrap().repo = None;
    app.launch.as_mut().unwrap().github = Some(GithubStatus::Unavailable);
    assert_eq!(problem(&app), None);
}

#[test]
fn welcome_rows_never_take_from_the_form() {
    let app = welcome_launch_app(GithubStatus::NotLoggedIn);
    let mut bare = welcome_app();
    bare.home = app.home.clone();
    let fields = |text: &str| {
        ["start an agent", "task ", "folder", "worktree"].map(|part| text.contains(part))
    };
    for h in 1..26 {
        let with = screen(&app, 80, h);
        assert_eq!(fields(&with), fields(&screen(&bare, 80, h)), "{h}:\n{with}");
    }
    // The problem outlasts the info row, which outlasts the tagline.
    let text = screen(&app, 80, 12);
    assert!(text.contains("gh is not logged in"), "{text}");
    assert!(
        !text.contains("master") && !text.contains(TAGLINE),
        "{text}"
    );
}

#[test]
fn welcome_lists_agents() {
    let mut app = welcome_app();
    let text = screen(&app, 80, 24);
    for part in [
        EYES,
        TAGLINE,
        "start an agent",
        "task      ▏",
        " claude  codex  shell ",
        "worktree  [ ] off",
        "esc cancel",
    ] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
    assert!(!text.contains('╭'), "no popup:\n{text}");
    press(&mut app, KeyCode::BackTab);
    press(&mut app, KeyCode::Char(' '));
    assert!(screen(&app, 80, 24).contains("[x] on"));
    press(&mut app, KeyCode::Esc);
    let text = screen(&app, 80, 24);
    assert!(text.contains("press enter to start an agent"));
    assert!(text.contains("c new agent"));
    assert!(!text.contains("worktree"));
    app.profiles.clear();
    assert!(screen(&app, 80, 24).contains("no agent profiles"));
}

#[test]
fn welcome_drops_the_logo_when_short() {
    let app = welcome_app();
    // One status row, so `main` is one shorter than the screen.
    let text = screen(&app, 80, 14);
    assert!(!text.contains(EYES), "{text}");
    assert!(text.contains(TAGLINE));
    assert!(text.contains("task") && text.contains("worktree"));
    let text = screen(&app, 80, 11);
    assert!(!text.contains(TAGLINE), "{text}");
    assert!(text.contains("start an agent") && text.contains("worktree"));
}

#[test]
fn welcome_fits_a_tiny_screen() {
    let mut app = welcome_app();
    for w in [1, 5, 12, 40] {
        for h in 1..16 {
            screen(&app, w, h);
        }
    }
    // The focused field stays in view.
    assert!(screen(&app, 40, 2).contains("task      ▏"));
    press(&mut app, KeyCode::Tab);
    press(&mut app, KeyCode::Right);
    press(&mut app, KeyCode::Right);
    assert!(screen(&app, 40, 2).contains(" shell "));
}

#[test]
fn welcome_shows_in_an_empty_workspace() {
    let mut app = many(1);
    app.profiles = vec!["claude".into()];
    app.on_server(ServerMsg::WorkspaceAdded(octo_protocol::WorkspaceInfo {
        id: WorkspaceId(2),
        name: "two".into(),
        cwd: None,
        order: 2,
    }));
    assert!(!screen(&app, 110, 20).contains(TAGLINE));
    app.switch_workspace(WorkspaceId(2));
    assert!(screen(&app, 110, 20).contains(TAGLINE));
}

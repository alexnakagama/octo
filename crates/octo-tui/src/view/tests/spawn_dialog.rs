use super::*;

#[test]
fn draws_the_spawn_dialog_for_issues() {
    let mut app = two_agent_app();
    app.spawn = Some(SpawnForm::for_issues(0, None, vec![142, 150]));
    app.mode = Mode::Spawn;
    let text = screen(&app, 100, 24);
    for part in [" Start from #142, #150 ", "note (optional)", "[x] required"] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
    assert!(!text.contains("name "), "{text}");
}

#[test]
fn draws_the_spawn_dialog() {
    let mut app = two_agent_app();
    app.profiles = vec!["claude".into(), "codex".into()];
    command(&mut app, 'c');
    let text = screen(&app, 100, 24);
    for part in [
        " new agent ",
        "task      ▏",
        " claude  codex ",
        "name      claude",
        "[ ] off",
        "^N start another",
    ] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }

    app.home = Some("/home/u".into());
    let spawn = app.spawn.as_mut().unwrap();
    spawn.default_folder = Some("/home/u/code".into());
    assert!(screen(&app, 100, 24).contains("folder    ~/code"));
    let spawn = app.spawn.as_mut().unwrap();
    spawn.folder = Some(format!("/srv/{}/end", "x".repeat(80)));
    spawn.field = Field::Folder;
    let text = screen(&app, 100, 24);
    assert!(
        text.contains("xxx/end▏") && !text.contains("/srv"),
        "{text}"
    );
    assert!(screen(&app, 100, 4).contains("xxx/end▏"));
    let spawn = app.spawn.as_mut().unwrap();
    spawn.clear_field();
    assert!(screen(&app, 100, 24).contains("folder    ▏~/code"));
    let spawn = app.spawn.as_mut().unwrap();
    (spawn.folder, spawn.field) = (None, Field::Task);

    app.on_paste("fix the login bug\nand add a test".into());
    let text = screen(&app, 100, 24);
    assert!(text.contains("and add a test▏"), "{text}");
    assert!(text.contains("name      fix-login-bug-add"), "{text}");

    // Only the last rows of a long task show.
    app.on_paste("\n3\n4\n5\n6\n7\nlast".into());
    let text = screen(&app, 100, 24);
    assert!(!text.contains("fix the login"), "{text}");
    assert!(text.contains("last▏") && text.contains("[ ] off"), "{text}");

    // Short: the focused field stays, the others go.
    let text = screen(&app, 100, 6);
    assert!(text.contains("last▏"), "{text}");
    assert!(!text.contains("worktree"), "{text}");
    press(&mut app, KeyCode::BackTab);
    let text = screen(&app, 100, 4);
    assert!(text.contains("worktree  [ ] off"), "{text}");
    for width in [1, 8, 12, 30] {
        for height in 1..12 {
            screen(&app, width, height);
        }
    }

    // The chosen agent is scrolled into view.
    app.profiles = (0..12).map(|i| format!("agent-{i}")).collect();
    app.spawn.as_mut().unwrap().profile = 11;
    assert!(screen(&app, 100, 24).contains("agent-11"));
}

#[test]
fn draws_the_spawn_dialog_for_a_split() {
    let mut app = two_agent_app();
    app.open_split_pick(Dir::Down);
    press(&mut app, KeyCode::Char('2'));
    let text = screen(&app, 100, 24);
    assert!(text.contains("new agent · split down"), "{text}");
}

#[test]
fn draws_the_split_picker() {
    let mut app = two_agent_app();
    app.open_split_pick(Dir::Right);
    let text = render(&app);
    assert!(text.contains("split right"));
    assert!(text.contains("new claude"));
}

use super::*;

#[test]
fn theme_is_the_saved_one_unless_picking() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    let presets: Vec<_> = Theme::presets().collect();
    a.saved_theme = presets[1].1;
    assert_eq!(a.theme(), presets[1].1);
    a.mode = Mode::ThemePick { selected: 2 };
    assert_eq!(a.theme(), presets[2].1);
    a.mode = Mode::ThemePick {
        selected: presets.len(),
    };
    assert_eq!(a.theme(), presets[1].1);
    a.mode = Mode::Normal;
    assert_eq!(a.theme(), presets[1].1);
}

fn picking() -> App {
    let mut a = two();
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('t')));
    a
}

fn preset(i: usize) -> (&'static str, Theme) {
    Theme::presets().nth(i).unwrap()
}

#[test]
fn theme_pick_opens_on_the_saved_theme_and_previews() {
    let mut a = two();
    (a.saved_theme_name, a.saved_theme) = (preset(2).0.to_owned(), preset(2).1);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('t')));
    assert_eq!(a.mode, Mode::ThemePick { selected: 2 });
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.theme(), preset(3).1);
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(a.theme(), preset(2).1);
    assert_eq!(a.saved_theme, preset(2).1);
}

#[test]
fn theme_pick_cancel_drops_the_preview() {
    for code in [KeyCode::Esc, KeyCode::Char('q'), KeyCode::Char('t')] {
        let mut a = picking();
        a.on_key(press(KeyCode::Char('j')));
        assert_eq!(a.on_key(press(code)), vec![]);
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.theme(), Theme::default());
    }
}

#[test]
fn theme_pick_apply_keeps_it_and_asks_to_save() {
    let mut a = picking();
    a.on_key(press(KeyCode::Down));
    let (name, theme) = preset(1);
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        vec![Action::SaveTheme(name.to_owned())]
    );
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.saved_theme, theme);
    a.theme_saved(name, Ok(()));
    assert_eq!(a.flash(), Some(format!("theme: {name}").as_str()));
    a.theme_saved(name, Err("read-only".into()));
    assert_eq!(a.flash(), Some("theme not saved: read-only"));
    assert_eq!(a.saved_theme, theme);
}

/// Two custom themes, the first one a copy of the `default` preset.
fn custom_themes() -> Vec<NamedTheme> {
    [("copy", Theme::default()), ("mine", preset(3).1)]
        .map(|(name, theme)| NamedTheme {
            name: name.to_owned(),
            theme,
        })
        .into()
}

#[test]
fn theme_pick_lists_custom_themes_after_the_presets() {
    let mut a = two();
    a.custom_themes = custom_themes();
    let copy = Theme::presets().len();
    a.saved_theme_name = "copy".to_owned();
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('t')));
    assert_eq!(a.mode, Mode::ThemePick { selected: copy });
    for _ in 0..3 {
        a.on_key(press(KeyCode::Down));
    }
    assert_eq!(a.mode, Mode::ThemePick { selected: copy + 1 });
    assert_eq!(a.theme(), preset(3).1);
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        vec![Action::SaveTheme("mine".to_owned())]
    );
    assert_eq!(a.saved_theme_name, "mine");
    assert_eq!(a.saved_theme, preset(3).1);
}

#[test]
fn theme_pick_reloads_the_custom_themes() {
    let mut a = two();
    a.custom_themes = custom_themes();
    (a.saved_theme_name, a.saved_theme) = ("mine".to_owned(), preset(3).1);
    a.on_key(prefix());
    assert_eq!(
        a.on_key(press(KeyCode::Char('t'))),
        vec![Action::LoadThemes]
    );

    // A new theme sorts before the one in use, which changed color.
    let mut themes = custom_themes();
    themes[1].theme = preset(4).1;
    let mut added = themes[0].clone();
    added.name = "added".to_owned();
    themes.insert(0, added);
    a.themes_loaded(Ok(themes.clone()));
    let selected = Theme::presets().len() + 2;
    assert_eq!(a.mode, Mode::ThemePick { selected });
    assert_eq!(a.saved_theme, preset(4).1);
    assert_eq!(a.theme(), preset(4).1);

    a.themes_loaded(Err("bad color".to_owned()));
    let toast = a.toasts.iter().next().unwrap();
    assert_eq!(toast.text, "themes not reloaded: bad color");
    assert_eq!(toast.kind, ToastKind::Warn);
    assert_eq!(a.custom_themes, themes);
    assert_eq!(a.mode, Mode::ThemePick { selected });

    // The theme in use is gone from the file: its colors stay.
    a.themes_loaded(Ok(Vec::new()));
    assert_eq!(a.mode, Mode::ThemePick { selected: 0 });
    assert_eq!(a.saved_theme, preset(4).1);
    assert_eq!(a.saved_theme_name, "mine");
}

#[test]
fn theme_pick_selection_stops_at_the_ends() {
    let mut a = picking();
    a.on_key(press(KeyCode::Up));
    assert_eq!(a.mode, Mode::ThemePick { selected: 0 });
    let len = Theme::presets().len();
    for _ in 0..len + 1 {
        a.on_key(press(KeyCode::Down));
    }
    assert_eq!(a.mode, Mode::ThemePick { selected: len - 1 });
}

#[test]
fn theme_pick_mouse_moves_applies_and_cancels() {
    let wheel = |kind| MouseEvent { kind, ..click() };
    let mut a = picking();
    a.on_mouse(wheel(MouseEventKind::ScrollDown), None);
    assert_eq!(a.mode, Mode::ThemePick { selected: 1 });
    a.on_mouse(wheel(MouseEventKind::ScrollUp), None);
    assert_eq!(a.mode, Mode::ThemePick { selected: 0 });

    a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
    assert_eq!(a.focused(), Some(PaneId(1)));
    assert_eq!(a.mode, Mode::ThemePick { selected: 0 });
    assert_eq!(
        a.on_mouse(click(), Some(Target::ThemeRow(3))),
        vec![Action::SaveTheme(preset(3).0.to_owned())]
    );
    assert_eq!(a.saved_theme, preset(3).1);

    let mut a = picking();
    a.on_mouse(wheel(MouseEventKind::ScrollDown), None);
    a.on_mouse(click(), Some(Target::ThemeOutside));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.theme(), Theme::default());
}

#[test]
fn theme_pick_interrupted_by_a_new_workspace_drops_the_preview() {
    let mut a = two();
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('C')));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('t')));
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.theme(), preset(1).1);
    a.on_server(ServerMsg::WorkspaceAdded(ws(2, "two")));
    a.on_server(ServerMsg::WorkspaceCreated {
        workspace: WorkspaceId(2),
    });
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(2))));
    assert_eq!(a.theme(), Theme::default());
}

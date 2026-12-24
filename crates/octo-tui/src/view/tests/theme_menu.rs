use super::*;

#[test]
fn theme_menu_lists_every_preset_with_its_swatches() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 't');
    let height = Theme::presets().count() as u16 + 3;
    let mut term = Terminal::new(TestBackend::new(110, height)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let area = theme_area(&app, Rect::new(0, 0, 110, height));
    for (i, (name, preset)) in Theme::presets().enumerate() {
        let y = area.y + 1 + i as u16;
        let row = row_text(&term, y);
        assert!(row.contains(name), "{name} not in {row}");
        let swatches: Vec<_> = (area.x..area.right())
            .map(|x| term.backend().buffer()[(x, y)].clone())
            .filter(|c| c.symbol() == "●")
            .map(|c| (c.fg, c.bg))
            .collect();
        let colors = [
            preset.accent,
            preset.working,
            preset.waiting,
            preset.ok,
            preset.error,
        ];
        assert_eq!(swatches, colors.map(|c| (c, preset.base)), "{name}");
    }
    assert!(row_text(&term, height - 1).contains("enter save"));
}

#[test]
fn theme_menu_preview_recolors_the_sidebar() {
    let mut app = worktree_app(AgentState::Waiting, 1);
    command(&mut app, 't');
    for (_, preset) in Theme::presets() {
        let mut term = Terminal::new(TestBackend::new(110, 12)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let glyph = &term.backend().buffer()[(3, 1)];
        assert_eq!(
            (glyph.fg, glyph.bg),
            (preset.waiting, preset.selection),
            "{preset:?}"
        );
        app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
}

#[test]
fn theme_menu_hits_rows_and_outside() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 't');
    let screen = Rect::new(0, 0, 110, 12);
    let area = theme_area(&app, screen);
    assert_eq!((area.right(), area.bottom()), (110, 11));
    assert_eq!(
        hit(&app, screen, area.x + 2, area.y + 3),
        Some(Target::ThemeRow(2))
    );
    assert_eq!(hit(&app, screen, 0, 0), Some(Target::ThemeOutside));
    assert_eq!(hit(&app, screen, 109, 11), Some(Target::ThemeOutside));
    assert_eq!(hit(&app, screen, area.x, area.y), None);
}

#[test]
fn theme_menu_fits_a_tiny_screen() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 't');
    for _ in 0..Theme::presets().len() {
        app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    for (w, h) in [(1, 1), (10, 3), (20, 5)] {
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| draw(f, &app)).unwrap();
        let screen = Rect::new(0, 0, w, h);
        hit(&app, screen, 0, 0);
        let area = theme_area(&app, screen);
        assert_eq!(area.intersection(screen), area);
    }
    // Two rows fit, so the list has scrolled to the selected last one.
    let screen = Rect::new(0, 0, 40, 5);
    let last = Theme::presets().len() - 1;
    assert_eq!(hit(&app, screen, 38, 2), Some(Target::ThemeRow(last)));
}

/// The picker open with two custom themes, the first one saved.
fn picking_custom() -> App {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.custom_themes = ["mine", "a name far too long for the theme picker"]
        .map(|name| NamedTheme {
            name: name.to_owned(),
            theme: Theme::default(),
        })
        .into();
    app.saved_theme_name = "mine".to_owned();
    command(&mut app, 't');
    app
}

#[test]
fn theme_menu_groups_custom_themes_under_a_heading() {
    let mut app = picking_custom();
    let presets = Theme::presets().len();
    let height = presets as u16 + 6;
    let screen = Rect::new(0, 0, 110, height);
    let area = theme_area(&app, screen);
    let (heading, mine) = (area.y + 1 + presets as u16, area.y + 2 + presets as u16);

    assert_eq!(
        hit(&app, screen, area.x + 2, mine),
        Some(Target::ThemeRow(presets))
    );
    assert_eq!(
        hit(&app, screen, area.x + 2, mine + 1),
        Some(Target::ThemeRow(presets + 1))
    );
    assert_eq!(hit(&app, screen, area.x + 2, heading), None);

    // The mark stays on the saved theme while another one is previewed.
    app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    let mut term = Terminal::new(TestBackend::new(110, height)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    assert!(row_text(&term, heading).contains("custom"));
    assert!(row_text(&term, mine).contains("✓ mine"));
    let long = row_text(&term, mine + 1);
    assert!(long.contains("a name far too long for… "), "{long}");
    assert!(!long.contains('✓'), "{long}");
}

#[test]
fn theme_menu_scrolls_past_the_heading() {
    let mut app = picking_custom();
    app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    // Two lines fit: the heading leaves room for the two custom themes.
    let screen = Rect::new(0, 0, 60, 5);
    let presets = Theme::presets().len();
    assert_eq!(hit(&app, screen, 58, 1), Some(Target::ThemeRow(presets)));
    assert_eq!(
        hit(&app, screen, 58, 2),
        Some(Target::ThemeRow(presets + 1))
    );
}

#[test]
fn theme_menu_without_custom_themes_has_no_heading() {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 't');
    assert!(theme_rows(&app).iter().all(Option::is_some));
}

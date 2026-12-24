use super::*;

fn palette_screen(app: &App, cols: u16, rows: u16) -> Vec<String> {
    let mut term = Terminal::new(TestBackend::new(cols, rows)).unwrap();
    term.draw(|f| draw(f, app)).unwrap();
    (0..rows).map(|y| row_text(&term, y)).collect()
}

#[test]
fn draws_the_palette_in_groups() {
    let mut app = two_agent_app();
    command(&mut app, ':');
    let rows = palette_screen(&app, 110, 24);
    let top = rows.iter().position(|r| r.contains(" palette ")).unwrap();
    let text = rows[top..].join("\n");
    let mut from = 0;
    // The focused agent comes after the other one.
    for want in [
        "Agents",
        "shell",
        "claude",
        "Workspaces",
        "1:main",
        "Commands",
        "New agent",
    ] {
        from += text[from..]
            .find(want)
            .unwrap_or_else(|| panic!("{want} not in order in {text}"));
    }
    let new_agent = rows.iter().find(|r| r.contains("New agent")).unwrap();
    assert!(new_agent.trim_end().ends_with("c │"), "{new_agent}");

    for c in "qqq".chars() {
        app.on_key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
    let text = palette_screen(&app, 110, 24).join("\n");
    assert!(
        text.contains("qqq▏") && text.contains("no matches"),
        "{text}"
    );
}

#[test]
fn hit_in_palette_follows_the_scroll() {
    let mut app = many(9);
    command(&mut app, ':');
    // Box rows 0..9: border, input, six list lines, border.
    let screen = Rect::new(0, 0, 80, 10);
    let pane = |id| Some(Target::PaletteRow(PaletteRow::Pane(PaneId(id))));
    // The "Agents" heading.
    assert_eq!(hit(&app, screen, 40, 2), None);
    assert_eq!(hit(&app, screen, 40, 3), pane(2));
    for _ in 0..8 {
        app.on_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
    }
    assert_eq!(hit(&app, screen, 40, 7), pane(1));
    let shown = palette_screen(&app, 80, 10);
    assert!(shown[7].contains("agent-1"), "{shown:?}");
    assert_eq!(hit(&app, screen, 0, 0), Some(Target::PaletteOutside));
}

#[test]
fn palette_fits_tiny_screens() {
    let mut app = two_agent_app();
    command(&mut app, ':');
    for (cols, rows) in [(20, 6), (5, 3), (1, 1)] {
        palette_screen(&app, cols, rows);
        hit(&app, Rect::new(0, 0, cols, rows), 0, 0);
    }
}

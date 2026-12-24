use super::*;

#[test]
fn help_screen_lists_keys_and_versions() {
    let mut app = many(1);
    app.server_version = "0.0.1".into();
    app.mode = Mode::Help { scroll: 0 };
    let shown = screen(&app, 100, 60);
    assert!(shown.contains("View & session"), "{shown}");
    assert!(shown.contains("Ctrl-B ? "), "{shown}");
    assert!(shown.contains("Mouse"), "{shown}");
    let footer = format!("octo {} · theme ", env!("CARGO_PKG_VERSION"));
    assert!(shown.contains(&footer), "{shown}");
    assert!(shown.contains("· server "), "{shown}");
}

#[test]
fn help_screen_closes_on_an_outside_click() {
    let mut app = many(1);
    app.mode = Mode::Help { scroll: 0 };
    let screen = Rect::new(0, 0, 120, 60);
    assert_eq!(hit(&app, screen, 0, 0), Some(Target::HelpOutside));
    assert_eq!(hit(&app, screen, 60, 30), None);
}

#[test]
fn help_screen_scrolls_on_a_small_terminal() {
    let mut app = many(1);
    app.mode = Mode::Help { scroll: 0 };
    let area = Rect::new(0, 0, 40, 12);
    app.help_bounds = help_bounds(&app, area);
    let top = screen(&app, 40, 12);
    assert!(top.contains("Agents"), "{top}");
    press(&mut app, KeyCode::Char('G'));
    let bottom = screen(&app, 40, 12);
    assert!(bottom.contains("wheel"), "{bottom}");
    assert!(!bottom.contains("Agents"), "{bottom}");
}

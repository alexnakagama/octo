use super::*;

/// An app showing a diff that adds one line to each of `paths`.
fn diff_of_files(paths: &[&str]) -> App {
    let mut app = worktree_app(AgentState::Idle, 1);
    command(&mut app, 'v');
    let text = paths
        .iter()
        .map(|p| format!("diff --git a/{p} b/{p}\n@@ -0,0 +1 @@\n+x\n"))
        .collect();
    app.on_server(ServerMsg::Diff {
        pane: PaneId(1),
        text,
        truncated: false,
    });
    app
}

#[test]
fn diff_panel_groups_files_by_directory() {
    let mut app = diff_of_files(&["README", "src/a.rs", "src/b.rs", "src/ui/c.rs", "z"]);
    let diff = app.diff.as_ref().unwrap();
    let rows: Vec<FileRow> = file_rows(diff, Rect::new(0, 0, 30, 20))
        .into_iter()
        .map(|r| r.0)
        .collect();
    assert_eq!(
        rows,
        [
            FileRow::File(0),
            FileRow::Dir("src".into()),
            FileRow::File(1),
            FileRow::File(2),
            FileRow::Dir("src/ui".into()),
            FileRow::File(3),
            FileRow::File(4),
        ]
    );

    // A comment on the first file, which is then viewed.
    for code in "cwhy".chars() {
        press(&mut app, KeyCode::Char(code));
    }
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('v'));
    let text = screen(&app, 140, 14);
    for part in ["✓ README", "●1 +1 −0", "src/ui/", "   c.rs", "+1 −0│"] {
        assert!(text.contains(part), "missing {part} in\n{text}");
    }
    let mut term = Terminal::new(TestBackend::new(140, 14)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let theme = app.theme();
    let cell = |what: &str| {
        let (x, y) = (0..14u16)
            .find_map(|y| {
                let row = row_text(&term, y);
                row.find(what).map(|i| (row[..i].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("no {what}"));
        term.backend().buffer()[(x, y)].clone()
    };
    assert_eq!(cell("✓ README").fg, theme.muted);
    // `v` moved the cursor on to the next file.
    assert_eq!(cell("   a.rs").bg, theme.selection);
    assert_ne!(cell("   b.rs").bg, theme.selection);
}

#[test]
fn diff_panel_marks_shared_files() {
    let mut app = diff_of_files(&["a", "b"]);
    app.panes[0].info.overlaps = vec![overlap(2, &["b"])];
    let text = screen(&app, 140, 14);
    let marked: Vec<&str> = text
        .lines()
        .filter_map(|l| l.split('│').nth(1))
        .filter(|panel| panel.contains('⚠'))
        .collect();
    assert!(
        matches!(marked[..], [row] if row.contains(" b ") && row.contains("⚠ +1 −0")),
        "{text}"
    );
}

#[test]
fn diff_panel_scrolls_to_the_cursors_file() {
    let paths: Vec<String> = (0..20).map(|i| format!("f{i}")).collect();
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let mut app = diff_of_files(&paths);
    let panel = Rect::new(0, 2, 30, 5);
    let shown = |app: &App| {
        let rows = file_rows(app.diff.as_ref().unwrap(), panel);
        assert_eq!(rows.first().map(|r| r.1.y), Some(2));
        rows.into_iter().map(|r| r.0).collect::<Vec<_>>()
    };
    let files = |range: std::ops::Range<usize>| range.map(FileRow::File).collect::<Vec<_>>();
    assert_eq!(shown(&app), files(0..5));
    for _ in 0..7 {
        press(&mut app, KeyCode::Char(']'));
    }
    assert_eq!(shown(&app), files(3..8));
    press(&mut app, KeyCode::Char('G'));
    assert_eq!(shown(&app), files(15..20));
}

#[test]
fn diff_panel_hides_when_narrow_or_of_one_file_and_on_f() {
    let mut app = diff_of_files(&["a", "b"]);
    let diff = app.diff.as_ref().unwrap();
    let areas = |width| diff_areas(&app, diff, Rect::new(10, 1, width, 8));
    assert_eq!(areas(89), (None, Rect::new(10, 1, 89, 8)));
    let (panel, patch) = areas(90);
    assert_eq!(panel, Some(Rect::new(10, 1, 22, 8)));
    assert_eq!(patch, Rect::new(33, 1, 67, 8));
    assert_eq!(areas(60).0, None);
    assert_eq!(areas(200).0.map(|p| p.width), Some(36));

    assert!(screen(&app, 140, 10).contains("+1 −0│"));
    press(&mut app, KeyCode::Char('f'));
    assert!(!screen(&app, 140, 10).contains("+1 −0│"));
    press(&mut app, KeyCode::Char('f'));
    assert!(screen(&app, 140, 10).contains("+1 −0│"));

    let one = diff_of_files(&["a"]);
    let diff = one.diff.as_ref().unwrap();
    assert_eq!(diff_areas(&one, diff, Rect::new(0, 0, 140, 8)).0, None);
}

#[test]
fn diff_panel_hit_finds_files_but_not_directories() {
    let app = diff_of_files(&["src/a.rs", "src/b.rs"]);
    let screen = Rect::new(0, 0, 140, 12);
    let mut term = Terminal::new(TestBackend::new(140, 12)).unwrap();
    term.draw(|f| draw(f, &app)).unwrap();
    let find = |what: &str| {
        (0..12u16)
            .find_map(|y| {
                let row = row_text(&term, y);
                row.find(what).map(|i| (row[..i].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("no {what}"))
    };
    let at = |(x, y): (u16, u16)| hit(&app, screen, x, y);
    assert_eq!(at(find("   a.rs")), Some(Target::DiffFile(0)));
    assert_eq!(at(find("   b.rs")), Some(Target::DiffFile(1)));
    assert_eq!(at(find("src/ ")), Some(Target::Diff));
    let (divider, y) = find("│ ▾");
    assert_eq!(at((divider, y)), Some(Target::Diff));
    assert_eq!(at((divider + 1, y)), Some(Target::Diff));
}

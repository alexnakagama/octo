use super::*;

#[test]
fn pr_preview_shows_the_text_and_its_keys() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.pr_preview = Some(PrPreview {
        pane: PaneId(1),
        number: 7,
        text: (1..=40).map(|n| format!("row-{n:02}\n")).collect(),
        scroll: 0,
    });
    app.mode = Mode::PrPreview;
    let text = screen(&app, 80, 24);
    assert!(text.contains("send to agent: PR #7"), "{text}");
    assert!(
        text.contains("row-01") && !text.contains("row-40"),
        "{text}"
    );
    assert!(text.contains("enter send"), "{text}");
    app.pr_preview.as_mut().unwrap().scroll = usize::MAX;
    assert!(screen(&app, 80, 24).contains("row-40"));
}

#[test]
fn catch_up_shows_its_sections_even_on_a_small_screen() {
    let mut app = worktree_app(AgentState::Idle, 1);
    app.catch_up = Some(CatchUpView {
        pane: PaneId(1),
        data: CatchUp {
            prompt: Some("fix\x1b[2J it".into()),
            message: Some((1..=40).map(|n| format!("row-{n:02}\n")).collect()),
            ..CatchUp::default()
        },
        scroll: 0,
    });
    app.mode = Mode::CatchUp;
    let text = screen(&app, 80, 24);
    assert!(text.contains("catch me up: "), "{text}");
    assert!(
        text.contains("You asked") && text.contains("fix[2J it"),
        "{text}"
    );
    assert!(!text.contains("row-40"), "{text}");
    assert!(text.contains("esc close"), "{text}");
    app.catch_up.as_mut().unwrap().scroll = usize::MAX;
    let text = screen(&app, 80, 24);
    assert!(
        text.contains("row-40") && text.contains("Needs now"),
        "{text}"
    );
    for (w, h) in [(20, 6), (4, 3), (1, 1)] {
        screen(&app, w, h);
    }
}

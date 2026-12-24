use super::*;

#[test]
fn pr_trouble_on_an_idle_pane_needs_you() {
    let mut pane = info(1, AgentState::Idle);
    pane.pr_status = Some(octo_protocol::PrStatus {
        state: PrState::Open,
        checks: PrChecks::Failing,
        changes_requested: false,
        approved: false,
    });
    assert_eq!(SidebarGroup::of(&pane), SidebarGroup::NeedsYou);
    pane.state = AgentState::Working;
    assert_eq!(SidebarGroup::of(&pane), SidebarGroup::Working);
}

fn feedback(pane: u32, log: &str) -> ServerMsg {
    ServerMsg::PrFeedback {
        pane: PaneId(pane),
        feedback: PrFeedback {
            failures: vec![CheckFailure {
                name: "test".into(),
                url: "https://ci/1".into(),
                log: Some(log.into()),
            }],
            reviews: Vec::new(),
        },
    }
}

/// An app whose only pane has a failing pull request and takes pastes.
fn pr_app() -> App {
    let mut a = app(vec![failing_pr(1, AgentState::Idle)]);
    a.on_server(ServerMsg::Output {
        pane: PaneId(1),
        seq: 1,
        data: b"\x1b[?2004h".to_vec(),
    });
    a
}

fn follow_up(a: &mut App) -> Vec<Action> {
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('f')))
}

#[test]
fn pr_follow_up_previews_and_sends_exactly_the_text() {
    let mut a = pr_app();
    assert_eq!(
        follow_up(&mut a),
        vec![Action::Send(ClientMsg::PrFeedback { pane: PaneId(1) })]
    );
    a.on_server(feedback(1, "boom\x1b[201~evil"));
    assert_eq!(a.mode, Mode::PrPreview);
    let text = a.pr_preview.as_ref().unwrap().text.clone();
    assert!(text.contains("> boom[201~evil"), "{text}");
    assert!(a.on_paste("typed".into()).is_empty());
    let data = format!("\x1b[200~{text}\x1b[201~").into_bytes();
    assert_eq!(
        a.on_key(press(KeyCode::Enter)),
        vec![Action::Send(ClientMsg::Input {
            pane: PaneId(1),
            data
        })]
    );
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.pr_preview.is_none());
}

#[test]
fn pr_preview_stays_open_on_a_refusal_and_closes_on_esc() {
    // No bracketed paste.
    let mut a = app(vec![failing_pr(1, AgentState::Idle)]);
    a.on_server(feedback(1, "boom"));
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.mode, Mode::PrPreview);
    assert!(a.flash().unwrap().starts_with("can't send"));
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.pr_preview.is_none());
}

#[test]
fn pr_preview_scrolls_within_the_text() {
    let mut a = pr_app();
    a.preview_size = (80, 5);
    a.on_server(feedback(1, &"line\n".repeat(20)));
    let scroll = |a: &App| a.pr_preview.as_ref().unwrap().scroll;
    a.on_key(press(KeyCode::Char('k')));
    assert_eq!(scroll(&a), 0);
    a.on_key(press(KeyCode::Char('G')));
    let last = scroll(&a);
    assert!(last > 0);
    a.on_key(press(KeyCode::Char('j')));
    assert_eq!(scroll(&a), last);
    a.on_key(press(KeyCode::Char('g')));
    assert_eq!(scroll(&a), 0);
}

#[test]
fn pr_reply_is_dropped_after_moving_on_and_empty_feedback_flashes() {
    let mut a = app(vec![
        failing_pr(1, AgentState::Idle),
        info(2, AgentState::Idle),
    ]);
    a.on_server(feedback(2, "boom"));
    assert_eq!(a.mode, Mode::Normal);
    a.on_server(ServerMsg::PrFeedback {
        pane: PaneId(1),
        feedback: PrFeedback {
            failures: Vec::new(),
            reviews: Vec::new(),
        },
    });
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.flash().unwrap().contains("no failed check"));
}

#[test]
fn pr_follow_up_without_trouble_says_where_it_stands() {
    let mut pane = failing_pr(1, AgentState::Idle);
    pane.pr_status.as_mut().unwrap().checks = PrChecks::Pending;
    let mut a = app(vec![pane]);
    assert!(follow_up(&mut a).is_empty());
    assert_eq!(a.flash(), Some("PR #7: checks pending"));

    let mut a = app(vec![info(1, AgentState::Idle)]);
    assert!(follow_up(&mut a).is_empty());
    assert_eq!(a.flash(), Some("this agent has no pull request"));
}

#[test]
fn pr_merged_offers_clean_up_after_a_y() {
    let mut pane = failing_pr(1, AgentState::Idle);
    pane.pr_status.as_mut().unwrap().state = PrState::Merged;
    let mut a = app(vec![pane]);
    assert!(follow_up(&mut a).is_empty());
    assert_eq!(a.mode, Mode::Confirm(Pending::CleanUpPr(PaneId(1))));
    assert!(a.on_key(press(KeyCode::Esc)).is_empty());
    assert_eq!(a.mode, Mode::Normal);
    follow_up(&mut a);
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        vec![Action::Send(ClientMsg::CleanUpPr { pane: PaneId(1) })]
    );
}

#[test]
fn pr_not_merged_offers_no_clean_up() {
    for (state, checks) in [
        (PrState::Closed, PrChecks::Failing),
        (PrState::Open, PrChecks::Pending),
        (PrState::Open, PrChecks::Passing),
    ] {
        let mut pane = failing_pr(1, AgentState::Idle);
        let status = pane.pr_status.as_mut().unwrap();
        (status.state, status.checks) = (state, checks);
        let mut a = app(vec![pane]);
        assert!(follow_up(&mut a).is_empty());
        assert_eq!(a.mode, Mode::Normal);
        assert!(a.flash().unwrap().starts_with("PR #7: "));
    }
    let mut pane = failing_pr(1, AgentState::Idle);
    pane.pr_status = None;
    let mut a = app(vec![pane]);
    follow_up(&mut a);
    assert_eq!(a.flash(), Some("PR #7: status not known yet"));
}

fn open_pr(title: Option<&str>) -> Action {
    Action::Send(ClientMsg::OpenPr {
        pane: PaneId(1),
        title: title.map(str::to_owned),
    })
}

#[test]
fn pull_request_asks_for_a_title_first() {
    let mut a = with_worktree();
    assert!(command(&mut a, 'P').is_empty());
    assert_eq!(a.mode, Mode::Prompt(PromptFor::PullRequest(PaneId(1))));
    assert_eq!(a.input, a.panes[0].info.name);

    a.on_key(press(KeyCode::Char('!')));
    let title = format!("{}!", a.panes[0].info.name);
    assert_eq!(a.on_key(press(KeyCode::Enter)), vec![open_pr(Some(&title))]);
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.flash(), Some("pushing…"));
}

#[test]
fn pull_request_without_a_title_sends_nothing() {
    let mut a = with_worktree();
    command(&mut a, 'P');
    a.input = "  ".into();
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.flash(), None);
}

#[test]
fn pull_request_that_exists_is_pushed_to_at_once() {
    let mut a = with_worktree();
    a.panes[0].info.pr = Some(PullRequest {
        number: 7,
        url: "https://github.com/o/r/pull/7".into(),
        branch: "octo/p1".into(),
    });
    assert_eq!(command(&mut a, 'P'), vec![open_pr(None)]);
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.flash(), Some("pushing…"));
}

#[test]
fn pull_request_prompt_closes_with_its_pane() {
    let mut a = with_worktree();
    command(&mut a, 'P');
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.mode, Mode::Normal);
}

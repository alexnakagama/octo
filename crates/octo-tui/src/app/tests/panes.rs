use super::*;

#[test]
fn split_pick_lists_hidden_agents_then_profiles() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Idle),
        in_ws(3, 2, AgentState::Idle),
    ]);
    assert_eq!(
        a.split_choices(),
        vec![
            SplitChoice::Pane(PaneId(2)),
            SplitChoice::New(0),
            SplitChoice::New(1)
        ]
    );
    a.open_split_pick(Dir::Right);
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(
        a.splits.as_ref().unwrap().leaves(),
        vec![PaneId(1), PaneId(2)]
    );
    assert_eq!(a.focused(), Some(PaneId(2)));
}

#[test]
fn split_pick_escape_leaves_the_layout() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.open_split_pick(Dir::Down);
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
}

#[test]
fn split_pick_error_clears_the_pending_split() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.open_split_pick(Dir::Right);
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Enter));
    a.on_server(ServerMsg::Error {
        message: "no".into(),
    });
    a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Idle)));
    a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(2)]);
}

#[test]
fn split_pick_new_opens_the_form_for_that_profile() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.open_split_pick(Dir::Down);
    // `w` is no shortcut here any more.
    a.on_key(press(KeyCode::Char('w')));
    a.on_key(press(KeyCode::Char('2')));
    assert_eq!(a.mode, Mode::Spawn);
    assert_eq!(
        a.spawn,
        Some(SpawnForm::new(
            1,
            false,
            Some((PaneId(1), Dir::Down)),
            Some("/repo".into())
        ))
    );
    // A failed start keeps the split it was for.
    spawned(a.on_key(press(KeyCode::Enter)));
    fail(&mut a);
    assert_eq!(
        a.spawn.as_ref().unwrap().split,
        Some((PaneId(1), Dir::Down))
    );
    a.on_key(press(KeyCode::Esc));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
}

#[test]
fn split_pick_target_gone_falls_back_to_show() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.open_split_pick(Dir::Right);
    a.on_key(press(KeyCode::Down));
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Enter));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Idle)));
    a.on_server(ServerMsg::Spawned { pane: PaneId(3) });
    assert_eq!(a.focused(), Some(PaneId(3)));
    assert!(a.splits.as_ref().unwrap().contains(PaneId(3)));
}

#[test]
fn prefix_pipe_and_dash_open_the_picker() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('|')));
    assert!(matches!(
        a.mode,
        Mode::SplitPick {
            dir: Dir::Right,
            ..
        }
    ));
    a.on_key(press(KeyCode::Esc));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('-')));
    assert!(matches!(a.mode, Mode::SplitPick { dir: Dir::Down, .. }));
}

#[test]
fn prefix_arrows_move_between_splits_and_zero_removes() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.show_split(PaneId(2), PaneId(1), Dir::Right);
    assert_eq!(a.focused(), Some(PaneId(2)));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Left));
    assert_eq!(a.focused(), Some(PaneId(1)));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Right));
    assert_eq!(a.focused(), Some(PaneId(2)));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('0')));
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
    assert_eq!(a.focused(), Some(PaneId(1)));
    assert_eq!(a.panes.len(), 2);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('0')));
    assert!(a.flash().is_some());
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
}

#[test]
fn prefix_arrows_with_one_split_keep_next_and_previous() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Down));
    assert_eq!(a.focused(), Some(PaneId(2)));
}

#[test]
fn prefix_shift_arrows_resize() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.show_split(PaneId(2), PaneId(1), Dir::Right);
    let area = ratatui::layout::Rect::new(0, 0, 101, 40);
    let before = a.splits.as_ref().unwrap().areas(area)[0].1.width;
    a.on_key(prefix());
    a.on_key(KeyEvent::new(KeyCode::Left, KeyModifiers::SHIFT));
    let after = a.splits.as_ref().unwrap().areas(area)[0].1.width;
    assert_ne!(before, after);
}

#[test]
fn switch_keeps_focus_per_workspace() {
    let mut a = two_workspaces();
    a.show(PaneId(2));
    a.zoomed = true;
    a.switch_workspace(WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(3)));
    assert!(!a.zoomed);
    a.show(PaneId(4));
    a.switch_workspace(WorkspaceId(1));
    assert_eq!(a.focused(), Some(PaneId(2)));
    assert!(a.zoomed);
    a.switch_workspace(WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(4)));
    a.on_server(ServerMsg::WorkspaceRemoved {
        workspace: WorkspaceId(2),
    });
    assert_eq!(a.current, WorkspaceId(1));
    assert_eq!(a.focused(), Some(PaneId(2)));
}

#[test]
fn waiting_jumps_across_workspaces() {
    let mut a = two_workspaces();
    a.on_server(ServerMsg::PaneUpdated(in_ws(4, 2, AgentState::Waiting)));
    a.focus_next_waiting();
    assert_eq!(a.current, WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(4)));
    a.switch_workspace(WorkspaceId(1));
    a.mode = Mode::Overview { selected: 0 };
    a.on_key(press(KeyCode::Enter));
    assert_eq!(a.current, WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(4)));
}

#[test]
fn only_current_workspace_is_on_screen() {
    let mut a = two_workspaces();
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
    a.switch_workspace(WorkspaceId(2));
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
    // A pane that appears elsewhere doesn't steal focus.
    a.on_server(ServerMsg::PaneAdded(info(5, AgentState::Idle)));
    assert_eq!(a.focused(), Some(PaneId(3)));
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
}

#[test]
fn show_replaces_the_focused_leaf_or_focuses_a_visible_one() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Idle),
        info(3, AgentState::Idle),
    ]);
    a.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), Dir::Right, PaneId(2));
    a.show(PaneId(2));
    assert_eq!(a.focused(), Some(PaneId(2)));
    a.show(PaneId(3));
    assert_eq!(a.focused(), Some(PaneId(3)));
    assert_eq!(
        a.splits.as_ref().unwrap().leaves(),
        vec![PaneId(1), PaneId(3)]
    );
    a.show(PaneId(1));
    assert_eq!(
        a.splits.as_ref().unwrap().leaves(),
        vec![PaneId(1), PaneId(3)]
    );
    assert_eq!(a.focused(), Some(PaneId(1)));
}

#[test]
fn new_agent_replaces_the_focused_leaf() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.pending_focus = Some(PaneId(3));
    a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Idle)));
    assert_eq!(a.focused(), Some(PaneId(3)));
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
}

#[test]
fn removing_a_split_focuses_its_sibling() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), Dir::Right, PaneId(2));
    a.show(PaneId(2));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
    assert_eq!(a.focused(), Some(PaneId(1)));
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(1)]);
    // Lone leaf: the sidebar neighbour takes over.
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.focused(), None);
    assert!(a.splits.is_none());
}

#[test]
fn removing_the_lone_leaf_falls_back_to_the_neighbour() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.focused(), Some(PaneId(2)));
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(2)]);
}

#[test]
fn background_removal_prunes_saved_trees() {
    let mut a = two_workspaces();
    a.switch_workspace(WorkspaceId(2));
    a.splits
        .as_mut()
        .unwrap()
        .split(PaneId(3), Dir::Down, PaneId(4));
    a.switch_workspace(WorkspaceId(1));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(4) });
    a.switch_workspace(WorkspaceId(2));
    assert_eq!(a.splits.as_ref().unwrap().leaves(), vec![PaneId(3)]);
    assert_eq!(a.focused(), Some(PaneId(3)));
    // A focused leaf removed in the background hands focus to its sibling.
    a.splits
        .as_mut()
        .unwrap()
        .split(PaneId(3), Dir::Down, PaneId(4));
    a.on_server(ServerMsg::PaneAdded(in_ws(4, 2, AgentState::Idle)));
    a.show(PaneId(4));
    a.switch_workspace(WorkspaceId(1));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(4) });
    a.switch_workspace(WorkspaceId(2));
    assert_eq!(a.focused(), Some(PaneId(3)));
}

#[test]
fn cannot_close_the_last_workspace() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('&')));
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.flash().is_some());
}

#[test]
fn jumps_to_waiting_agent() {
    let mut a = app(vec![
        info(1, AgentState::Working),
        info(2, AgentState::Idle),
        info(3, AgentState::Waiting),
    ]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('a')));
    assert_eq!(a.focused(), Some(PaneId(3)));
    assert_eq!(a.waiting_count(), 1);
}

#[test]
fn waiting_visits_oldest_first_and_wraps() {
    let waiting = |id, since| {
        let mut i = info(id, AgentState::Waiting);
        i.state_since = since;
        i
    };
    let mut a = app(vec![
        info(1, AgentState::Working),
        waiting(2, 300),
        waiting(3, 100),
        waiting(4, 200),
    ]);
    let mut seen = Vec::new();
    for _ in 0..4 {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char('a')));
        seen.push(a.focused());
    }
    let ids = [3, 4, 2, 3].map(|n| Some(PaneId(n)));
    assert_eq!(seen, ids);
}

#[test]
fn permission_prompts_come_first() {
    let waiting = |id, since, kind: Option<octo_protocol::ActivityKind>| {
        let mut i = info(id, AgentState::Waiting);
        i.state_since = since;
        i.activity = kind.map(|kind| octo_protocol::Activity {
            kind,
            text: String::new(),
        });
        i
    };
    use octo_protocol::ActivityKind::{Permission, TurnDone};
    let mut a = app(vec![
        waiting(1, 100, Some(TurnDone)),
        waiting(2, 300, Some(Permission)),
        waiting(3, 200, Some(Permission)),
        info(4, AgentState::Idle),
    ]);
    let ids = |v: [u32; 4]| v.map(PaneId).to_vec();
    assert_eq!(a.overview_order(), ids([3, 2, 1, 4]));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('a')));
    assert_eq!(a.focused(), Some(PaneId(3)));
}

#[test]
fn spawned_pane_gets_focus_even_if_reply_comes_first() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
    assert_eq!(a.focused(), Some(PaneId(1)));
    a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Starting)));
    assert_eq!(a.focused(), Some(PaneId(2)));
}

#[test]
fn attention_covers_pr_trouble_after_waiting_agents() {
    let mut permission = info(4, AgentState::Waiting);
    permission.state_since = 9;
    permission.activity = Some(octo_protocol::Activity {
        kind: ActivityKind::Permission,
        text: "Allow Bash".into(),
    });
    let a = app(vec![
        failing_pr(1, AgentState::Idle),
        failing_pr(2, AgentState::Working),
        info(3, AgentState::Waiting),
        permission,
    ]);
    assert_eq!(a.overview_order(), [4, 3, 1, 2].map(PaneId));
    assert_eq!(a.waiting_count(), 3);
    assert_eq!(a.waiting_in(WorkspaceId(1)), 3);
}

#[test]
fn state_counts_count_every_agent_once() {
    let a = app(vec![
        info(1, AgentState::Starting),
        info(2, AgentState::Working),
        info(3, AgentState::Waiting),
        info(4, AgentState::Idle),
        in_ws(5, 2, AgentState::Exited { code: Some(0) }),
        failing_pr(6, AgentState::Idle),
    ]);
    let c = a.state_counts();
    assert_eq!(
        c,
        StateCounts {
            waiting: 2,
            working: 2,
            idle: 1,
            exited: 1,
        }
    );
    assert_eq!(c.waiting, a.waiting_count());
    assert_eq!(c.waiting + c.working + c.idle + c.exited, a.panes.len());
}

#[test]
fn repeat_within_cooldown_is_suppressed() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Working),
    ]);
    assert_eq!(update(&mut a, 2, AgentState::Waiting).len(), 1);
    assert!(update(&mut a, 2, AgentState::Working).is_empty());
    assert!(update(&mut a, 2, AgentState::Waiting).is_empty());
}

#[test]
fn resize_only_when_changed() {
    let mut a = app(vec![]);
    let s = Size { rows: 10, cols: 40 };
    let one = vec![PaneSize {
        pane: PaneId(1),
        size: s,
    }];
    assert!(a.set_sizes(s, one.clone()).is_some());
    assert!(a.set_sizes(s, one.clone()).is_none());
    let other = Size { rows: 5, cols: 20 };
    let Some(Action::Send(ClientMsg::Resize { panes, .. })) = a.set_sizes(
        s,
        vec![
            one[0],
            PaneSize {
                pane: PaneId(2),
                size: other,
            },
        ],
    ) else {
        panic!("expected a resize");
    };
    assert_eq!(
        panes,
        vec![PaneSize {
            pane: PaneId(2),
            size: other
        }]
    );
}

#[test]
fn zoom_shows_only_the_focused_tile() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Idle),
        info(3, AgentState::Idle),
    ]);
    a.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), Dir::Right, PaneId(2));
    a.show(PaneId(2));
    let main = ratatui::layout::Rect::new(0, 0, 100, 30);
    let ids = |a: &App| {
        crate::view::tile_areas(a, main)
            .iter()
            .map(|t| t.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(ids(&a), vec![PaneId(1), PaneId(2)]);
    command(&mut a, 'z');
    assert!(a.zoomed);
    assert_eq!(ids(&a), vec![PaneId(2)]);
    command(&mut a, 'z');
    assert_eq!(ids(&a).len(), 2);
}

#[test]
fn small_screens_show_only_the_focused_tile() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.splits
        .as_mut()
        .unwrap()
        .split(PaneId(1), Dir::Right, PaneId(2));
    a.show(PaneId(2));
    let tiles = crate::view::tile_areas(&a, ratatui::layout::Rect::new(0, 0, 30, 10));
    assert_eq!(tiles.len(), 1);
    assert_eq!(tiles[0].0, PaneId(2));
    // The tree is kept for when there is room.
    assert_eq!(a.splits.as_ref().unwrap().leaves().len(), 2);
}

#[test]
fn moving_the_focus_marks_finished_turns_seen() {
    let waiting = |id, kind| PaneInfo {
        activity: Some(Activity {
            kind,
            text: "x".into(),
        }),
        ..info(id, AgentState::Waiting)
    };
    let seen = |id| Action::Send(ClientMsg::Seen { pane: PaneId(id) });
    let mut a = app(vec![
        waiting(1, ActivityKind::TurnDone),
        waiting(2, ActivityKind::TurnDone),
        waiting(3, ActivityKind::Permission),
        info(4, AgentState::Waiting),
    ]);
    a.show(PaneId(1));
    let before = a.focused();
    assert!(a.seen_since(before).is_empty());
    a.show(PaneId(2));
    assert_eq!(a.seen_since(before), vec![seen(1), seen(2)]);
    // One that asks something, or might, keeps waiting.
    a.show(PaneId(3));
    assert!(a.seen_since(Some(PaneId(4))).is_empty());
}

#[test]
fn cursor_style_follows_the_focused_pane() {
    use vt100::CursorStyle;
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.focused = Some(PaneId(1));
    assert_eq!(a.cursor_style(), CursorStyle::Default);
    a.on_server(ServerMsg::Output {
        pane: PaneId(1),
        seq: 1,
        data: b"\x1b[2 q".to_vec(),
    });
    assert_eq!(a.cursor_style(), CursorStyle::SteadyBlock);
    a.focused = Some(PaneId(2));
    assert_eq!(a.cursor_style(), CursorStyle::Default);
    a.focused = None;
    assert_eq!(a.cursor_style(), CursorStyle::Default);
}

#[test]
fn enters_for_two_panes_are_both_sent() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    for (i, pane) in [PaneId(1), PaneId(2)].into_iter().enumerate() {
        a.panes[i].info.command = vec!["claude".into()];
        a.on_server(ServerMsg::Snapshot {
            pane,
            seq: 0,
            size: Size { rows: 3, cols: 40 },
            data: b"\x1b[?2004h".to_vec(),
        });
    }
    assert!(a.paste_to_agent(PaneId(1), "a", "reply").is_some());
    assert!(a.paste_to_agent(PaneId(2), "b", "reply").is_some());
    // A new paste replaces the entry of its pane.
    assert!(a.paste_to_agent(PaneId(1), "c", "reply").is_some());
    assert_eq!(a.pending_enter.len(), 2);
    std::thread::sleep(ENTER_DELAY);
    a.tick();
    let enter_to = |pane| {
        Action::Send(ClientMsg::Input {
            pane,
            data: b"\r".to_vec(),
        })
    };
    assert_eq!(
        a.take_actions(),
        vec![enter_to(PaneId(2)), enter_to(PaneId(1))]
    );
    assert!(a.pending_enter.is_empty());
}

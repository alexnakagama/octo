use super::*;

#[test]
fn split_pick_new_agent_splits_when_it_arrives_in_either_order() {
    let mut a = app(vec![info(1, AgentState::Idle)]);
    a.open_split_pick(Dir::Right);
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.mode, Mode::Spawn);
    spawned(a.on_key(press(KeyCode::Enter)));
    a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
    a.on_server(ServerMsg::PaneAdded(info(2, AgentState::Starting)));
    assert_eq!(
        a.splits.as_ref().unwrap().leaves(),
        vec![PaneId(1), PaneId(2)]
    );
    assert_eq!(a.focused(), Some(PaneId(2)));

    a.open_split_pick(Dir::Down);
    // The first agent is hidden no more, so the profiles come first.
    a.on_key(press(KeyCode::Enter));
    a.on_key(press(KeyCode::Enter));
    a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Starting)));
    a.on_server(ServerMsg::Spawned { pane: PaneId(3) });
    assert_eq!(a.splits.as_ref().unwrap().leaves().len(), 3);
    assert_eq!(a.focused(), Some(PaneId(3)));
}

#[test]
fn workspaces_follow_the_manual_order() {
    let mut a = two_workspaces();
    a.on_server(ServerMsg::WorkspaceAdded(ws(3, "three")));
    let listed = |a: &App| a.workspaces.iter().map(|w| w.id.0).collect::<Vec<_>>();
    // Workspace 3 takes the first place; the others shift right.
    for (id, order) in [(3, 1), (1, 2), (2, 3)] {
        a.on_server(ServerMsg::WorkspaceUpdated(WorkspaceInfo {
            order,
            ..ws(id, "moved")
        }));
    }
    assert_eq!(listed(&a), vec![3, 1, 2]);
    assert_eq!(a.current, WorkspaceId(1), "a move switches nothing");

    command(&mut a, '1');
    assert_eq!(a.current, WorkspaceId(3));
    command(&mut a, '3');
    assert_eq!(a.current, WorkspaceId(2));
    command(&mut a, ')');
    assert_eq!(a.current, WorkspaceId(3));
    command(&mut a, '(');
    assert_eq!(a.current, WorkspaceId(2));
}

#[test]
fn created_order_is_insertion() {
    let a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Waiting),
        info(3, AgentState::Working),
    ]);
    assert_eq!(ids(&a), [1, 2, 3]);
}

#[test]
fn attention_order_puts_waiting_first() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Exited { code: Some(0) }),
        info(3, AgentState::Working),
        info(4, AgentState::Waiting),
        info(5, AgentState::Starting),
        info(6, AgentState::Waiting),
        in_ws(7, 2, AgentState::Waiting),
    ]);
    a.panes[3].info.state_since = 20;
    a.panes[5].info.state_since = 10;
    a.sidebar_order = SidebarOrder::Attention;
    // Longest-waiting first, then working, starting, idle, exited.
    assert_eq!(ids(&a), [6, 4, 3, 5, 1, 2]);
}

fn in_state(id: u32, state: AgentState, state_since: u64) -> PaneInfo {
    PaneInfo {
        state_since,
        spawned_at: 0,
        ..info(id, state)
    }
}

#[test]
fn short_bursts_do_not_move_rows() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.sidebar_order = SidebarOrder::Attention;
    let now = octo_protocol::now_ms();
    a.on_server(ServerMsg::PaneUpdated(in_state(
        2,
        AgentState::Working,
        now,
    )));
    a.tick();
    assert_eq!(
        a.sidebar_groups(),
        [(SidebarGroup::Quiet, vec![PaneId(1), PaneId(2)])]
    );

    // The same burst, once it has lasted long enough.
    a.panes[1].info.state_since = now - GROUP_HOLD_MS;
    a.tick();
    assert_eq!(
        a.sidebar_groups(),
        [
            (SidebarGroup::Working, vec![PaneId(2)]),
            (SidebarGroup::Quiet, vec![PaneId(1)]),
        ]
    );
}

#[test]
fn waiting_moves_a_row_at_once_and_is_held_after() {
    let mut a = app(vec![info(1, AgentState::Idle), info(2, AgentState::Idle)]);
    a.sidebar_order = SidebarOrder::Attention;
    let now = octo_protocol::now_ms();
    a.on_server(ServerMsg::PaneUpdated(in_state(
        2,
        AgentState::Waiting,
        now,
    )));
    assert_eq!(
        a.sidebar_groups(),
        [
            (SidebarGroup::NeedsYou, vec![PaneId(2)]),
            (SidebarGroup::Quiet, vec![PaneId(1)]),
        ]
    );

    // Pane 2 is answered but not moved yet: it goes after the waiting one.
    a.on_server(ServerMsg::PaneUpdated(in_state(
        2,
        AgentState::Working,
        now,
    )));
    a.on_server(ServerMsg::PaneUpdated(in_state(
        1,
        AgentState::Waiting,
        now,
    )));
    assert_eq!(
        a.sidebar_groups(),
        [(SidebarGroup::NeedsYou, vec![PaneId(1), PaneId(2)])]
    );
}

#[test]
fn pinned_panes_come_first_in_both_orders() {
    let mut a = app(vec![
        info(1, AgentState::Waiting),
        info(2, AgentState::Working),
        pinned(3, AgentState::Idle),
    ]);
    assert_eq!(ids(&a), [3, 1, 2]);
    a.sidebar_order = SidebarOrder::Attention;
    assert_eq!(
        a.sidebar_groups(),
        [
            (SidebarGroup::Pinned, vec![PaneId(3)]),
            (SidebarGroup::NeedsYou, vec![PaneId(1)]),
            (SidebarGroup::Working, vec![PaneId(2)]),
        ]
    );
}

#[test]
fn pinned_waiting_pane_stays_under_pinned() {
    let mut a = app(vec![
        info(1, AgentState::Waiting),
        pinned(2, AgentState::Waiting),
    ]);
    a.sidebar_order = SidebarOrder::Attention;
    assert_eq!(
        a.sidebar_groups(),
        [
            (SidebarGroup::Pinned, vec![PaneId(2)]),
            (SidebarGroup::NeedsYou, vec![PaneId(1)]),
        ]
    );
}

#[test]
fn pinned_panes_keep_the_manual_order() {
    // Pane 1 has waited longer, but pane 2 was put above it by hand.
    let waiting = |id, order, since| PaneInfo {
        order,
        state_since: since,
        ..pinned(id, AgentState::Waiting)
    };
    let mut a = app(vec![waiting(1, 2, 1), waiting(2, 1, 2)]);
    a.sidebar_order = SidebarOrder::Attention;
    assert_eq!(ids(&a), [2, 1]);
}

#[test]
fn next_follows_sidebar_order() {
    let mut a = app(vec![
        info(1, AgentState::Idle),
        info(2, AgentState::Waiting),
        info(3, AgentState::Working),
    ]);
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('S')));
    assert_eq!(a.sidebar_order, SidebarOrder::Attention);
    a.show(PaneId(2));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('n')));
    assert_eq!(a.focused(), Some(PaneId(3)));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('n')));
    assert_eq!(a.focused(), Some(PaneId(1)));
    a.on_key(prefix());
    a.on_key(press(KeyCode::Char('S')));
    assert_eq!(a.sidebar_order, SidebarOrder::Created);
}

#[test]
fn sidebar_follows_the_manual_order() {
    let ordered = |id, order| PaneInfo {
        order,
        ..info(id, AgentState::Idle)
    };
    let mut a = app(vec![ordered(1, 1), ordered(2, 2), ordered(3, 3)]);
    for (id, order) in [(3, 1), (1, 2), (2, 3)] {
        a.on_server(ServerMsg::PaneUpdated(ordered(id, order)));
    }
    assert_eq!(ids(&a), [3, 1, 2]);

    a.show(PaneId(3));
    assert_eq!(a.focused_index(), Some(0));
    for (c, id) in [('n', 1), ('n', 2), ('n', 3), ('p', 2)] {
        a.on_key(prefix());
        a.on_key(press(KeyCode::Char(c)));
        assert_eq!(a.focused(), Some(PaneId(id)));
    }
}

#[test]
fn pin_key_without_a_focused_pane_sends_nothing() {
    let mut a = app(Vec::new());
    a.on_key(prefix());
    assert_eq!(a.on_key(press(KeyCode::Char('*'))), []);
}

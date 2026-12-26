use super::*;

#[test]
fn mouse_click_focuses_other_pane_and_header_toggles_zoom() {
    let mut a = two();
    a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
    assert_eq!(a.focused(), Some(PaneId(2)));
    a.on_mouse(click(), Some(Target::Header(PaneId(1))));
    assert_eq!(a.focused(), Some(PaneId(1)));
    assert!(!a.zoomed);
    a.on_mouse(click(), Some(Target::Header(PaneId(1))));
    assert!(a.zoomed);
}

/// Left-clicks the top-right corner of the screen, where the newest toast is.
fn click_toast(a: &mut App) {
    let screen = ratatui::layout::Rect::new(0, 0, 120, 40);
    let target = crate::view::hit(a, screen, 119, 0);
    assert_eq!(target, Some(Target::Toast(0)));
    a.on_mouse(click(), target);
}

#[test]
fn click_on_toast_focuses_its_pane() {
    let mut a = two();
    a.toasts.push(Toast {
        text: "p2 is waiting".into(),
        kind: ToastKind::Waiting,
        pane: Some(PaneId(2)),
        born: Instant::now(),
    });
    click_toast(&mut a);
    assert_eq!(a.focused(), Some(PaneId(2)));
    assert!(a.toasts.iter().next().is_none());
    assert!(a.selection.is_none());
}

#[test]
fn click_on_info_toast_dismisses_it() {
    let mut a = two();
    a.set_flash("copied");
    click_toast(&mut a);
    assert_eq!(a.focused(), Some(PaneId(1)));
    assert!(a.toasts.iter().next().is_none());
    assert!(a.selection.is_none());
}

#[test]
fn mouse_click_leaves_scroll_mode_on_focus_change() {
    let mut a = scrolling();
    a.on_scroll(3);
    let id = a.panes[0].info.id;
    let other = PaneId(id.0 + 100);
    a.panes.push(PaneEntry::new(
        info(other.0, AgentState::Idle),
        Size { rows: 3, cols: 40 },
    ));
    let actions = a.on_mouse(
        click(),
        Some(Target::Term {
            pane: other,
            col: 0,
            row: 0,
        }),
    );
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.focused(), Some(other));
    assert_eq!(actions, vec![Action::SetMouseCapture(false)]);
}

/// Presses on workspace `from`, drags through `path` and releases on its
/// last step.
fn drag_workspace(a: &mut App, from: u32, path: &[Option<u32>]) -> Vec<Action> {
    let entry = |id: u32| Target::Workspace(WorkspaceId(id));
    let drag = MouseEvent {
        kind: MouseEventKind::Drag(MouseButton::Left),
        ..click()
    };
    let mut actions = a.on_mouse(click(), Some(entry(from)));
    for step in path {
        actions.extend(a.on_mouse(drag, step.map(entry)));
    }
    let last = path.last().copied().flatten();
    actions.extend(a.on_mouse(release(), last.map(entry)));
    actions
}

#[test]
fn workspace_drag_moves_it() {
    let moved = |workspace, to| {
        vec![Action::Send(ClientMsg::MoveWorkspace {
            workspace: WorkspaceId(workspace),
            to: WorkspaceId(to),
        })]
    };
    let mut a = two_workspaces();
    assert_eq!(drag_workspace(&mut a, 1, &[Some(2)]), moved(1, 2));
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.workspace_drag.is_none());
    // Dragging another one switches to it at the press.
    assert_eq!(drag_workspace(&mut a, 2, &[Some(1)]), moved(2, 1));
    assert_eq!(a.current, WorkspaceId(2));
}

#[test]
fn workspace_drag_outside_cancels() {
    let mut a = two_workspaces();
    assert!(drag_workspace(&mut a, 1, &[Some(2), None]).is_empty());
    assert_eq!(a.mode, Mode::Normal);
    assert!(a.workspace_drag.is_none());
}

#[test]
fn workspace_drag_and_back_opens_no_menu() {
    let mut a = two_workspaces();
    assert!(drag_workspace(&mut a, 1, &[None, Some(1)]).is_empty());
    assert_eq!(a.mode, Mode::Normal);
    // Moving within the entry is still a click.
    drag_workspace(&mut a, 1, &[Some(1)]);
    assert!(matches!(a.mode, Mode::Menu { .. }));
}

#[test]
fn click_other_workspace_opens_no_menu() {
    let mut a = two_workspaces();
    click_workspace(&mut a, 2);
    assert_eq!(a.current, WorkspaceId(2));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn click_current_workspace_opens_menu() {
    let mut a = two_workspaces();
    // Another workspace still switches.
    a.on_mouse(click(), Some(Target::Workspace(WorkspaceId(2))));
    assert_eq!(a.current, WorkspaceId(2));
    assert_eq!(a.mode, Mode::Normal);
    a.on_mouse(release(), Some(Target::Workspace(WorkspaceId(2))));
    assert_eq!(a.mode, Mode::Normal);
    // The current one opens the menu.
    click_workspace(&mut a, 2);
    assert_eq!(
        a.mode,
        Mode::Menu {
            on: MenuFor::Workspace(WorkspaceId(2)),
            selected: 0
        }
    );
    // A click outside closes it.
    a.on_mouse(click(), Some(Target::MenuOutside));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn right_click_opens_the_menu_of_any_workspace() {
    let right = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        ..click()
    };
    let mut a = two_workspaces();
    a.on_mouse(right, Some(Target::Workspace(WorkspaceId(2))));
    assert_eq!(
        a.mode,
        Mode::Menu {
            on: MenuFor::Workspace(WorkspaceId(2)),
            selected: 0
        }
    );
    // It doesn't switch, and the menu acts on the clicked workspace.
    assert_eq!(a.current, WorkspaceId(1));
    a.on_mouse(click(), Some(Target::MenuItem(0)));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(2))));
    assert_eq!(a.input, "two");
    // Other modes ignore it.
    a.on_mouse(right, Some(Target::Workspace(WorkspaceId(1))));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Rename(WorkspaceId(2))));
    a.on_key(press(KeyCode::Esc));
    // Outside the menu it closes it.
    a.on_mouse(right, Some(Target::Workspace(WorkspaceId(1))));
    a.on_mouse(right, Some(Target::MenuOutside));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn right_click_opens_the_menu_of_an_agent() {
    let right = MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        column: 5,
        row: 3,
        modifiers: KeyModifiers::NONE,
    };
    for target in [Target::Sidebar(PaneId(2)), Target::Header(PaneId(2))] {
        let mut a = two();
        a.on_mouse(right, Some(target));
        let on = MenuFor::Pane {
            pane: PaneId(2),
            col: 5,
            row: 3,
        };
        assert_eq!(a.mode, Mode::Menu { on, selected: 0 });
        // The focus stays; the menu acts on the clicked agent.
        assert_eq!(a.focused(), Some(PaneId(1)));
        a.on_mouse(click(), Some(Target::MenuItem(0)));
        assert_eq!(a.mode, Mode::Prompt(PromptFor::RenamePane(PaneId(2))));
        assert_eq!(a.input, "p2");
        a.on_key(press(KeyCode::Esc));

        // Closing asks first.
        a.on_mouse(right, Some(target));
        a.on_mouse(click(), Some(Target::MenuItem(2)));
        assert_eq!(a.mode, Mode::Confirm(Pending::ClosePane(PaneId(2))));
        assert_eq!(
            a.on_key(press(KeyCode::Char('y'))),
            vec![Action::Send(ClientMsg::Close { pane: PaneId(2) })]
        );
        a.on_mouse(right, Some(target));
        a.on_mouse(click(), Some(Target::MenuItem(2)));
        assert!(a.on_key(press(KeyCode::Char('n'))).is_empty());
        assert_eq!(a.mode, Mode::Normal);
    }
}

#[test]
fn mouse_ignored_in_prefix_mode() {
    let mut a = two();
    a.mode = Mode::Prefix;
    a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
    assert_eq!(a.focused(), Some(PaneId(1)));
    assert_eq!(a.mode, Mode::Prefix);
}

fn term(pane: u32) -> Option<Target> {
    Some(Target::Term {
        pane: PaneId(pane),
        col: 2,
        row: 1,
    })
}

#[test]
fn mouse_wheel_enters_scroll_and_leaves_at_bottom() {
    let mut a = scrolling();
    a.on_key(press(KeyCode::Esc));
    a.mouse = true;
    assert_eq!(a.mode, Mode::Normal);
    let up = wheel(MouseEventKind::ScrollUp);
    assert!(a.on_mouse(up, term(1)).is_empty());
    assert_eq!(a.mode, Mode::Scroll);
    assert_eq!(a.panes[0].mirror.scroll_offset(), 3);
    let down = wheel(MouseEventKind::ScrollDown);
    assert!(a.on_mouse(down, term(1)).is_empty());
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.panes[0].mirror.scroll_offset(), 0);
}

#[test]
fn mouse_wheel_without_capture_flag_asks_for_capture() {
    let mut a = scrolling();
    a.on_key(press(KeyCode::Esc));
    let up = wheel(MouseEventKind::ScrollUp);
    assert_eq!(a.on_mouse(up, term(1)), vec![Action::SetMouseCapture(true)]);
}

#[test]
fn mouse_passthrough_to_program_with_mouse_mode() {
    let mut a = two();
    a.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 1,
        size: Size { rows: 3, cols: 10 },
        data: b"\x1b[?1000h\x1b[?1006h".to_vec(),
    });
    let actions = a.on_mouse(click(), term(1));
    assert_eq!(
        actions,
        vec![Action::Send(ClientMsg::Input {
            pane: PaneId(1),
            data: b"\x1b[<0;3;2M".to_vec(),
        })]
    );
    // A click on another pane only focuses it.
    assert!(a.on_mouse(click(), term(2)).is_empty());
    assert_eq!(a.focused(), Some(PaneId(2)));
}

#[test]
fn only_a_press_counts_as_input() {
    let mut a = two_showing(b"\x1b[?1003h\x1b[?1006h");
    let mut send = |kind| match a.on_mouse(wheel(kind), term(1)).pop() {
        Some(Action::Send(msg)) => msg,
        other => panic!("{other:?}"),
    };
    for kind in [
        MouseEventKind::Moved,
        MouseEventKind::Up(MouseButton::Left),
        MouseEventKind::ScrollUp,
    ] {
        assert!(matches!(send(kind), ClientMsg::Pointer { .. }), "{kind:?}");
    }
    let press = send(MouseEventKind::Down(MouseButton::Left));
    assert!(matches!(press, ClientMsg::Input { .. }));
}

#[test]
fn mouse_wheel_without_history_stays_live() {
    let mut a = two_showing(b"hi");
    a.mouse = true;
    let up = wheel(MouseEventKind::ScrollUp);
    assert!(a.on_mouse(up, term(1)).is_empty());
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn mouse_wheel_reaches_an_unfocused_mouse_program() {
    let mut a = two_showing(b"\x1b[?1000h\x1b[?1006h");
    a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
    let up = wheel(MouseEventKind::ScrollUp);
    assert_eq!(
        a.on_mouse(up, term(1)),
        vec![Action::Send(ClientMsg::Pointer {
            pane: PaneId(1),
            data: b"\x1b[<64;3;2M".to_vec(),
        })]
    );
    assert_eq!(a.focused(), Some(PaneId(1)));
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn mouse_wheel_sends_arrows_to_a_full_screen_program() {
    for (data, arrow) in [
        (&b"\x1b[?1049h"[..], &b"\x1b[A"[..]),
        (b"\x1b[?1049h\x1b[?1h", b"\x1bOA"),
    ] {
        let mut a = two_showing(data);
        a.mouse = true;
        let up = wheel(MouseEventKind::ScrollUp);
        assert_eq!(
            a.on_mouse(up, term(1)),
            vec![Action::Send(ClientMsg::Pointer {
                pane: PaneId(1),
                data: arrow.repeat(3),
            })]
        );
        assert_eq!(a.mode, Mode::Normal);
    }
}

/// Feeds `data` to pane 1 of [`two`].
fn two_showing(data: &[u8]) -> App {
    let mut a = two();
    a.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 1,
        size: Size { rows: 3, cols: 10 },
        data: data.to_vec(),
    });
    a
}

/// Presses at the first cell of pane 1, whose terminal is at (30, 1),
/// drags to (`column`, `row`) on screen and releases.
fn select(a: &mut App, column: u16, row: u16) -> Vec<Action> {
    let target = Some(Target::Term {
        pane: PaneId(1),
        col: 0,
        row: 0,
    });
    let left = MouseButton::Left;
    a.on_mouse(mouse_at(MouseEventKind::Down(left), 30, 1), target);
    a.on_mouse(mouse_at(MouseEventKind::Drag(left), column, row), None);
    a.on_mouse(mouse_at(MouseEventKind::Up(left), column, row), None)
}

#[test]
fn mouse_drag_copies() {
    let mut a = two_showing(b"hello\r\nworld");
    let actions = select(&mut a, 34, 2);
    assert_eq!(actions, vec![Action::Copy("hello\nworld".into())]);
    assert_eq!(a.flash(), Some("copied 2 lines"));
    assert!(a.selection.is_none());
}

#[test]
fn mouse_plain_click_copies_nothing() {
    let mut a = two_showing(b"hello");
    a.on_mouse(
        mouse_at(MouseEventKind::Down(MouseButton::Left), 30, 1),
        term(1),
    );
    let actions = a.on_mouse(mouse_at(MouseEventKind::Up(MouseButton::Left), 30, 1), None);
    assert!(actions.is_empty());
    assert_eq!(a.flash(), None);
    assert!(a.selection.is_none());
}

/// Presses on agent `pane`, drags over `over` and releases there.
fn drag_row(a: &mut App, pane: u32, over: Option<Target>) -> Vec<Action> {
    let left = MouseButton::Left;
    a.on_mouse(click(), Some(Target::Sidebar(PaneId(pane))));
    a.on_mouse(mouse_at(MouseEventKind::Drag(left), 0, 0), over);
    a.on_mouse(mouse_at(MouseEventKind::Up(left), 0, 0), over)
}

#[test]
fn pinned_and_unpinned_panes_cannot_be_dragged_across() {
    let mut a = three();
    for i in [0, 1] {
        a.panes[i].info.pinned = true;
    }
    let over = |id| Some(Target::Sidebar(PaneId(id)));
    assert_eq!(drag_row(&mut a, 1, over(3)), []);
    assert_eq!(drag_row(&mut a, 3, over(1)), []);
    assert_eq!(
        drag_row(&mut a, 1, over(2)),
        [Action::Send(ClientMsg::MovePane {
            pane: PaneId(1),
            to: PaneId(2),
        })]
    );
}

#[test]
fn sidebar_drag_moves_an_agent() {
    let mut a = three();
    let actions = drag_row(&mut a, 3, Some(Target::Sidebar(PaneId(1))));
    assert_eq!(
        actions,
        vec![Action::Send(ClientMsg::MovePane {
            pane: PaneId(3),
            to: PaneId(1)
        })]
    );
    assert_eq!(a.sidebar_drag, None);
    assert_eq!(a.focused(), Some(PaneId(3)));
}

#[test]
fn sidebar_drag_plain_click_only_focuses() {
    let mut a = three();
    a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
    assert_eq!(a.focused(), Some(PaneId(2)));
    let up = mouse_at(MouseEventKind::Up(MouseButton::Left), 0, 0);
    let actions = a.on_mouse(up, Some(Target::Sidebar(PaneId(2))));
    assert!(actions.is_empty());
    assert_eq!(a.sidebar_drag, None);
}

#[test]
fn sidebar_drag_outside_cancels() {
    let mut a = three();
    assert!(drag_row(&mut a, 2, None).is_empty());
    assert!(drag_row(&mut a, 2, Some(Target::Sidebar(PaneId(2)))).is_empty());
    assert_eq!(a.sidebar_drag, None);

    // The target closes before the release.
    let left = MouseButton::Left;
    let over = Some(Target::Sidebar(PaneId(3)));
    a.on_mouse(click(), Some(Target::Sidebar(PaneId(2))));
    a.on_mouse(mouse_at(MouseEventKind::Drag(left), 0, 0), over);
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(3) });
    let up = mouse_at(MouseEventKind::Up(left), 0, 0);
    assert!(a.on_mouse(up, over).is_empty());
    assert_eq!(a.sidebar_drag, None);
}

#[test]
fn sidebar_drag_is_off_in_attention_order() {
    let mut a = three();
    a.sidebar_order = SidebarOrder::Attention;
    assert!(drag_row(&mut a, 3, Some(Target::Sidebar(PaneId(1)))).is_empty());
    assert_eq!(a.sidebar_drag, None);
}

#[test]
fn mouse_drag_over_the_sidebar_stays_in_the_pane() {
    let mut a = two_showing(b"hello\r\nworld");
    let actions = select(&mut a, 0, 2);
    assert_eq!(actions, vec![Action::Copy("hello\nw".into())]);
}

#[test]
fn mouse_drag_goes_to_a_mouse_program_except_in_scroll_mode() {
    let mut a = two_showing(b"\x1b[?1002h\x1b[?1006hhello");
    let actions = select(&mut a, 34, 1);
    assert!(a.selection.is_none());
    assert!(!actions.iter().any(|a| matches!(a, Action::Copy(_))));

    a.mode = Mode::Scroll;
    let actions = select(&mut a, 34, 1);
    assert_eq!(actions, vec![Action::Copy("hello".into())]);
}

/// A selection in progress in pane 1 of [`two`].
fn selecting() -> App {
    let mut a = two_showing(b"1\r\n2\r\n3\r\n4\r\n5");
    let left = MouseButton::Left;
    a.on_mouse(mouse_at(MouseEventKind::Down(left), 32, 1), term(1));
    a.on_mouse(mouse_at(MouseEventKind::Drag(left), 30, 1), None);
    assert!(a.selection.is_some());
    a
}

#[test]
fn selection_scrolls_on_tick_while_past_the_edge() {
    let mut a = two_showing(b"1\r\n2\r\n3\r\n4\r\n5");
    let left = MouseButton::Left;
    // The pane's top is at row 1, so row 0 is past it.
    a.on_mouse(mouse_at(MouseEventKind::Down(left), 32, 2), term(1));
    a.on_mouse(mouse_at(MouseEventKind::Drag(left), 30, 0), None);
    let offset = |a: &App| a.selection.as_ref().map(|s| s.screen().scrollback());
    assert_eq!(offset(&a), Some(1));
    a.tick();
    assert_eq!(offset(&a), Some(2));
    assert_eq!(a.panes[0].mirror.scroll_offset(), 0);
}

#[test]
fn selection_is_cancelled_by_keys_and_paste() {
    let mut a = selecting();
    assert!(a.on_key(press(KeyCode::Esc)).is_empty());
    assert!(a.selection.is_none());

    let mut a = selecting();
    assert!(!a.on_key(press(KeyCode::Char('x'))).is_empty());
    assert!(a.selection.is_none());

    let mut a = selecting();
    assert!(!a.on_paste("x".into()).is_empty());
    assert!(a.selection.is_none());
}

#[test]
fn selection_is_cleared_by_focus_change_removal_and_resize() {
    let mut a = selecting();
    a.on_server(ServerMsg::Output {
        pane: PaneId(1),
        seq: 2,
        data: b"more".to_vec(),
    });
    assert!(a.selection.is_some());

    a.pending_focus = Some(PaneId(3));
    a.on_server(ServerMsg::PaneAdded(info(3, AgentState::Idle)));
    assert!(a.selection.is_none());

    let mut a = selecting();
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert!(a.selection.is_none());

    let mut a = selecting();
    a.set_sizes(
        Size::DEFAULT,
        vec![PaneSize {
            pane: PaneId(1),
            size: Size { rows: 9, cols: 9 },
        }],
    );
    assert!(a.selection.is_none());
}

#[test]
fn ctrl_click_opens_the_link_under_the_pointer() {
    let mut a = two();
    // The program asked for the mouse, with SGR encoding.
    a.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 1,
        size: Size { rows: 3, cols: 40 },
        data: b"\x1b[?1000h\x1b[?1006hsee https://a.example/x now".to_vec(),
    });
    let on = |col| {
        Some(Target::Term {
            pane: PaneId(1),
            col,
            row: 0,
        })
    };
    let ctrl = |ev: MouseEvent| MouseEvent {
        modifiers: KeyModifiers::CONTROL,
        ..ev
    };
    let open = vec![Action::OpenLink("https://a.example/x".into())];
    assert_eq!(a.on_mouse(ctrl(click()), on(6)), open);
    // The release isn't passed on, whether or not Ctrl is still held.
    assert_eq!(a.on_mouse(release(), on(6)), vec![]);

    // Anything else still reaches the program, releases included.
    for ev in [click(), release()] {
        assert!(matches!(a.on_mouse(ev, on(6))[..], [Action::Send(_)]));
        assert!(matches!(a.on_mouse(ctrl(ev), on(0))[..], [Action::Send(_)]));
    }

    // It works in a pane without the focus, and leaves the focus alone.
    a.show(PaneId(2));
    assert_eq!(a.on_mouse(ctrl(click()), on(6)), open);
    assert_eq!(a.focused(), Some(PaneId(2)));
}

use super::*;

#[test]
fn diff_fold_is_stepped_over_by_the_keys() {
    let mut a = folded();
    let cursor = |a: &App| a.diff.as_ref().map(|d| d.cursor);
    for (c, row) in [
        ('j', 6),
        ('j', 7),
        ('k', 6),
        ('k', 0),
        ('G', 9),
        ('g', 0),
        (']', 6),
        ('[', 0),
    ] {
        a.on_key(press(KeyCode::Char(c)));
        assert_eq!(cursor(&a), Some(row), "{c}");
    }
    // A page of three rows on show.
    for (key, row) in [(KeyCode::PageDown, 8), (KeyCode::PageUp, 0)] {
        a.on_key(press(key));
        assert_eq!(cursor(&a), Some(row), "{key:?}");
    }
    a.on_key(press(KeyCode::Char(' ')));
    assert_eq!(a.diff.as_ref().and_then(|d| d.anchor), None);
}

#[test]
fn diff_fold_leaves_ranges_below_it_alone() {
    let mut a = folded();
    let rows = |a: &App| a.diff.as_ref().map(DiffView::selected_rows);
    for c in [']', 'j', 'j', ' ', 'j', 'j'] {
        a.on_key(press(KeyCode::Char(c)));
    }
    assert_eq!(rows(&a), Some((8, 9)));
    for c in ['k', 'k', 'k'] {
        a.on_key(press(KeyCode::Char(c)));
    }
    assert_eq!(rows(&a), Some((7, 8)));
    a.on_mouse(wheel(MouseEventKind::ScrollUp), Some(Target::Diff));
    assert_eq!(rows(&a).map(|r| r.1), Some(8));
}

#[test]
fn diff_fold_of_an_empty_diff_does_not_panic() {
    let mut diff = DiffView::new(PaneId(1), Vec::new(), false);
    diff.set_viewed(Vec::new(), 3);
    diff.move_to(5, 3);
    diff.move_by(-2, 3);
    diff.scroll_to(4, 3);
    assert_eq!((diff.cursor, diff.offset), (0, 0));
}

fn split_of(patch: &str) -> DiffView {
    let lines = patch.lines().map(str::to_owned).collect();
    let mut diff = DiffView::new(PaneId(1), lines, false);
    diff.set_split(true, 20);
    diff
}

#[test]
fn diff_split_shows_a_pair_as_its_removed_row() {
    let more_removed = split_of("@@ -1,3 +1 @@\n-a\n-b\n-c\n+A");
    assert_eq!(more_removed.visible, [0, 1, 2, 3]);
    let mut more_added = split_of("@@ -1 +1,3 @@\n-a\n+A\n+B\n+C");
    assert_eq!(more_added.visible, [0, 1, 3, 4]);
    more_added.set_split(false, 20);
    assert_eq!(more_added.visible, [0, 1, 2, 3, 4]);
}

#[test]
fn diff_split_moves_a_hidden_cursor_and_anchor_to_their_partners() {
    let lines = "@@ -1,2 +1,2 @@\n-a\n-b\n+A\n+B".lines();
    let mut diff = DiffView::new(PaneId(1), lines.map(str::to_owned).collect(), false);
    diff.anchor = Some(3);
    diff.move_to(4, 20);
    diff.set_split(true, 20);
    assert_eq!((diff.anchor, diff.cursor), (Some(1), 2));
}

#[test]
fn diff_split_selection_takes_in_the_partners() {
    let mut diff = split_of("diff --git a/x b/x\n@@ -1,4 +1,2 @@\n-a\n-b\n-c\n+A\n end");
    diff.move_to(2, 20);
    assert_eq!(diff.selected_rows(), (2, 5));
    // No partner, nothing to add.
    diff.move_to(3, 20);
    assert_eq!(diff.selected_rows(), (3, 3));
    let text = "fix".to_owned();
    let comment = review::comment(&diff.parsed, &diff.lines, (2, 5), text).unwrap();
    assert_eq!(comment.quote, ["-a", "-b", "-c", "+A"]);
    assert_eq!(comment.lines, Some(review::LineRef::New(1, 1)));

    let mut down = split_of("@@ -1,3 +1,3 @@\n top\n-a\n-b\n+A\n+B");
    down.anchor = Some(1);
    down.move_to(3, 20);
    assert_eq!(down.selected_rows(), (1, 5));
}

#[test]
fn diff_split_default_follows_the_setting_and_the_code_width() {
    let one = "diff --git a/a b/a\n@@ -1 +1 @@\n-x\n+y\n";
    let two = format!("{one}diff --git a/b b/b\n@@ -1 +1 @@\n-x\n+y\n");
    for (setting, cols, patch, split) in [
        (DiffSplit::Auto, 119, one, false),
        (DiffSplit::Auto, 120, one, true),
        // The file panel takes its share first.
        (DiffSplit::Auto, 140, two.as_str(), false),
        (DiffSplit::Auto, 160, two.as_str(), true),
        (DiffSplit::On, 40, one, true),
        (DiffSplit::Off, 200, one, false),
    ] {
        let mut a = with_worktree();
        a.diff_split = setting;
        let size = Size { rows: 3, cols };
        let pane = PaneId(1);
        a.set_sizes(size, vec![PaneSize { pane, size }]);
        command(&mut a, 'v');
        a.on_server(diff_of(patch));
        let got = a.diff.as_ref().map(|d| d.split);
        assert_eq!(got, Some(split), "{setting:?} at {cols}");
    }
}

#[test]
fn diff_split_toggle_survives_a_refresh() {
    let patch = "diff --git a/a b/a\n@@ -1 +1 @@\n-x\n+y\n";
    let mut a = with_worktree();
    a.diff_split = DiffSplit::Off;
    command(&mut a, 'v');
    a.on_server(diff_of(patch));
    a.on_key(press(KeyCode::Char('w')));
    a.on_server(diff_of(patch));
    let diff = a.diff.as_ref().unwrap();
    assert!(diff.split && !diff.visible.contains(&3));
    a.on_key(press(KeyCode::Char('w')));
    assert!(!a.diff.as_ref().unwrap().split);
}

#[test]
fn diff_split_finds_the_comment_on_a_pair() {
    let mut a = with_worktree();
    command(&mut a, 'v');
    a.on_server(diff_of("diff --git a/a b/a\n@@ -1 +1 @@\n-x\n+y\n"));
    let diff = a.diff.as_mut().unwrap();
    diff.set_split(true, 20);
    diff.move_to(2, 20);
    a.save_comment("fix");
    assert_eq!(a.comment_at_cursor(false), Some(0));
}

#[test]
fn diff_cursor_never_lands_on_a_hidden_row() {
    const PATCH: &str = "diff --git a/a b/a\nindex 1..2 100644\n--- a/a\n+++ b/a\n\
                         @@ -1 +1 @@\n-a\n+b\n\
                         diff --git a/b b/c\nsimilarity index 100%\n\
                         rename from b\nrename to c";
    let mut a = with_worktree();
    command(&mut a, 'v');
    a.on_server(diff_of(PATCH));
    let cursor = |a: &App| a.diff.as_ref().map(|d| d.cursor);
    assert_eq!(a.diff.as_ref().unwrap().visible, [0, 4, 5, 6, 7]);

    for (c, row) in [('j', 4), ('k', 0), ('G', 7), ('j', 7), ('g', 0)] {
        a.on_key(press(KeyCode::Char(c)));
        assert_eq!(cursor(&a), Some(row), "{c}");
    }
    for kind in [MouseEventKind::ScrollDown, MouseEventKind::ScrollUp] {
        a.on_mouse(wheel(kind), Some(Target::Diff));
        let diff = a.diff.as_ref().unwrap();
        assert!(diff.visible.contains(&diff.cursor), "{}", diff.cursor);
    }
    // A range from the file's header holds nothing but the header.
    a.on_key(press(KeyCode::Char('g')));
    a.on_key(press(KeyCode::Char(' ')));
    a.on_key(press(KeyCode::Char('j')));
    assert_eq!(cursor(&a), Some(0));
    a.on_key(press(KeyCode::Esc));

    // A newer diff that has a hidden row where the cursor was.
    a.on_key(press(KeyCode::Char('j')));
    a.on_server(diff_of(
        "diff --git a/a b/a\nnew file mode 100644\nindex 0..1\n--- /dev/null\n\
         +++ b/a\n@@ -0,0 +1 @@\n+a",
    ));
    assert_eq!(cursor(&a), Some(0));
}

fn view_state(a: &App) -> (usize, Vec<bool>) {
    let diff = a.diff.as_ref().unwrap();
    (diff.cursor, diff.viewed.clone())
}

#[test]
fn diff_viewed_advances_and_unmarks() {
    let mut a = commenting();
    a.on_key(press(KeyCode::Char(' ')));
    a.on_key(press(KeyCode::Char('v')));
    assert_eq!(view_state(&a), (6, vec![true, false]));
    assert_eq!(a.diff.as_ref().and_then(|d| d.anchor), None);
    // Nothing is left below the last file.
    a.on_key(press(KeyCode::Char('v')));
    assert_eq!(view_state(&a), (6, vec![true, true]));
    assert_eq!(a.diff.as_ref().map(|d| d.visible.len()), Some(2));
    // Taking a mark back stays on the file.
    type_text(&mut a, "kv");
    assert_eq!(view_state(&a), (0, vec![false, true]));
    // The files already viewed are passed over.
    a.on_key(press(KeyCode::Char('v')));
    assert_eq!(view_state(&a), (0, vec![true, true]));
}

#[test]
fn diff_viewed_needs_a_file() {
    let mut a = reviewing();
    a.on_key(press(KeyCode::Char('v')));
    assert_eq!(a.flash(), Some("there is no file here"));
}

#[test]
fn diff_viewed_survives_closing_the_diff() {
    let mut a = commenting();
    type_text(&mut a, "vq");
    assert_eq!(a.diff, None);
    a.on_server(diff_of(TWO_FILES));
    assert_eq!(view_state(&a), (0, vec![true, false]));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert!(a.viewed.is_empty());
}

#[test]
fn diff_viewed_clears_when_the_file_changes() {
    let mut a = commenting();
    a.on_key(press(KeyCode::Char('v')));

    // Another file changes, and this one's hunk only moves.
    let other = TWO_FILES.replace("+y", "+z").replace("-9 +10", "-12 +13");
    a.on_server(diff_of(&other));
    assert_eq!(view_state(&a), (6, vec![true, false]));

    a.on_server(diff_of(&TWO_FILES.replace("+two", "+2")));
    assert_eq!(view_state(&a).1, [false, false]);
    // It doesn't come back with the old changes.
    a.on_server(diff_of(TWO_FILES));
    assert_eq!(view_state(&a).1, [false, false]);
}

#[test]
fn diff_panel_click_jumps_to_the_file() {
    let mut a = commenting();
    let click = || mouse_at(MouseEventKind::Down(MouseButton::Left), 1, 1);
    let at = |a: &App| a.diff.as_ref().map(|d| (d.cursor, d.anchor));
    a.on_key(press(KeyCode::Char('j')));
    a.on_key(press(KeyCode::Char(' ')));
    a.on_mouse(click(), Some(Target::DiffFile(1)));
    assert_eq!(at(&a), Some((6, None)));
    a.on_mouse(click(), Some(Target::DiffFile(0)));
    assert_eq!(at(&a), Some((0, None)));
    // The wheel over the panel still scrolls the diff.
    a.on_mouse(wheel(MouseEventKind::ScrollDown), Some(Target::DiffFile(0)));
    assert_eq!(a.diff.as_ref().map(|d| d.offset), Some(3));
    assert_eq!(a.mode, Mode::Diff);
}

fn texts(a: &App) -> Vec<&str> {
    a.drafts
        .get(&PaneId(1))
        .map(|d| d.iter().map(|c| c.text.as_str()).collect())
        .unwrap_or_default()
}

/// The diff of [`TWO_FILES`], with the cursor on its first added line.
fn commenting() -> App {
    let mut a = with_worktree();
    command(&mut a, 'v');
    a.on_server(ServerMsg::Diff {
        pane: PaneId(1),
        text: TWO_FILES.into(),
        truncated: false,
    });
    type_text(&mut a, "jjj");
    a
}

#[test]
fn comment_is_added_edited_and_deleted() {
    let mut a = commenting();
    a.on_key(press(KeyCode::Char('c')));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Comment));
    type_text(&mut a, "why");
    assert!(a.on_paste("\r\nnot\x1b\nso".into()).is_empty());
    assert!(a.on_key(press(KeyCode::Enter)).is_empty());
    assert_eq!(a.mode, Mode::Diff);
    assert_eq!(a.diff.as_ref().map(|d| d.cursor), Some(3));
    assert_eq!(texts(&a), ["why not so"]);

    a.on_key(press(KeyCode::Char('c')));
    assert_eq!(a.input, "why not so");
    type_text(&mut a, "?");
    a.on_key(press(KeyCode::Enter));
    assert_eq!(texts(&a), ["why not so?"]);

    // A range ending on the same row adds a second one.
    type_text(&mut a, "k jc");
    assert_eq!(a.input, "");
    type_text(&mut a, "both");
    a.on_key(press(KeyCode::Enter));
    assert_eq!(texts(&a), ["why not so?", "both"]);
    assert_eq!(a.diff.as_ref().and_then(|d| d.anchor), None);

    a.on_key(press(KeyCode::Char('x')));
    assert_eq!(texts(&a), ["why not so?"]);

    // Closing the diff keeps the drafts; the pane going drops them.
    a.on_key(press(KeyCode::Char('q')));
    assert_eq!(texts(&a), ["why not so?"]);
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert!(a.drafts.is_empty());
}

#[test]
fn comment_prompt_can_be_left_without_saving() {
    let mut a = commenting();
    for end in [KeyCode::Esc, KeyCode::Enter] {
        a.on_key(press(KeyCode::Char('c')));
        if end == KeyCode::Esc {
            type_text(&mut a, "no");
        }
        a.on_key(press(end));
        assert_eq!(a.mode, Mode::Diff);
        assert!(texts(&a).is_empty());
    }
    a.on_key(press(KeyCode::Char('c')));
    a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.diff, None);
}

#[test]
fn comment_needs_a_file() {
    let mut a = reviewing();
    for c in ['c', 'x'] {
        a.toasts = Toasts::default();
        a.on_key(press(KeyCode::Char(c)));
        assert_eq!(a.mode, Mode::Diff, "{c}");
        assert_eq!(a.flash(), Some("there is no file here to comment on"));
    }
}

#[test]
fn diff_tokens_follow_the_highlight_flag() {
    let patch = "diff --git a/a.rs b/a.rs\n@@ -0,0 +1 @@\n+let a = 1;";
    for on in [true, false] {
        let mut a = with_worktree();
        a.diff_highlight = on;
        a.on_server(diff_of(patch));
        let tokens = &a.diff.as_ref().unwrap().tokens;
        assert_eq!(tokens.iter().any(|row| !row.is_empty()), on);
        assert_eq!(tokens.is_empty(), !on);
    }
}

#[test]
fn diff_refresh_keeps_the_cursor_and_moves_comments() {
    let mut a = commenting();
    a.on_key(press(KeyCode::Char('c')));
    type_text(&mut a, "why");
    a.on_key(press(KeyCode::Enter));
    type_text(&mut a, " ");
    assert_eq!(
        a.on_key(press(KeyCode::Char('R'))),
        vec![Action::Send(ClientMsg::Diff { pane: PaneId(1) })]
    );

    a.on_server(diff_of(
        "diff --git a/a b/a\n@@ -1 +1,3 @@\n one\n+zero\n+two\n",
    ));
    let at = |a: &App| a.diff.as_ref().map(|d| (d.cursor, d.anchor));
    assert_eq!(at(&a), Some((3, None)));
    assert_eq!(a.drafts[&PaneId(1)][0].rows, (4, 4));

    // The cursor stays inside a diff that got shorter.
    a.on_server(diff_of("diff --git a/a b/a\n"));
    assert_eq!(at(&a), Some((0, None)));
    assert!(a.drafts[&PaneId(1)][0].outdated);

    // A reply that comes while typing is dropped.
    a.on_key(press(KeyCode::Char('c')));
    a.on_server(diff_of(TWO_FILES));
    assert_eq!(a.mode, Mode::Prompt(PromptFor::Comment));
    assert_eq!(a.diff.as_ref().map(|d| d.lines.len()), Some(1));

    // Reopening the diff finds the code again.
    a.on_key(press(KeyCode::Esc));
    a.on_key(press(KeyCode::Char('q')));
    a.on_server(diff_of(TWO_FILES));
    assert_eq!(a.drafts[&PaneId(1)][0].rows, (3, 3));
    assert!(!a.drafts[&PaneId(1)][0].outdated);
}

/// [`commenting`] with one comment, on an agent that takes pasted text.
fn with_review(command: &str) -> App {
    let mut a = commenting();
    a.panes[0].info.command = vec![command.into()];
    a.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 0,
        size: Size { rows: 3, cols: 40 },
        data: b"\x1b[?2004h".to_vec(),
    });
    a.on_key(press(KeyCode::Char('c')));
    type_text(&mut a, "why");
    a.on_key(press(KeyCode::Enter));
    a
}

fn pasted(actions: &[Action]) -> &str {
    match actions {
        [Action::Send(ClientMsg::Input { pane, data })] if *pane == PaneId(1) => {
            std::str::from_utf8(data).unwrap()
        }
        other => panic!("not one input: {other:?}"),
    }
}

fn enter() -> Action {
    Action::Send(ClientMsg::Input {
        pane: PaneId(1),
        data: b"\r".to_vec(),
    })
}

fn permission_prompt(a: &mut App) {
    let mut info = a.panes[0].info.clone();
    info.state = AgentState::Waiting;
    info.activity = Some(octo_protocol::Activity {
        kind: ActivityKind::Permission,
        text: "run rm".into(),
    });
    a.on_server(ServerMsg::PaneUpdated(info));
}

#[test]
fn send_review_pastes_then_presses_enter() {
    let mut a = with_review("/usr/bin/claude");
    let actions = a.on_key(press(KeyCode::Char('s')));
    assert_eq!(
        pasted(&actions),
        "\x1b[200~Review comments on your changes:\n\na:2\n> +two\nwhy\x1b[201~"
    );
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.diff, None);
    assert!(a.drafts.is_empty());

    a.tick();
    assert!(a.take_actions().is_empty());
    std::thread::sleep(ENTER_DELAY);
    a.tick();
    assert_eq!(a.take_actions(), vec![enter()]);
    a.tick();
    assert!(a.take_actions().is_empty());
}

#[test]
fn send_review_holds_the_enter_back_from_a_prompt() {
    let mut a = with_review("claude");
    a.on_key(press(KeyCode::Char('s')));
    permission_prompt(&mut a);
    std::thread::sleep(ENTER_DELAY);
    a.tick();
    assert!(!a.take_actions().contains(&enter()));
    assert_eq!(
        a.flash(),
        Some("review not submitted: the agent is asking for permission")
    );
}

#[test]
fn send_review_to_a_shell_leaves_the_enter_to_the_user() {
    let mut a = with_review("/bin/zsh");
    assert_eq!(a.on_key(press(KeyCode::Char('s'))).len(), 1);
    assert_eq!(a.flash(), Some("review pasted, press Enter to send"));
    assert!(a.pending_enter.is_empty());
}

#[test]
fn send_review_refusals_keep_the_comments() {
    let refused = |mut a: App, why: &str| {
        let drafts = a.drafts.clone();
        assert!(a.on_key(press(KeyCode::Char('s'))).is_empty(), "{why}");
        assert_eq!(a.flash(), Some(why));
        assert_eq!(a.mode, Mode::Diff, "{why}");
        assert_eq!(a.drafts, drafts);
    };

    refused(commenting(), "no comments to send");

    let mut exited = with_review("claude");
    exited.panes[0].info.state = AgentState::Exited { code: Some(0) };
    refused(exited, "can't send: the agent has exited");

    let mut asking = with_review("claude");
    permission_prompt(&mut asking);
    refused(asking, "can't send: the agent is asking for permission");

    let mut plain = with_review("claude");
    plain.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 0,
        size: Size { rows: 3, cols: 40 },
        data: Vec::new(),
    });
    refused(plain, "can't send: the program doesn't accept pasted text");
}

#[test]
fn diff_for_an_unfocused_pane_is_ignored() {
    let mut a = with_worktree();
    a.on_server(diff_reply(2));
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.diff, None);
}

#[test]
fn merge_and_discard_need_a_y() {
    let pane = PaneId(1);
    for (c, msg) in [
        ('m', ClientMsg::Merge { pane }),
        ('X', ClientMsg::Discard { pane }),
    ] {
        let mut a = with_worktree();
        assert!(command(&mut a, c).is_empty());
        assert!(matches!(a.mode, Mode::Confirm(_)));
        assert!(a.on_key(press(KeyCode::Enter)).is_empty());
        assert_eq!(a.mode, Mode::Normal);

        command(&mut a, c);
        assert_eq!(a.on_key(press(KeyCode::Char('y'))), vec![Action::Send(msg)]);
        assert_eq!(a.mode, Mode::Normal);
    }
}

#[test]
fn merge_can_be_confirmed_from_the_diff_view() {
    let mut a = reviewing();
    a.on_key(press(KeyCode::Char('m')));
    assert_eq!(a.mode, Mode::Confirm(Pending::Merge(PaneId(1))));
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        vec![Action::Send(ClientMsg::Merge { pane: PaneId(1) })]
    );
    assert_eq!(a.diff, None);
}

fn conflicted(command: &str) -> App {
    let mut a = with_worktree();
    a.panes[0].info.command = vec![command.into()];
    a.on_server(ServerMsg::Snapshot {
        pane: PaneId(1),
        seq: 0,
        size: Size { rows: 3, cols: 40 },
        data: b"\x1b[?2004h".to_vec(),
    });
    a
}

fn update_conflict() -> ServerMsg {
    ServerMsg::UpdateConflict {
        pane: PaneId(1),
        files: vec!["a.rs".into()],
    }
}

#[test]
fn update_is_sent_without_asking() {
    let mut a = with_worktree();
    assert_eq!(
        command(&mut a, 'u'),
        vec![Action::Send(ClientMsg::Update { pane: PaneId(1) })]
    );
    assert_eq!(a.mode, Mode::Normal);
}

#[test]
fn update_conflict_is_handed_to_the_agent_after_a_y() {
    let mut a = conflicted("claude");
    a.on_server(update_conflict());
    assert_eq!(a.mode, Mode::Confirm(Pending::Resolve(PaneId(1))));
    a.on_key(press(KeyCode::Esc));

    // `u` offers it again.
    assert!(command(&mut a, 'u').is_empty());
    let actions = a.on_key(press(KeyCode::Char('y')));
    assert!(pasted(&actions).contains("- a.rs"));
    std::thread::sleep(ENTER_DELAY);
    a.tick();
    assert_eq!(a.take_actions(), vec![enter()]);
}

#[test]
fn merge_conflict_offers_an_update() {
    let mut a = conflicted("claude");
    a.on_server(ServerMsg::MergeConflict {
        pane: PaneId(1),
        files: vec!["a.rs".into()],
    });
    assert_eq!(a.mode, Mode::Confirm(Pending::Update(PaneId(1))));
    assert_eq!(
        a.on_key(press(KeyCode::Char('y'))),
        vec![Action::Send(ClientMsg::Update { pane: PaneId(1) })]
    );
}

#[test]
fn conflicts_are_only_named_for_a_shell_or_a_busy_screen() {
    let mut shell = conflicted("/bin/zsh");
    shell.on_server(update_conflict());
    assert_eq!(shell.mode, Mode::Normal);
    assert_eq!(shell.flash(), Some("update conflict in a.rs"));
    assert!(command(&mut shell, 'u').is_empty());
    assert_eq!(shell.mode, Mode::Normal);

    let mut away = conflicted("claude");
    away.on_server(ServerMsg::MergeConflict {
        pane: PaneId(2),
        files: vec!["b.rs".into()],
    });
    assert_eq!(away.mode, Mode::Normal);
    assert_eq!(away.flash(), Some("merge conflict in b.rs"));
}

#[test]
fn review_commands_need_a_worktree() {
    for c in ['v', 'm', 'X', 'u'] {
        let mut a = with_worktree();
        command(&mut a, 'n');
        assert!(command(&mut a, c).is_empty(), "{c}");
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.flash(), Some("this agent has no worktree"));
    }
}

#[test]
fn removing_the_reviewed_pane_returns_to_normal() {
    let mut confirming = with_worktree();
    command(&mut confirming, 'X');
    for mut a in [reviewing(), confirming] {
        let mode = a.mode;
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(2) });
        assert_eq!(a.mode, mode);
        a.on_server(ServerMsg::PaneRemoved { pane: PaneId(1) });
        assert_eq!(a.mode, Mode::Normal);
        assert_eq!(a.diff, None);
    }
}

#[test]
fn focusing_a_spawned_pane_closes_the_diff() {
    let mut a = reviewing();
    a.on_server(ServerMsg::Spawned { pane: PaneId(2) });
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(a.diff, None);
}

use super::*;
use crate::engine::input::check_keys;
use crate::engine::input::menu_keys;
use crate::prompt;
use octo_protocol::{AgentState, HookEvent};

#[test]
fn input_reaches_the_process_and_snapshot_shows_it() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine
        .spawn(sh("read line; echo got:$line; sleep 5"))
        .unwrap();
    engine.write(id, b"abc\r".to_vec()).unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        if let EngineEvent::Output { data, .. } = ev {
            text.push_str(&String::from_utf8_lossy(data));
        }
        text.contains("got:abc")
    });
    let snap = engine.snapshot(id).unwrap();
    assert!(String::from_utf8_lossy(&snap.data).contains("got:abc"));
    assert!(snap.seq > 0);
    engine.close(id).unwrap();
    assert!(engine.panes().is_empty());
}

/// An agent that takes bracketed paste and prints what it receives.
fn prompt_reader(engine: &Engine) -> (PaneId, broadcast::Receiver<EngineEvent>) {
    let mut rx = engine.subscribe();
    let id = engine
        .spawn(sh("stty -echo; printf '\\033[?2004hready'; cat -v"))
        .unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        text.push_str(&output_text(std::slice::from_ref(ev), id));
        text.contains("ready")
    });
    (id, rx)
}

/// Submits the pasted prompt and waits for the program to read the line.
fn submit(engine: &Engine, id: PaneId, rx: &mut broadcast::Receiver<EngineEvent>, text: &str) {
    engine.tick(Instant::now() + Duration::from_secs(1));
    let want = format!("{text}^[[201~\r\n");
    let mut out = String::new();
    wait_for(rx, |ev| {
        out.push_str(&output_text(std::slice::from_ref(ev), id));
        out.contains(&want)
    });
}

#[test]
fn queued_prompts_are_delivered_one_per_turn() {
    let engine = Engine::new(EngineConfig::default());
    let (id, mut rx) = prompt_reader(&engine);
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    engine.queue(id, "one".into()).unwrap();
    engine.queue(id, "two".into()).unwrap();
    engine.tick(Instant::now());
    assert_eq!(queued(&engine), ["one", "two"]);

    let done = act(ActivityKind::TurnDone, "Turn finished");
    engine.hook(id, HookEvent::Waiting, None, done).unwrap();
    assert_eq!(queued(&engine), ["two"]);
    submit(&engine, id, &mut rx, "one");
    engine.tick(Instant::now() + Duration::from_secs(2));
    assert_eq!(queued(&engine), ["two"]);

    engine.hook(id, HookEvent::Working, None, None).unwrap();
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    assert!(queued(&engine).is_empty());
    submit(&engine, id, &mut rx, "two");
    engine.shutdown();
}

#[test]
fn only_a_finished_turn_is_settled_by_looking_at_it() {
    let engine = Engine::new(EngineConfig::default());
    let (id, _rx) = prompt_reader(&engine);
    let info = || engine.panes().into_iter().find(|p| p.id == id).unwrap();
    let hook = |event, activity| engine.hook(id, event, None, activity).unwrap();
    for kind in [ActivityKind::Permission, ActivityKind::Question] {
        hook(HookEvent::Waiting, act(kind, "?"));
        engine.pointer(id, b"\x1b[<35;1;1M".to_vec()).unwrap();
        engine.seen(id).unwrap();
        // Nor does the reminder hide what it asks.
        hook(HookEvent::Reminder, act(ActivityKind::TurnDone, "idle"));
        assert_eq!(info().state, AgentState::Waiting);
        assert_eq!(info().activity, act(kind, "?"));
    }

    hook(HookEvent::Waiting, act(ActivityKind::TurnDone, "done"));
    engine.pointer(id, b"\x1b[<35;1;1M".to_vec()).unwrap();
    assert_eq!(info().state, AgentState::Waiting);
    engine.seen(id).unwrap();
    assert_eq!(info().state, AgentState::Idle);
    hook(HookEvent::Reminder, act(ActivityKind::TurnDone, "idle"));
    assert_eq!(info().state, AgentState::Idle);
    assert_eq!(info().activity, None);
    engine.shutdown();
}

#[test]
fn queue_to_an_idle_agent_is_sent_at_once() {
    let engine = Engine::new(EngineConfig::default());
    let (id, mut rx) = prompt_reader(&engine);
    engine.hook(id, HookEvent::Idle, None, None).unwrap();
    engine.queue(id, "go".into()).unwrap();
    assert!(queued(&engine).is_empty());
    submit(&engine, id, &mut rx, "go");
    engine.shutdown();
}

#[test]
fn queue_is_held_at_a_permission_prompt_even_after_a_key() {
    let engine = Engine::new(EngineConfig::default());
    let (id, _rx) = prompt_reader(&engine);
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    engine.queue(id, "later".into()).unwrap();
    let perm = act(ActivityKind::Permission, "needs permission");
    engine.hook(id, HookEvent::Waiting, None, perm).unwrap();
    assert_eq!(queued(&engine), ["later"]);
    // Moving in the dialog makes the agent look idle.
    engine.write(id, b"\x1b[B".to_vec()).unwrap();
    engine.tick(Instant::now());
    assert_eq!(queued(&engine), ["later"]);

    engine.hook(id, HookEvent::Working, None, None).unwrap();
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    assert!(queued(&engine).is_empty());
    engine.shutdown();
}

#[test]
fn answer_prompt_only_answers_the_prompt_it_was_shown() {
    let engine = Engine::new(EngineConfig::default());
    let (id, mut rx) = prompt_reader(&engine);
    let since = || engine.panes()[0].state_since;
    let refused = |since, key| engine.answer_prompt(id, since, key).unwrap_err();

    let done = act(ActivityKind::TurnDone, "Turn finished");
    engine.hook(id, HookEvent::Waiting, None, done).unwrap();
    assert!(matches!(refused(since(), b'1'), CoreError::Queue(_)));

    engine.hook(id, HookEvent::Working, None, None).unwrap();
    let perm = act(ActivityKind::Permission, "needs permission");
    engine.hook(id, HookEvent::Waiting, None, perm).unwrap();
    assert!(matches!(refused(since() - 1, b'1'), CoreError::Stale));
    assert!(matches!(refused(since(), b'y'), CoreError::Queue(_)));
    assert_eq!(engine.panes()[0].state, AgentState::Waiting);

    let shown = since();
    engine.answer_prompt(id, shown, b'2').unwrap();
    // A second tap must not type into whatever came next.
    std::thread::sleep(Duration::from_millis(5));
    assert!(engine.answer_prompt(id, shown, b'2').is_err());
    engine.write(id, b"\r".to_vec()).unwrap();
    let mut out = String::new();
    wait_for(&mut rx, |ev| {
        out.push_str(&output_text(std::slice::from_ref(ev), id));
        out.contains("2\r\n")
    });
    assert!(!out.contains("22"));
    engine.shutdown();
}

#[test]
fn interrupt_only_stops_a_working_agent() {
    let engine = Engine::new(EngineConfig::default());
    let (id, mut rx) = prompt_reader(&engine);
    let since = || engine.panes()[0].state_since;
    let refused = |since| engine.interrupt(id, since).unwrap_err();

    engine.hook(id, HookEvent::Idle, None, None).unwrap();
    assert!(matches!(refused(since()), CoreError::Queue(_)));

    engine.hook(id, HookEvent::Working, None, None).unwrap();
    let perm = act(ActivityKind::Permission, "needs permission");
    engine.hook(id, HookEvent::Waiting, None, perm).unwrap();
    assert!(matches!(refused(since()), CoreError::Queue(_)));

    engine.hook(id, HookEvent::Working, None, None).unwrap();
    assert!(matches!(refused(since() - 1), CoreError::Stale));
    engine.interrupt(id, since()).unwrap();
    engine.write(id, b"\r".to_vec()).unwrap();
    let mut out = String::new();
    wait_for(&mut rx, |ev| {
        out.push_str(&output_text(std::slice::from_ref(ev), id));
        out.contains("^[\r\n")
    });
    // None of the refused calls typed anything.
    assert_eq!(out.matches("^[").count(), 1);
    engine.shutdown();
}

#[test]
fn interrupt_refuses_a_shell() {
    let engine = Engine::new(EngineConfig::default());
    let id = engine.spawn(SpawnRequest::profile("shell")).unwrap();
    let since = engine.panes()[0].state_since;
    assert!(matches!(
        engine.interrupt(id, since),
        Err(CoreError::Queue("a shell has no turns"))
    ));
    engine.shutdown();
}

/// An agent that shows a menu of `count` options and prints what it receives.
fn menu_reader(engine: &Engine, count: u8) -> (PaneId, broadcast::Receiver<EngineEvent>) {
    let rows: String = (1..=count)
        .map(|n| format!("{} {n}. Option {n}\\n", if n == 1 { '>' } else { ' ' }))
        .collect();
    let mut rx = engine.subscribe();
    let script = format!("stty -echo; printf '{rows}\\nEsc to cancel ready'; cat -v");
    let id = engine.spawn(sh(&script)).unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        text.push_str(&output_text(std::slice::from_ref(ev), id));
        text.contains("ready")
    });
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    (id, rx)
}

#[test]
fn choose_sends_the_digit_of_the_option() {
    let engine = Engine::new(EngineConfig::default());
    let (id, mut rx) = menu_reader(&engine, 3);
    let menu = engine.menu(id).unwrap();
    assert_eq!(menu.options.len(), 3);
    engine.choose(id, &menu.id, Some(2)).unwrap();
    engine.write(id, b"\r".to_vec()).unwrap();
    let mut out = String::new();
    wait_for(&mut rx, |ev| {
        out.push_str(&output_text(std::slice::from_ref(ev), id));
        out.contains("2\r\n")
    });
    engine.shutdown();
}

#[test]
fn choose_answers_the_next_question_of_the_same_prompt() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine
        .spawn(sh("stty -icanon -echo; \
                 printf '> 1. SQLite\\n  2. Postgres\\n\\nEsc to cancel'; \
                 dd bs=1 count=1 2>/dev/null; sleep 0.5; \
                 printf '\\033[2J\\033[H> 1. Plain\\n  2. JSON\\n\\nEsc to cancel second'; \
                 sleep 30"))
        .unwrap();
    let mut text = String::new();
    let mut until = |rx: &mut broadcast::Receiver<EngineEvent>, needle: &str| {
        wait_for(rx, |ev| {
            text.push_str(&output_text(std::slice::from_ref(ev), id));
            text.contains(needle)
        });
    };
    until(&mut rx, "cancel");
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let first = engine.menu(id).unwrap();
    engine.choose(id, &first.id, Some(1)).unwrap();
    // Still on screen until the agent redraws: a second tap is refused.
    assert!(matches!(
        engine.choose(id, &first.id, Some(1)),
        Err(CoreError::Stale)
    ));

    // No hook fires between the questions, so the pane stays idle.
    until(&mut rx, "second");
    assert_eq!(engine.panes()[0].state, AgentState::Idle);
    let second = engine.menu(id).unwrap();
    assert_eq!(second.options[0].label, "Plain");
    engine.choose(id, &second.id, Some(2)).unwrap();
    engine.shutdown();
}

#[test]
fn choose_moves_the_cursor_of_a_menu_without_numbers() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine
        .spawn(sh("stty -echo; \
                 printf 'Trust?\\n\\n   No\\n \\342\\235\\257 Maybe\\n   Yes\\n\\nEnter to confirm'; \
                 cat -v"))
        .unwrap();
    let mut out = String::new();
    let mut until = |rx: &mut broadcast::Receiver<EngineEvent>, needle: &str| {
        wait_for(rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains(needle)
        });
    };
    until(&mut rx, "confirm");
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let menu = engine.menu(id).unwrap();
    assert_eq!((menu.selected, menu.numbered), (1, false));
    engine.choose(id, &menu.id, Some(3)).unwrap();
    until(&mut rx, "^[[B\r\n");
    assert_eq!(
        menu_keys(&menu, 0).unwrap(),
        b"\x1b[A\r",
        "up to an option above the cursor"
    );
    assert_eq!(menu_keys(&menu, 1).unwrap(), b"\r", "Enter on the cursor");
    engine.shutdown();
}

#[test]
fn check_keys_tick_with_space_between_arrows_then_confirm() {
    let screen = "  1. [x] One\n❯ 2. [ ] Two\n  3. [ ] Three\n  4. [ ] Type something else\n     Submit\n\nesc to cancel\n";
    let menu = prompt::menu(screen).unwrap();
    let (up, down) = ("\x1b[A", "\x1b[B");
    let keys = |picks: &[usize]| String::from_utf8(check_keys(&menu, picks).unwrap()).unwrap();
    // Untick One, tick Three: never two characters in a row.
    assert_eq!(keys(&[2]), format!("{up} {down}{down} {down}{down}\r"));
    // Already as wanted: only go to Submit.
    assert_eq!(keys(&[0]), format!("{down}{down}{down}\r"));
    assert_eq!(keys(&[0, 1]), format!(" {down}{down}{down}\r"));
    assert!(matches!(
        check_keys(&menu, &[3]),
        Err(CoreError::Queue("that option needs typing at the computer"))
    ));
    let plain = prompt::menu("❯ 1. One\n  2. Two\n").unwrap();
    assert!(check_keys(&plain, &[0]).is_err());
}

#[test]
fn check_sends_the_keys_and_choose_refuses_checkboxes() {
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();
    let id = engine
        .spawn(sh("stty -echo; \
                 printf '\\342\\235\\257 1. [ ] One\\n  2. [ ] Two\\n     Submit\\n\\nesc to cancel'; \
                 cat -v"))
        .unwrap();
    let mut out = String::new();
    let mut until = |rx: &mut broadcast::Receiver<EngineEvent>, needle: &str| {
        wait_for(rx, |ev| {
            out.push_str(&output_text(std::slice::from_ref(ev), id));
            out.contains(needle)
        });
    };
    until(&mut rx, "cancel");
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let menu = engine.menu(id).unwrap();
    assert!(matches!(
        engine.choose(id, &menu.id, Some(2)),
        Err(CoreError::Queue(_))
    ));
    assert!(matches!(
        engine.check(id, &menu.id, &[7]),
        Err(CoreError::Queue("no such option"))
    ));
    engine.check(id, &menu.id, &[2]).unwrap();
    until(&mut rx, "^[[B ^[[B\r\n");
    engine.shutdown();
}

#[test]
fn choose_cancels_with_escape() {
    let engine = Engine::new(EngineConfig::default());
    let (id, mut rx) = menu_reader(&engine, 3);
    let menu = engine.menu(id).unwrap();
    engine.choose(id, &menu.id, None).unwrap();
    engine.write(id, b"\r".to_vec()).unwrap();
    let mut out = String::new();
    wait_for(&mut rx, |ev| {
        out.push_str(&output_text(std::slice::from_ref(ev), id));
        out.contains("^[\r\n")
    });
    engine.shutdown();
}

#[test]
fn choose_sends_nothing_for_another_menu_or_a_bad_option() {
    let engine = Engine::new(EngineConfig::default());
    let (id, mut rx) = menu_reader(&engine, 10);
    let menu = engine.menu(id).unwrap();
    let refused = |menu: &str, n| engine.choose(id, menu, Some(n)).unwrap_err();
    assert!(matches!(refused("0000000000000000", 1), CoreError::Stale));
    assert!(matches!(
        refused(&menu.id, 11),
        CoreError::Queue("no such option")
    ));
    assert!(matches!(
        refused(&menu.id, 10),
        CoreError::Queue("option out of reach")
    ));
    engine.write(id, b"end\r".to_vec()).unwrap();
    let mut out = String::new();
    wait_for(&mut rx, |ev| {
        out.push_str(&output_text(std::slice::from_ref(ev), id));
        out.contains("end\r\n")
    });
    assert!(!out.contains("1end") && !out.contains("0end"));
    engine.shutdown();
}

#[test]
fn choose_in_wait_refuses_the_same_menu_in_a_later_wait() {
    let engine = Engine::new(EngineConfig::default());
    let (id, _rx) = menu_reader(&engine, 3);
    let menu = engine.menu(id).unwrap();
    let first = engine.panes()[0].state_since;

    std::thread::sleep(Duration::from_millis(5));
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    let second = engine.panes()[0].state_since;
    assert_ne!(first, second);
    assert_eq!(engine.menu(id).unwrap().id, menu.id);

    assert!(matches!(
        engine.choose_in_wait(id, first, &menu.id, 1),
        Err(CoreError::Stale)
    ));
    engine.choose_in_wait(id, second, &menu.id, 1).unwrap();
    engine.shutdown();
}

#[test]
fn choose_finds_no_menu_on_a_busy_pane() {
    let engine = Engine::new(EngineConfig::default());
    let (id, _rx) = menu_reader(&engine, 3);
    let menu = engine.menu(id).unwrap();
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    assert_eq!(engine.menu(id), None);
    assert!(matches!(
        engine.choose(id, &menu.id, Some(1)),
        Err(CoreError::Stale)
    ));
    engine.shutdown();
}

#[test]
fn codex_works_again_after_its_first_turn_and_takes_one_prompt_per_turn() {
    // Takes a while to answer, so the output isn't taken for echo.
    let script = "stty -echo; printf '\\033[?2004hready'; \
                      while read -r line; do sleep 0.6; printf busy; done";
    let mut codex = profile::resolve(&profile::builtin(), "codex").unwrap();
    codex.command = vec!["sh".into(), "-c".into(), script.into()];
    let engine = Engine::new(EngineConfig {
        profiles: vec![codex],
        ..EngineConfig::default()
    });
    let mut rx = engine.subscribe();
    let id = engine.spawn(SpawnRequest::profile("codex")).unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        text.push_str(&output_text(std::slice::from_ref(ev), id));
        text.contains("ready")
    });
    let state = || engine.panes()[0].state;
    let wait_until_working = || {
        let deadline = Instant::now() + Duration::from_secs(5);
        while state() != AgentState::Working {
            assert!(Instant::now() < deadline, "never working");
            std::thread::sleep(Duration::from_millis(20));
            engine.tick(Instant::now());
        }
    };

    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    engine.queue(id, "one".into()).unwrap();
    engine.queue(id, "two".into()).unwrap();
    assert_eq!(queued(&engine), ["two"]);
    // Sends the Enter; the next prompt must wait for this turn.
    engine.tick(Instant::now() + Duration::from_secs(1));
    assert_eq!(state(), AgentState::Idle);
    assert_eq!(queued(&engine), ["two"]);

    wait_until_working();
    assert_eq!(queued(&engine), ["two"]);
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    assert!(queued(&engine).is_empty());
    engine.shutdown();
}

#[test]
fn codex_queue_waits_out_an_approval_dialog() {
    // Waits before printing, so the output isn't taken for echo.
    let script = concat!(
        "stty -echo; printf '\\033[?2004hready'; ",
        "read -r go; sleep 0.6; printf '\\033[2J\\033[H'; cat '",
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/codex/exec.txt'; ",
        "read -r answer; sleep 0.6; printf '\\033[2J\\033[Hdone'; sleep 30",
    );
    let mut codex = profile::resolve(&profile::builtin(), "codex").unwrap();
    codex.command = vec!["sh".into(), "-c".into(), script.into()];
    let engine = Engine::new(EngineConfig {
        profiles: vec![codex],
        ..EngineConfig::default()
    });
    let mut rx = engine.subscribe();
    let id = engine.spawn(SpawnRequest::profile("codex")).unwrap();
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        text.push_str(&output_text(std::slice::from_ref(ev), id));
        text.contains("ready")
    });
    let info = || engine.panes()[0].clone();
    let wait_until = |what: &str, done: &dyn Fn() -> bool| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !done() {
            assert!(Instant::now() < deadline, "never {what}");
            std::thread::sleep(Duration::from_millis(20));
            engine.tick(Instant::now());
        }
    };
    let permission = || {
        info()
            .activity
            .is_some_and(|a| a.kind == ActivityKind::Permission)
    };

    engine.write(id, b"go\r".to_vec()).unwrap();
    wait_until("asking", &|| {
        permission() && info().state == AgentState::Waiting
    });
    engine.queue(id, "one".into()).unwrap();
    engine.queue(id, "two".into()).unwrap();
    engine.tick(Instant::now());
    assert_eq!(queued(&engine), ["one", "two"]);
    engine.hook(id, HookEvent::Waiting, None, None).unwrap();
    assert!(permission());
    assert_eq!(queued(&engine), ["one", "two"]);

    engine.write(id, b"y\r".to_vec()).unwrap();
    wait_until("delivering", &|| queued(&engine) == ["two"]);
    assert_eq!(info().activity, None);
    engine.shutdown();
}

#[test]
fn queue_is_refused_cleared_and_dropped_on_exit() {
    let engine = Engine::new(EngineConfig::default());
    let shell = engine.spawn(SpawnRequest::profile("shell")).unwrap();
    assert!(matches!(
        engine.queue(shell, "x".into()),
        Err(CoreError::Queue(_))
    ));
    engine.close(shell).unwrap();

    let mut rx = engine.subscribe();
    let id = engine.spawn(sh("sleep 0.3")).unwrap();
    engine.hook(id, HookEvent::Working, None, None).unwrap();
    assert!(engine.queue(id, " ".into()).is_err());
    engine.queue(id, "x".into()).unwrap();
    engine.clear_queue(id).unwrap();
    assert!(queued(&engine).is_empty());
    engine.queue(id, "y".into()).unwrap();
    wait_for(&mut rx, |ev| {
        matches!(ev, EngineEvent::PaneUpdated(i)
            if matches!(i.state, AgentState::Exited { .. }) && i.queued.is_empty())
    });
    assert!(engine.queue(id, "z".into()).is_err());
    engine.shutdown();
}

#[test]
fn worktree_pane_runs_in_its_own_checkout_and_is_removed_on_close() -> TestResult {
    let repo = crate::worktree::tests::repo()?;
    let engine = Engine::new(EngineConfig::default());
    let mut rx = engine.subscribe();

    let id = engine.spawn(in_worktree(repo.path(), "pwd; sleep 5"))?;

    let info = engine.panes().remove(0);
    assert_eq!(info.branch.as_deref(), Some("octo/test"));
    let cwd = PathBuf::from(info.cwd.ok_or("no cwd")?);
    assert!(cwd.ends_with(".octo/worktrees/test"));
    let mut text = String::new();
    wait_for(&mut rx, |ev| {
        if let EngineEvent::Output { data, .. } = ev {
            text.push_str(&String::from_utf8_lossy(data));
        }
        text.contains(".octo/worktrees/test")
    });

    assert_eq!(engine.close(id)?, None);
    assert!(!cwd.exists());
    Ok(())
}

//! The status line. Reads [`App`]; never mutates it.

use octo_protocol::AgentState;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;

use crate::app::{App, Mode, PromptFor};
use crate::review::Comment;
use crate::search::Search;
use crate::view::{
    confirm_keys, confirm_text, hints, overview_grid, printable, reply_keys, state_glyph, truncate,
    truncate_start, width,
};

/// The badge naming the mode. Its color says how much to care.
fn mode_badge(app: &App) -> (String, Style) {
    let theme = app.theme();
    let filled = |bg: Color| Style::default().bg(bg).fg(theme.on_accent).bold();
    let typing = filled(theme.accent);
    let (label, style) = match app.mode {
        Mode::Normal => (
            "NORMAL",
            Style::default()
                .bg(theme.surface_focused)
                .fg(theme.text)
                .bold(),
        ),
        Mode::Prefix => ("PREFIX", typing),
        Mode::Spawn => ("NEW", typing),
        Mode::SplitPick { .. } => ("SPLIT", typing),
        Mode::Overview { .. } if app.reply.is_some() => ("REPLY", typing),
        Mode::Overview { .. } => ("OVERVIEW", typing),
        Mode::Navigator { .. } => ("GO TO", typing),
        Mode::Prompt(PromptFor::Rename(_) | PromptFor::RenamePane(_)) => ("RENAME", typing),
        Mode::Prompt(PromptFor::Comment) => ("COMMENT", typing),
        Mode::Prompt(PromptFor::PullRequest(_)) => ("PR TITLE", typing),
        Mode::Menu { .. } => ("MENU", typing),
        Mode::ThemePick { .. } => ("THEME", typing),
        Mode::PrPreview => ("PR FOLLOW-UP", typing),
        Mode::Palette { .. } => ("COMMANDS", typing),
        Mode::Confirm(_) => ("CONFIRM", filled(theme.error)),
        Mode::Scroll if app.search.as_ref().is_some_and(|s| s.typing) => {
            ("SEARCH", filled(theme.warn))
        }
        Mode::Scroll => {
            let (offset, len) = app.focused_entry().map_or((0, 0), |e| {
                (e.mirror.scroll_offset(), e.mirror.scrollback_len())
            });
            let count = match app.search.as_ref().and_then(|s| s.count) {
                Some((0, _)) => " · no matches".to_owned(),
                Some((n, total)) => format!(" · {n}/{total}"),
                None => String::new(),
            };
            let badge = format!(" SCROLL +{offset}/{len}{count} ");
            return (badge, filled(theme.warn));
        }
        Mode::Diff => {
            let diff = app.diff.as_ref();
            let drafts = diff
                .and_then(|d| app.drafts.get(&d.pane))
                .map_or(0, Vec::len);
            let mut badge = " DIFF".to_owned();
            if diff.is_some_and(|d| d.truncated) {
                badge.push_str(" (truncated)");
            }
            let viewed = diff.map_or(0, |d| d.viewed.iter().filter(|&&v| v).count());
            if let Some(d) = diff.filter(|_| viewed > 0) {
                badge.push_str(&format!(" · {viewed}/{} viewed", d.viewed.len()));
            }
            match drafts {
                0 => {}
                1 => badge.push_str(" · 1 comment"),
                n => badge.push_str(&format!(" · {n} comments")),
            }
            badge.push(' ');
            return (badge, filled(theme.warn));
        }
    };
    (format!(" {label} "), style)
}

/// What follows the badge in Normal mode: the workspace, unless the bar shows
/// it, and the branch of the focused agent.
fn context(app: &App, room: usize) -> Vec<Span<'static>> {
    let theme = app.theme();
    let mut spans = Vec::new();
    let workspace = app.workspaces.iter().find(|w| w.id == app.current);
    if let Some(ws) = workspace.filter(|_| !app.show_bar()) {
        spans.push(Span::raw(ws.name.clone()));
    }
    let branch = app.focused_entry().and_then(|e| e.info.branch.as_deref());
    if let Some(branch) = branch {
        if !spans.is_empty() {
            spans.push(Span::raw("  "));
        }
        let used: usize = spans.iter().map(Span::width).sum();
        // Cut from the front: the end tells branches apart.
        let branch = truncate_start(branch, room.saturating_sub(used + width("⎇ ")));
        spans.push(Span::raw(format!("⎇ {branch}")).fg(theme.muted));
    }
    spans
}

/// The text being typed, and for a pull request's title what accepting does.
fn prompt(app: &App, what: PromptFor, room: usize) -> Vec<Span<'static>> {
    const NOTE: &str = "  commits and pushes everything";
    /// Below this the input takes the note's place.
    const MIN_INPUT: usize = 10;
    let theme = app.theme();
    // The cursor takes a column.
    let mut room = room.saturating_sub(1);
    let note = matches!(what, PromptFor::PullRequest(_)) && room >= MIN_INPUT + width(NOTE);
    if note {
        room -= width(NOTE);
    }
    let mut spans = vec![Span::raw(format!("{}▏", truncate_start(&app.input, room)))];
    if note {
        spans.push(Span::raw(NOTE).fg(theme.muted));
    }
    spans
}

/// The search being typed and how many matches it has.
fn search_input(app: &App, search: &Search, room: usize) -> Vec<Span<'static>> {
    let count = match search.count {
        Some((0, _)) => "  no matches".to_owned(),
        Some((n, total)) => format!("  {n}/{total}"),
        None => String::new(),
    };
    // The slash and the cursor take a column each.
    let room = room.saturating_sub(2 + width(&count));
    vec![
        Span::raw(format!("/{}▏", truncate_start(&search.text, room))),
        Span::raw(count).fg(app.theme().muted),
    ]
}

/// The agent counts and the menu hint, in the longest form that fits `room`
/// columns: words, then glyphs, then only those waiting, then nothing.
fn right_side(app: &App, room: usize) -> Line<'static> {
    let theme = app.theme();
    let counts = app.state_counts();
    let waiting = (counts.waiting > 0).then(|| {
        Span::styled(
            format!(" {} waiting ", counts.waiting),
            Style::default()
                .bg(theme.waiting)
                .fg(theme.on_accent)
                .bold(),
        )
    });
    // One mark stands for every exit, so a failure among them shows.
    let failed = app
        .panes
        .iter()
        .any(|p| matches!(p.info.state, AgentState::Exited { code } if code != Some(0)));
    let exited = AgentState::Exited {
        code: (!failed).then_some(0),
    };
    let others = [
        (AgentState::Working, counts.working, "working"),
        (AgentState::Idle, counts.idle, "idle"),
        (exited, counts.exited, "exited"),
    ];
    let agents = |words: bool| {
        let mut spans: Vec<Span<'static>> = waiting.clone().into_iter().collect();
        for (state, n, word) in others.into_iter().filter(|(_, n, _)| *n > 0) {
            if !spans.is_empty() {
                spans.push(Span::raw("  "));
            }
            let (glyph, color) = state_glyph(state, app.frame, &theme);
            spans.push(Span::raw(glyph).fg(color));
            let word = if words {
                format!(" {n} {word}")
            } else {
                format!(" {n}")
            };
            spans.push(Span::raw(word).fg(theme.muted));
        }
        spans
    };
    let menu = |mut spans: Vec<Span<'static>>| {
        if !spans.is_empty() {
            spans.push(Span::raw("  ·  ").fg(theme.muted));
        }
        let key = Style::default().fg(theme.accent).bold();
        spans.push(Span::styled(app.prefix.to_string(), key));
        spans.push(Span::raw(" menu").fg(theme.muted));
        spans
    };
    [
        agents(true),
        agents(false),
        waiting.clone().into_iter().collect(),
    ]
    .into_iter()
    .flat_map(|spans| {
        let with_menu = (app.mode == Mode::Normal).then(|| menu(spans.clone()));
        with_menu.into_iter().chain([spans])
    })
    .map(Line::from)
    .find(|line| line.width() <= room)
    .unwrap_or_default()
}

/// The status line at the bottom of the screen.
pub fn draw(f: &mut Frame, app: &App, area: Rect) {
    let theme = &app.theme();
    let key_style = Style::default().fg(theme.accent).bold();
    let key = |k: &'static str| Span::styled(k, key_style);
    let (badge, badge_style) = mode_badge(app);
    // What is left after the badge and the space that follows it.
    let room = usize::from(area.width).saturating_sub(width(&badge) + 1);
    let rest: Vec<Span> = match app.mode {
        Mode::Prefix => vec![Span::raw("press a key  "), key("esc"), Span::raw(" cancel")],
        Mode::Spawn => hints(
            theme,
            &[
                ("enter", "start"),
                ("^J", "new line"),
                ("tab", "next field"),
                ("^N", "start another"),
                ("esc", "cancel"),
            ],
        ),
        Mode::SplitPick { .. } => hints(
            theme,
            &[("↑/↓", "choose"), ("enter", "start"), ("esc", "cancel")],
        ),
        Mode::Overview { .. } if app.reply.is_some() => reply_keys(app),
        Mode::Overview { .. } | Mode::Navigator { .. } => {
            let overview = matches!(app.mode, Mode::Overview { .. });
            let arrows = if overview && overview_grid(app, f.area()).is_some() {
                "←↑↓→"
            } else {
                "↑/↓"
            };
            let mut spans = vec![
                key(arrows),
                Span::raw(" choose  "),
                key("enter"),
                Span::raw(" focus  "),
            ];
            if overview {
                spans.extend([key("r"), Span::raw(" reply  ")]);
            }
            spans.extend([key("esc"), Span::raw(" close")]);
            spans
        }
        Mode::PrPreview => hints(
            theme,
            &[("↑/↓", "scroll"), ("enter", "send"), ("esc", "cancel")],
        ),
        Mode::Scroll => match &app.search {
            Some(search) if search.typing => search_input(app, search, room),
            Some(_) => hints(theme, &[("n/N", "match"), ("esc", "clear"), ("q", "exit")]),
            None => vec![
                key("↑↓"),
                Span::raw(" "),
                key("PgUp/PgDn"),
                Span::raw(" "),
                key("g/G"),
                Span::raw("  "),
                key("/"),
                Span::raw(" search  "),
                key("q"),
                Span::raw(" exit"),
            ],
        },
        Mode::Diff => diff_status(app, room),
        Mode::Confirm(pending) => confirm_keys(app, confirm_text(app, pending).verb),
        Mode::Menu { .. } => hints(
            theme,
            &[
                ("↑/↓", "choose"),
                ("enter", "pick"),
                ("r", "rename"),
                ("c", "close"),
                ("esc", "cancel"),
            ],
        ),
        Mode::Prompt(PromptFor::Rename(_) | PromptFor::RenamePane(_)) => {
            hints(theme, &[("enter", "save"), ("esc", "cancel")])
        }
        Mode::Prompt(what) => prompt(app, what, room),
        Mode::Palette { .. } => hints(
            theme,
            &[("↑/↓", "select"), ("enter", "run"), ("esc", "close")],
        ),
        Mode::ThemePick { .. } => hints(
            theme,
            &[("↑/↓", "choose"), ("enter", "save"), ("esc", "cancel")],
        ),
        // A flash takes its place.
        Mode::Normal if app.flash().is_none() => context(app, room.saturating_sub(1)),
        Mode::Normal => Vec::new(),
    };
    let mut spans = vec![Span::styled(badge, badge_style), Span::raw(" ")];
    if app.mode == Mode::Normal {
        spans.push(Span::raw(" "));
    }
    let empty = rest.is_empty();
    spans.extend(rest);
    if let Some(msg) = app.flash() {
        if !empty {
            spans.push(Span::raw("  "));
        }
        spans.push(Span::raw(msg.to_owned()).fg(theme.warn));
    }
    let left = Line::from(spans);
    // A column before the right side and one after it.
    let room = usize::from(area.width).saturating_sub(left.width() + 2);
    let right = right_side(app, room);
    let style = Style::default().fg(theme.text).bg(theme.status_bg);
    f.render_widget(Paragraph::new(left).style(style), area);
    let columns = u16::try_from(right.width()).unwrap_or(0);
    if columns > 0 {
        let x = area.right().saturating_sub(columns + 1);
        let at = Rect::new(x, area.y, columns, area.height);
        f.render_widget(Paragraph::new(right).style(style), at);
    }
}

/// What follows the diff's badge: the comment under the cursor, or else the
/// keys.
fn diff_status(app: &App, room: usize) -> Vec<Span<'static>> {
    let theme = app.theme();
    let diff = app.diff.as_ref();
    let drafts = diff
        .and_then(|d| app.drafts.get(&d.pane))
        .map_or(&[][..], Vec::as_slice);

    // The one that `c` would edit comes before others that cover the row.
    let under = diff.and_then(|d| {
        let at = d.cursor;
        let covers = |c: &&Comment| (c.rows.0..=c.rows.1).contains(&at);
        let ending = drafts.iter().rfind(|c| c.rows.1 == at);
        ending.or_else(|| drafts.iter().rfind(covers))
    });
    if let Some(comment) = under {
        // Room is left for what follows on the line.
        let waiting = match app.waiting_count() {
            0 => 0,
            n => width(&format!("   {n} waiting ")),
        };
        let flash = app.flash().map_or(0, |m| width(m) + 2);
        let room = room.saturating_sub(waiting + flash);
        let outdated = if comment.outdated { "(outdated) " } else { "" };
        let text = format!("{outdated}{}", printable(&comment.text));
        return vec![Span::raw(truncate(&text, room))];
    }

    let key = |k: &'static str| Span::styled(k, Style::default().fg(theme.accent).bold());
    vec![
        key("↑↓"),
        Span::raw(" "),
        key("PgUp/PgDn"),
        Span::raw(" "),
        key("g/G"),
        Span::raw("  "),
        key("[ ]"),
        Span::raw(" file  "),
        key("v"),
        Span::raw(" viewed  "),
        key("c"),
        Span::raw(" comment  "),
        key("s"),
        Span::raw(" send  "),
        key("R"),
        Span::raw(" refresh  "),
        key("m"),
        Span::raw(" merge  "),
        key("q"),
        Span::raw(" exit"),
    ]
}

#[cfg(test)]
mod tests {
    use octo_client::Welcome;
    use octo_protocol::{
        AgentState, PaneId, PaneInfo, ServerMsg, Size, WorkspaceId, WorkspaceInfo,
    };
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

    use super::*;
    use crate::app::{Pending, Prefix};

    fn info(id: u32, state: AgentState) -> PaneInfo {
        PaneInfo {
            id: PaneId(id),
            workspace: WorkspaceId(1),
            name: format!("p{id}"),
            command: vec!["sh".into()],
            cwd: None,
            state,
            title: None,
            branch: None,
            changes: None,
            base: None,
            overlaps: Vec::new(),
            pr: None,
            pr_status: None,
            restored: false,
            state_since: 0,
            activity: None,
        }
    }

    fn ws(id: u32, name: &str) -> WorkspaceInfo {
        WorkspaceInfo {
            id: WorkspaceId(id),
            name: name.into(),
            cwd: None,
        }
    }

    fn app(panes: Vec<PaneInfo>) -> App {
        App::new(
            Welcome {
                server_version: "test".into(),
                panes,
                workspaces: vec![ws(1, "main")],
                profiles: vec!["claude".into()],
            },
            None,
            Prefix::default(),
            false,
        )
    }

    #[test]
    fn search_shows_the_text_and_the_count() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.on_server(ServerMsg::Snapshot {
            pane: PaneId(1),
            seq: 1,
            size: Size { rows: 3, cols: 10 },
            data: b"ab ab".to_vec(),
        });
        a.mode = Mode::Scroll;
        assert!(status(&a, 80).contains("/ search"));

        let press = |a: &mut App, code| a.on_key(KeyEvent::new(code, KeyModifiers::NONE));
        press(&mut a, KeyCode::Char('/'));
        press(&mut a, KeyCode::Char('a'));
        let line = status(&a, 80);
        assert!(line.starts_with(" SEARCH  /a▏  1/2"), "{line}");

        press(&mut a, KeyCode::Enter);
        let line = status(&a, 80);
        assert!(line.starts_with(" SCROLL +0/0 · 1/2 "), "{line}");
        assert!(line.contains("n/N match  esc clear"), "{line}");

        press(&mut a, KeyCode::Char('/'));
        press(&mut a, KeyCode::Char('z'));
        let line = status(&a, 80);
        assert!(line.starts_with(" SEARCH  /z▏  no matches"), "{line}");
    }

    /// The status line of a screen `width` columns wide.
    fn status(app: &App, width: u16) -> String {
        let mut term = Terminal::new(TestBackend::new(width, 1)).unwrap();
        term.draw(|f| draw(f, app, f.area())).unwrap();
        term.backend()
            .buffer()
            .content()
            .iter()
            .map(|c| c.symbol())
            .collect()
    }

    fn on_branch() -> App {
        let mut pane = info(1, AgentState::Idle);
        pane.branch = Some("octo/x".into());
        app(vec![pane])
    }

    #[test]
    fn status_badge_names_every_mode() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        for (mode, badge) in [
            (Mode::Normal, " NORMAL "),
            (Mode::Prefix, " PREFIX "),
            (Mode::Spawn, " NEW "),
            (Mode::Scroll, " SCROLL +0/0 "),
            (Mode::Diff, " DIFF "),
            (Mode::Overview { selected: 0 }, " OVERVIEW "),
            (Mode::PrPreview, " PR FOLLOW-UP "),
            (Mode::ThemePick { selected: 0 }, " THEME "),
            (Mode::Confirm(Pending::Quit), " CONFIRM "),
            (Mode::Prompt(PromptFor::Comment), " COMMENT "),
            (Mode::Prompt(PromptFor::RenamePane(PaneId(1))), " RENAME "),
        ] {
            a.mode = mode;
            assert_eq!(mode_badge(&a).0, badge);
            assert!(status(&a, 80).starts_with(badge), "{}", status(&a, 80));
        }
    }

    #[test]
    fn status_shows_workspace_and_branch_in_normal_mode() {
        let mut a = on_branch();
        assert!(status(&a, 80).starts_with(" NORMAL   main  ⎇ octo/x "));
        // The bar already names the workspace.
        a.on_server(ServerMsg::WorkspaceAdded(ws(2, "two")));
        assert!(status(&a, 80).starts_with(" NORMAL   ⎇ octo/x "));
        a.panes[0].info.branch = Some("octo/feature-long-end".into());
        assert!(status(&a, 20).contains("⎇ …"), "{}", status(&a, 20));
        assert!(status(&a, 20).trim_end().ends_with("end"));
    }

    #[test]
    fn status_flash_replaces_the_context() {
        let mut a = on_branch();
        a.on_server(ServerMsg::Error {
            message: "boom".into(),
        });
        let line = status(&a, 80);
        assert!(line.starts_with(" NORMAL   boom "), "{line}");
    }

    #[test]
    fn status_prompts_put_the_input_after_the_badge() {
        let mut a = app(vec![info(1, AgentState::Idle)]);
        a.mode = Mode::Prompt(PromptFor::PullRequest(PaneId(1)));
        a.input = "fix it".into();
        let line = status(&a, 80);
        assert!(
            line.starts_with(" PR TITLE  fix it▏  commits and pushes everything"),
            "{line}"
        );
        a.input = format!("{}end", "long ".repeat(30));
        assert!(status(&a, 80).contains("end▏  commits"));
        // Too narrow for both: the input stays.
        assert!(status(&a, 30).contains("end▏"));
        assert!(!status(&a, 30).contains("commits"));
    }

    fn busy_app() -> App {
        let mut a = on_branch();
        for (id, state) in [
            (2, AgentState::Working),
            (3, AgentState::Waiting),
            (4, AgentState::Waiting),
            (5, AgentState::Exited { code: Some(0) }),
        ] {
            a.on_server(ServerMsg::PaneAdded(info(id, state)));
        }
        a.mode = Mode::Normal;
        a
    }

    #[test]
    fn status_pins_the_counts_right() {
        let a = busy_app();
        let line = status(&a, 120);
        assert!(line.starts_with(" NORMAL   main"), "{line}");
        assert!(
            line.ends_with(" 2 waiting   ⠋ 1 working  ○ 1 idle  ✓ 1 exited  ·  Ctrl-B menu "),
            "{line}"
        );
        let mut a = a;
        a.mode = Mode::Prefix;
        let line = status(&a, 120);
        assert!(line.ends_with("✓ 1 exited "), "{line}");
    }

    #[test]
    fn status_right_side_shrinks_and_never_overlaps() {
        let a = busy_app();
        for (width, end) in [
            (100, "✓ 1 exited  ·  Ctrl-B menu "),
            (80, "○ 1 idle  ✓ 1 exited "),
            (52, " 2 waiting   ⠋ 1  ○ 1  ✓ 1 "),
            (50, " 2 waiting  "),
        ] {
            let line = status(&a, width);
            assert!(line.ends_with(end), "{width}: {line:?}");
            assert!(line.starts_with(" NORMAL   main  ⎇ octo/x "), "{line:?}");
        }
        // Waiting is the last count to go.
        assert_eq!(right_side(&a, 11).to_string(), " 2 waiting ");
        assert_eq!(right_side(&a, 10).to_string(), "");
        let line = status(&a, 10);
        assert_eq!(line, " NORMAL   ");
    }

    #[test]
    fn status_leaves_out_zero_counts() {
        let mut a = app(Vec::new());
        a.mode = Mode::Normal;
        assert_eq!(right_side(&a, 80).to_string(), "Ctrl-B menu");
    }
}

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
use crate::theme::Theme;
use crate::todo;
use crate::view::{
    confirm_keys, confirm_text, hints, overview_grid, printable, reply_keys, state_glyph, truncate,
    truncate_start, width,
};

/// Nerd Font arrows: solid ones between colors, thin ones within one.
const RIGHT: &str = "\u{e0b0}";
const LEFT: &str = "\u{e0b2}";
const THIN_RIGHT: &str = "\u{e0b1}";
const THIN_LEFT: &str = "\u{e0b3}";

/// The end of the line a run of segments is on; its arrows point away from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
}

/// Each of `run` on its background and padded, joined by arrows and capped by
/// one into `outer` on the side that faces the middle of the line.
fn segments(
    run: Vec<(Vec<Span<'static>>, Color)>,
    side: Side,
    outer: Color,
    theme: &Theme,
) -> Vec<Span<'static>> {
    // An arrow of color `from` over a background of color `over`.
    let arrow = |glyph: &'static str, from: Color, over: Color| {
        Span::styled(glyph, Style::default().fg(from).bg(over))
    };
    let mut spans = Vec::new();
    let mut before = None;
    for (content, bg) in run {
        match (before, side) {
            (Some(prev), Side::Left) if prev == bg => {
                spans.push(arrow(THIN_RIGHT, theme.muted, bg));
            }
            (Some(prev), Side::Right) if prev == bg => {
                spans.push(arrow(THIN_LEFT, theme.muted, bg));
            }
            (Some(prev), Side::Left) => spans.push(arrow(RIGHT, prev, bg)),
            (Some(prev), Side::Right) => spans.push(arrow(LEFT, bg, prev)),
            (None, Side::Right) => spans.push(arrow(LEFT, bg, outer)),
            (None, Side::Left) => {}
        }
        spans.push(Span::raw(" ").bg(bg));
        spans.extend(content.into_iter().map(|span| span.bg(bg)));
        spans.push(Span::raw(" ").bg(bg));
        before = Some(bg);
    }
    if let (Some(last), Side::Left) = (before, side) {
        spans.push(arrow(RIGHT, last, outer));
    }
    spans
}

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
        Mode::Board { .. } => ("BOARD", typing),
        Mode::Files { .. } => ("FILES", typing),
        Mode::Away { .. } => ("AWAY", typing),
        Mode::Navigator { .. } => ("GO TO", typing),
        Mode::WorkspaceCards { .. } => ("WORKSPACES", typing),
        Mode::Prompt(PromptFor::Rename(_) | PromptFor::RenamePane(_)) => ("RENAME", typing),
        Mode::Prompt(PromptFor::Comment) => ("COMMENT", typing),
        Mode::Prompt(PromptFor::PullRequest(_)) => ("PR TITLE", typing),
        Mode::Menu { .. } => ("MENU", typing),
        Mode::ThemePick { .. } => ("THEME", typing),
        Mode::Issues => ("ISSUES", typing),
        Mode::PrPreview => ("PR FOLLOW-UP", typing),
        Mode::CatchUp => ("CATCH UP", typing),
        Mode::Palette { .. } => ("COMMANDS", typing),
        Mode::PhoneView => ("PHONE VIEW", typing),
        Mode::PhoneDevices { .. } => ("DEVICES", typing),
        Mode::Help { .. } => ("HELP", typing),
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
/// it, the branch of the focused agent and its todo progress, which only gets
/// what the others leave.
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
    if let Some(todos) = app.focused_entry().and_then(|e| e.info.todos.as_ref()) {
        let used: usize = spans.iter().map(Span::width).sum();
        let gap = if spans.is_empty() { 0 } else { 2 };
        let progress = todo::spans(todos, room.saturating_sub(used + gap), &theme);
        if !progress.is_empty() {
            if gap > 0 {
                spans.push(Span::raw("  "));
            }
            spans.extend(progress);
        }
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

/// Shows that the phone view is being served, and its color.
fn web_badge(app: &App) -> Option<(Vec<Span<'static>>, Color)> {
    app.web.as_ref()?.url.as_ref()?;
    let theme = app.theme();
    let color = theme.accent;
    let style = Style::default().bg(color).fg(theme.on_accent).bold();
    Some((vec![Span::styled("web", style)], color))
}

/// Which machine the daemon is on, when it is not this one.
fn host_badge(app: &App) -> Option<(Vec<Span<'static>>, Color)> {
    let host = app.host.as_ref()?;
    let theme = app.theme();
    let color = theme.accent;
    let style = Style::default().bg(color).fg(theme.on_accent).bold();
    let text = printable(&format!("@{host}"));
    Some((vec![Span::styled(text, style)], color))
}

/// Takes the whole right side while the daemon can't be reached: the counts
/// are stale by then. Empty if even the short form doesn't fit `room`.
fn offline_notice(app: &App, room: usize) -> Line<'static> {
    let theme = app.theme();
    let style = Style::default().bg(theme.warn).fg(theme.on_accent).bold();
    let host = app.host.as_deref().unwrap_or("the daemon");
    let long = format!("reconnecting to {host}… · {} d detaches", app.prefix);
    [long, "reconnecting…".to_owned()]
        .into_iter()
        .map(|text| Line::from(Span::styled(printable(&format!(" {text} ")), style)))
        .find(|line| line.width() <= room)
        .unwrap_or_default()
}

/// What the status line says about versions, and its color. A daemon of
/// another version comes before a newer release.
fn version_notice(app: &App) -> Option<(Vec<Span<'static>>, Color)> {
    let theme = app.theme();
    let (text, color) = if app.server_version != env!("CARGO_PKG_VERSION") {
        let command = match &app.host {
            Some(host) => format!("octo --host {host} kill-server"),
            None => "kill-server".to_owned(),
        };
        let text = format!("daemon {} · {command} to upgrade", app.server_version);
        (printable(&text), theme.warn)
    } else {
        let latest = app.latest_version.as_ref()?;
        (printable(&format!("⬆ {latest}")), theme.accent)
    };
    let style = Style::default().bg(color).fg(theme.on_accent).bold();
    Some((vec![Span::styled(text, style)], color))
}

/// The version notice, the agent counts and the menu hint, in the longest form
/// that fits `room` columns: the notice goes first, then words, then glyphs,
/// then only those waiting, then nothing.
fn right_side(app: &App, room: usize) -> Line<'static> {
    if app.offline.is_some() {
        return offline_notice(app, room);
    }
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
    let listed = |words: bool| {
        let mut spans: Vec<Span<'static>> = Vec::new();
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
    let menu = || {
        let key = Style::default().fg(theme.accent).bold();
        [
            Span::styled(app.prefix.to_string(), key),
            Span::raw(" menu").fg(theme.muted),
        ]
    };
    let notices: Vec<_> = host_badge(app)
        .into_iter()
        .chain(web_badge(app))
        .chain(version_notice(app))
        .collect();
    // `words` is `None` in the form that lists only those waiting.
    let form = |words: Option<bool>, with_menu: bool, with_notice: bool| {
        let notices = if with_notice { &notices[..] } else { &[] };
        let others = words.map(listed).unwrap_or_default();
        let mut spans: Vec<Span<'static>> = Vec::new();
        if app.nerd_font {
            let mut run = notices.to_vec();
            if !others.is_empty() {
                run.push((others, theme.surface));
            }
            if let Some(span) = &waiting {
                // The segment does the padding.
                let text = span.content.trim().to_owned();
                run.push((vec![Span::styled(text, span.style)], theme.waiting));
            }
            let body = segments(run, Side::Right, theme.status_bg, &theme);
            if with_menu {
                spans.extend(menu());
                if !body.is_empty() {
                    spans.push(Span::raw(" "));
                }
            }
            spans.extend(body);
        } else {
            for (content, _) in notices {
                if !spans.is_empty() {
                    spans.push(Span::raw(" "));
                }
                for span in content {
                    let text = format!(" {} ", span.content);
                    spans.push(Span::styled(text, span.style));
                }
            }
            if !spans.is_empty() && waiting.is_some() {
                spans.push(Span::raw("  "));
            }
            spans.extend(waiting.clone());
            if !spans.is_empty() && !others.is_empty() {
                spans.push(Span::raw("  "));
            }
            spans.extend(others);
            if with_menu {
                if !spans.is_empty() {
                    spans.push(Span::raw("  ·  ").fg(theme.muted));
                }
                spans.extend(menu());
            }
        }
        Line::from(spans)
    };
    let normal = app.mode == Mode::Normal;
    let shrinking = [Some(true), Some(false), None]
        .into_iter()
        .flat_map(|words| {
            let with_menu = normal.then_some(true);
            with_menu
                .into_iter()
                .chain([false])
                .map(move |menu| (words, menu, false))
        });
    std::iter::once((Some(true), normal, true))
        .chain(shrinking)
        .map(|(words, menu, notice)| form(words, menu, notice))
        .find(|line| line.width() <= room)
        .unwrap_or_default()
}

/// The status line at the bottom of the screen.
pub fn draw(f: &mut Frame, app: &App, area: Rect) {
    let theme = &app.theme();
    let key_style = Style::default().fg(theme.accent).bold();
    let key = |k: &'static str| Span::styled(k, key_style);
    let (badge, badge_style) = mode_badge(app);
    // What is left after the badge, its arrow and the space that follows.
    let taken = width(&badge) + usize::from(app.nerd_font) + 1;
    let room = usize::from(area.width).saturating_sub(taken);
    let mut rest: Vec<Span> = match app.mode {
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
            } else if app.has_workspace_cards() {
                spans.extend([key("tab"), Span::raw(" cards  ")]);
            }
            spans.extend([key("esc"), Span::raw(" close")]);
            spans
        }
        Mode::WorkspaceCards { .. } => hints(
            theme,
            &[
                ("←↑↓→", "choose"),
                ("enter", "open"),
                ("1-9", "jump"),
                ("tab", "list"),
                ("esc", "close"),
            ],
        ),
        Mode::Board { .. } => hints(
            theme,
            &[
                ("←↑↓→", "choose"),
                ("enter", "focus"),
                ("v", "diff"),
                ("m", "merge"),
                ("P", "pr"),
                ("f", "follow-up"),
                ("esc", "close"),
            ],
        ),
        Mode::Files { .. } => hints(
            theme,
            &[("↑/↓", "choose"), ("enter", "focus"), ("esc", "close")],
        ),
        Mode::Away { .. } => hints(
            theme,
            &[("↑/↓", "choose"), ("enter", "go"), ("esc", "close")],
        ),
        Mode::Help { .. } => hints(theme, &[("j/k", "scroll"), ("esc", "close")]),
        Mode::PhoneView => hints(
            theme,
            &[
                ("t", "toggle"),
                ("n", "new code"),
                ("r", "read/reply"),
                ("d", "devices"),
                ("esc", "close"),
            ],
        ),
        Mode::PhoneDevices { .. } => hints(
            theme,
            &[
                ("j/k", "move"),
                ("x", "revoke"),
                ("X", "revoke all"),
                ("esc", "back"),
            ],
        ),
        Mode::PrPreview => hints(
            theme,
            &[("↑/↓", "scroll"), ("enter", "send"), ("esc", "cancel")],
        ),
        Mode::CatchUp => hints(theme, &[("↑/↓", "scroll"), ("esc", "close")]),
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
        Mode::Issues => hints(
            theme,
            &[
                ("↑/↓", "choose"),
                ("space", "mark"),
                ("enter", "start"),
                ("esc", "close"),
            ],
        ),
        Mode::ThemePick { .. } => hints(
            theme,
            &[("↑/↓", "choose"), ("enter", "save"), ("esc", "cancel")],
        ),
        // As a segment, the context also takes its padding and arrow.
        Mode::Normal => {
            let around = if app.nerd_font { 2 } else { 1 };
            context(app, room.saturating_sub(around))
        }
    };
    // Offline, the mode's keys do nothing: say why instead, in what the notice
    // leaves free.
    if let Some(why) = &app.offline {
        let taken = offline_notice(app, room).width() + 4;
        let why = truncate_start(&printable(why), room.saturating_sub(taken));
        rest = vec![Span::raw(why).fg(theme.muted)];
    }
    let mut spans = if app.nerd_font {
        let bg = badge_style.bg.unwrap_or(theme.surface);
        let label = Span::styled(badge.trim().to_owned(), badge_style);
        let mut run = vec![(vec![label], bg)];
        if app.mode == Mode::Normal && !rest.is_empty() {
            run.push((std::mem::take(&mut rest), theme.surface));
        }
        segments(run, Side::Left, theme.status_bg, theme)
    } else {
        vec![Span::styled(badge, badge_style)]
    };
    let empty = rest.is_empty();
    // A segment ends the line without the spaces that would follow it.
    if !app.nerd_font || !empty {
        spans.push(Span::raw(" "));
        if app.mode == Mode::Normal {
            spans.push(Span::raw(" "));
        }
    }
    spans.extend(rest);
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
            // With arrows, the count has one to its left.
            n => width(&format!("   {n} waiting ")) + usize::from(app.nerd_font),
        };
        let room = room.saturating_sub(waiting);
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
            profile: "shell".into(),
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
            spawned_at: 0,
            activity: None,
            todos: None,
            subagents: Vec::new(),
            queued: Vec::new(),
            usage: None,
            touched: Vec::new(),
            changed_files: Vec::new(),
            issue: None,
            order: 0,
            pinned: false,
        }
    }

    fn ws(id: u32, name: &str) -> WorkspaceInfo {
        WorkspaceInfo {
            id: WorkspaceId(id),
            name: name.into(),
            cwd: None,
            order: id,
        }
    }

    fn app(panes: Vec<PaneInfo>) -> App {
        App::new(
            Welcome {
                server_version: env!("CARGO_PKG_VERSION").into(),
                panes,
                workspaces: vec![ws(1, "main")],
                profiles: vec!["claude".into()],
                away: None,
            },
            None,
            Prefix::default(),
            false,
        )
    }

    /// Each span's text, foreground and background.
    fn styles(spans: &[Span]) -> Vec<(String, Option<Color>, Option<Color>)> {
        spans
            .iter()
            .map(|s| (s.content.to_string(), s.style.fg, s.style.bg))
            .collect()
    }

    fn part(text: &str, fg: Option<Color>, bg: Color) -> (String, Option<Color>, Option<Color>) {
        (text.to_owned(), fg, Some(bg))
    }

    #[test]
    fn segments_of_one_are_padded_and_capped() {
        let theme = Theme::default();
        let run = || vec![(vec![Span::raw("a")], Color::Red)];
        let body = [
            part(" ", None, Color::Red),
            part("a", None, Color::Red),
            part(" ", None, Color::Red),
        ];

        let left = segments(run(), Side::Left, Color::Black, &theme);
        assert_eq!(styles(&left[..3]), body);
        assert_eq!(
            styles(&left[3..]),
            [part(RIGHT, Some(Color::Red), Color::Black)]
        );

        let right = segments(run(), Side::Right, Color::Black, &theme);
        assert_eq!(
            styles(&right[..1]),
            [part(LEFT, Some(Color::Red), Color::Black)]
        );
        assert_eq!(styles(&right[1..]), body);
    }

    #[test]
    fn segments_of_two_meet_in_an_arrow() {
        let theme = Theme::default();
        let run = || {
            vec![
                (vec![Span::raw("a")], Color::Red),
                (vec![Span::raw("b")], Color::Blue),
            ]
        };
        let left = segments(run(), Side::Left, Color::Black, &theme);
        assert_eq!(
            styles(&left[3..4]),
            [part(RIGHT, Some(Color::Red), Color::Blue)]
        );
        assert_eq!(
            styles(&left[7..]),
            [part(RIGHT, Some(Color::Blue), Color::Black)]
        );
        // Pointing left, the arrow takes the color of the segment it opens.
        let right = segments(run(), Side::Right, Color::Black, &theme);
        assert_eq!(
            styles(&right[4..5]),
            [part(LEFT, Some(Color::Blue), Color::Red)]
        );
    }

    #[test]
    fn segments_of_equal_color_meet_in_a_thin_arrow() {
        let theme = Theme::default();
        for (side, at, glyph) in [(Side::Left, 3, THIN_RIGHT), (Side::Right, 4, THIN_LEFT)] {
            let run = vec![
                (vec![Span::raw("a")], Color::Red),
                (vec![Span::raw("b")], Color::Red),
            ];
            let spans = segments(run, side, Color::Black, &theme);
            assert_eq!(
                styles(&spans[at..=at]),
                [part(glyph, Some(theme.muted), Color::Red)]
            );
        }
    }

    #[test]
    fn segments_of_nothing_are_empty() {
        let theme = Theme::default();
        for side in [Side::Left, Side::Right] {
            assert!(segments(Vec::new(), side, Color::Black, &theme).is_empty());
        }
    }

    #[test]
    fn segments_arrows_take_one_column() {
        for glyph in [RIGHT, LEFT, THIN_RIGHT, THIN_LEFT] {
            assert_eq!(Span::raw(glyph).width(), 1);
        }
    }

    fn powerline(mut a: App) -> App {
        a.nerd_font = true;
        a
    }

    #[test]
    fn powerline_badge_ends_in_an_arrow() {
        let mut a = powerline(on_branch());
        a.mode = Mode::Prefix;
        let line = status(&a, 80);
        assert!(
            line.starts_with(" PREFIX \u{e0b0} press a key  esc cancel "),
            "{line}"
        );
    }

    #[test]
    fn powerline_context_is_a_segment() {
        let mut a = powerline(on_branch());
        let line = status(&a, 80);
        assert!(
            line.starts_with(" NORMAL \u{e0b0} main  ⎇ octo/x \u{e0b0} "),
            "{line}"
        );

        // The branch is cut so that the arrow still fits.
        a.panes[0].info.branch = Some("octo/feature-long-end".into());
        let line = status(&a, 24);
        assert!(line.contains("⎇ …"), "{line}");
        assert!(line.ends_with("end \u{e0b0}"), "{line}");

        // Nothing to say: no empty segment.
        a.panes[0].info.branch = None;
        a.on_server(ServerMsg::WorkspaceAdded(ws(2, "two")));
        let line = status(&a, 80);
        assert_eq!(line.matches(RIGHT).count(), 1, "{line}");
    }

    #[test]
    fn powerline_ignores_toasts() {
        let mut a = powerline(on_branch());
        let before = status(&a, 80);
        a.on_server(ServerMsg::Error {
            message: "boom".into(),
        });
        assert_eq!(status(&a, 80), before);
    }

    #[test]
    fn powerline_counts_are_segments() {
        let mut a = powerline(busy_app());
        let line = status(&a, 120);
        assert!(
            line.ends_with(
                " Ctrl-B menu \u{e0b2} ⠋ 1 working  ○ 1 idle  ✓ 1 exited \u{e0b2} 2 waiting  "
            ),
            "{line}"
        );
        a.mode = Mode::Prefix;
        let line = status(&a, 120);
        assert!(!line.contains("menu"), "{line}");
        assert!(line.ends_with("✓ 1 exited \u{e0b2} 2 waiting  "), "{line}");
    }

    #[test]
    fn powerline_right_side_shrinks_and_never_overlaps() {
        let a = powerline(busy_app());
        let left = " NORMAL \u{e0b0} main  ⎇ octo/x \u{e0b0}";
        for width in 30..=120 {
            let line = status(&a, width);
            let right = line.strip_prefix(left);
            let right = right.unwrap_or_else(|| panic!("{width}: {line:?}"));
            assert!(
                right.trim().is_empty() || right.ends_with("\u{e0b2} 2 waiting  "),
                "{width}: {line:?}"
            );
        }
        // Waiting is the last count to go, and its arrow counts.
        assert_eq!(right_side(&a, 12).to_string(), "\u{e0b2} 2 waiting ");
        assert_eq!(right_side(&a, 11).to_string(), "");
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
            (Mode::CatchUp, " CATCH UP "),
            (Mode::Help { scroll: 0 }, " HELP "),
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
    fn status_shows_todo_progress_when_there_is_room() {
        let mut a = on_branch();
        a.panes[0].info.todos = Some(octo_protocol::TodoProgress {
            done: 3,
            total: 5,
            current: Some("Writing tests".into()),
        });
        let line = status(&a, 100);
        assert!(
            line.starts_with(" NORMAL   main  ⎇ octo/x  ▰▰▰▱▱ 3/5 · Writing tests "),
            "{line}"
        );
        // The progress goes before the branch is cut.
        let line = status(&a, 24);
        assert!(line.contains("⎇ octo/x"), "{line}");
        assert!(!line.contains("3/5"), "{line}");
    }

    #[test]
    fn status_ignores_toasts() {
        let mut a = on_branch();
        let before = status(&a, 80);
        a.on_server(ServerMsg::Error {
            message: "boom".into(),
        });
        assert_eq!(status(&a, 80), before);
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
    fn status_shows_update_badge() {
        for nerd_font in [false, true] {
            let mut a = busy_app();
            a.nerd_font = nerd_font;
            a.on_server(ServerMsg::UpdateAvailable {
                latest: "999.0.0".into(),
            });
            let line = status(&a, 120);
            assert!(line.contains("⬆ 999.0.0"), "{line}");
            assert!(line.contains("2 waiting"), "{line}");
        }
    }

    #[test]
    fn status_shows_that_the_phone_view_is_served() {
        for nerd_font in [false, true] {
            let mut a = busy_app();
            a.nerd_font = nerd_font;
            a.on_server(ServerMsg::Web(Default::default()));
            assert!(!status(&a, 120).contains(" web "));
            a.on_server(ServerMsg::Web(octo_protocol::WebStatus {
                enabled: true,
                url: Some("http://10.0.0.2:7878/?t=ab".into()),
                alt_url: None,
                error: None,
                ..Default::default()
            }));
            let line = status(&a, 120);
            assert!(line.contains(" web "), "{line}");
        }
    }

    #[test]
    fn status_warns_on_stale_daemon() {
        let mut a = busy_app();
        a.server_version = "0.0.1".into();
        let line = status(&a, 160);
        assert!(
            line.contains(" daemon 0.0.1 · kill-server to upgrade "),
            "{line}"
        );
        let (_, color) = version_notice(&a).unwrap();
        assert_eq!(color, a.theme().warn);
    }

    #[test]
    fn stale_daemon_wins_over_badge() {
        let mut a = busy_app();
        a.server_version = "0.0.1".into();
        a.latest_version = Some("999.0.0".into());
        let line = status(&a, 160);
        assert!(line.contains("daemon 0.0.1"), "{line}");
        assert!(!line.contains("999.0.0"), "{line}");
    }

    #[test]
    fn version_notice_drops_when_narrow() {
        let mut a = busy_app();
        let plain = right_side(&a, 100).to_string();
        a.latest_version = Some("999.0.0".into());
        let full = right_side(&a, 200);
        assert!(full.to_string().starts_with(" ⬆ 999.0.0 "), "{full}");
        // One column short: the notice goes and everything else stays.
        assert_eq!(right_side(&a, full.width() - 1).to_string(), plain);
    }

    #[test]
    fn status_names_the_remote_host() {
        for nerd_font in [false, true] {
            let mut a = busy_app();
            a.nerd_font = nerd_font;
            assert!(!status(&a, 160).contains('@'));
            a.host = Some("devbox".into());
            let line = status(&a, 160);
            assert!(line.contains("@devbox"), "{line}");
            a.server_version = "0.0.1".into();
            let line = status(&a, 160);
            assert!(
                line.contains("daemon 0.0.1 · octo --host devbox kill-server to upgrade"),
                "{line}"
            );
        }
    }

    #[test]
    fn status_says_it_is_reconnecting() {
        for nerd_font in [false, true] {
            let mut a = busy_app();
            a.nerd_font = nerd_font;
            a.host = Some("devbox".into());
            a.prefix = Prefix::parse("C-a").unwrap();
            a.go_offline("No route to host".into());
            let line = status(&a, 120);
            let notice = "reconnecting to devbox… · Ctrl-A d detaches";
            assert!(line.contains(notice), "{line}");
            assert!(line.contains("No route to host"), "{line}");
            assert!(
                !line.contains("@devbox") && !line.contains("waiting"),
                "{line}"
            );
            let color = offline_notice(&a, 80).spans[0].style.bg;
            assert_eq!(color, Some(a.theme().warn));
            let line = status(&a, 40);
            assert!(line.contains("reconnecting…"), "{line}");
        }
    }

    #[test]
    fn status_leaves_out_zero_counts() {
        let mut a = app(Vec::new());
        a.mode = Mode::Normal;
        assert_eq!(right_side(&a, 80).to_string(), "Ctrl-B menu");
    }
}

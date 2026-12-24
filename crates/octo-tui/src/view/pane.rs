//! A pane: its header, its screen and the card of an exited agent.

use octo_protocol::{AgentState, PaneId, PaneInfo};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, Paragraph};

use super::dialogs::overlay_block;
use super::diff_panel::{diff_areas, draw_file_panel};
use super::labels::{
    display_name, glyph_pulse, profile_icon, pulse_style, queue_badge, shared_files, state_glyph,
};
use super::sidebar::change_spans;
use super::text::{truncate, truncate_start, width};
use crate::age::age_label;
use crate::app::{App, Mode};
use crate::theme::Theme;
use crate::widget::{Matches, TermView};
use crate::{diff, subagents, todo};

/// The lines of the card shown over an exited pane: how it ended, how long it
/// ran, and the keys to restart or close it. `ran` is left out when the spawn
/// time is unknown; the close key is left out when `width` can't fit it.
pub(super) fn exit_card_lines(
    info: &PaneInfo,
    now_ms: u64,
    prefix: &str,
    width: u16,
    theme: &Theme,
) -> Vec<Line<'static>> {
    let code = match info.state {
        AgentState::Exited { code } => code,
        _ => return Vec::new(),
    };
    let head = match code {
        Some(0) => Line::from("✔ finished").style(Style::default().fg(theme.ok).bold()),
        Some(n) => {
            Line::from(format!("✘ exit code {n}")).style(Style::default().fg(theme.error).bold())
        }
        None => Line::from("✘ killed by signal").style(Style::default().fg(theme.error).bold()),
    };
    let mut times = Vec::new();
    if info.spawned_at != 0 && info.state_since >= info.spawned_at {
        let ran = (info.state_since - info.spawned_at) / 1000;
        times.push(format!("ran {}", age_label(1, 1 + ran * 1000)));
    }
    if info.state_since != 0 {
        times.push(format!(
            "exited {} ago",
            age_label(info.state_since, now_ms)
        ));
    }
    let mut lines = vec![head];
    if !times.is_empty() {
        lines.push(Line::from(times.join(" · ")).style(Style::default().fg(theme.text)));
    }
    // Only Claude's conversation is resumed for certain.
    let claude = info
        .command
        .first()
        .and_then(|c| c.rsplit('/').next())
        .is_some_and(|name| name == "claude");
    let (keys, short) = if claude {
        ("r resume · R fresh", "r resume · R new")
    } else {
        ("r restart", "r restart")
    };
    let mut hint = Line::from(format!("{keys} · {prefix} x close"));
    // The card's borders take two columns.
    if hint.width() + 2 > usize::from(width) {
        hint = Line::from(short);
    }
    lines.push(hint.style(Style::default().fg(theme.muted)));
    lines
}

/// Whether pane `id` has the exit card over it, at the size last asked for it;
/// the card's keys only act while it does.
pub fn shows_exit_card(app: &App, id: PaneId) -> bool {
    app.sent_size(id)
        .is_some_and(|size| exit_card_over(app, id, size.cols, size.rows))
}

/// An exited pane is covered unless its output is being read, or its terminal
/// area is too small for the card.
fn exit_card_over(app: &App, id: PaneId, width: u16, height: u16) -> bool {
    app.panes
        .iter()
        .find(|p| p.info.id == id)
        .is_some_and(|entry| {
            entry.info.state.is_exited()
                && app.selection.as_ref().is_none_or(|s| s.pane() != id)
                && !(app.focused() == Some(id) && app.search.is_some())
                && entry.mirror.scroll_offset() == 0
                && width >= EXIT_CARD_MIN.0
                && height >= EXIT_CARD_MIN.1
        })
}

/// The smallest tile that still shows the exit card.
pub(super) const EXIT_CARD_MIN: (u16, u16) = (24, 5);

pub(super) fn draw_pane(f: &mut Frame, app: &App, id: PaneId, header: Rect, term: Rect) {
    let Some(entry) = app.panes.iter().find(|p| p.info.id == id) else {
        return;
    };
    let focused = app.focused() == Some(id);

    let theme = &app.theme();
    let (glyph, color) = state_glyph(entry.info.state, app.frame, theme);
    let bar = if focused {
        Span::styled("▌", Style::default().fg(theme.accent))
    } else {
        Span::raw(" ")
    };
    let name = Span::raw(display_name(&entry.info));
    let name = if focused {
        name.bold()
    } else {
        name.fg(theme.tab)
    };
    let mut spans = vec![
        bar,
        Span::styled(
            format!("{glyph} "),
            Style::default().fg(color).patch(glyph_pulse(app, entry)),
        ),
    ];
    spans.extend(profile_icon(app, &entry.info));
    spans.extend([
        name,
        Span::raw(" · ").fg(theme.muted),
        Span::styled(entry.info.state.label(), Style::default().fg(color)),
    ]);
    if let AgentState::Exited { code } = entry.info.state {
        let code = code.map_or("signal".to_owned(), |c| c.to_string());
        spans.push(Span::raw(format!(" ({code})")).fg(theme.muted));
    }
    let used: usize = spans.iter().map(Span::width).sum();
    // The place is pinned right, one column from the edge, and keeps its tail.
    // The activity gets what is left.
    let mut end = usize::from(header.width);
    let place = entry
        .info
        .branch
        .as_ref()
        .or(entry.info.cwd.as_ref())
        .map(|p| truncate_start(p, usize::from(header.width / 3)))
        .filter(|p| !p.is_empty() && used + width(p) + 2 <= end)
        .map(|p| {
            let w = width(&p);
            end -= w + 2;
            // Bounded by the header's width.
            let w = w as u16;
            (
                p,
                Rect::new(header.right() - w - 1, header.y, w, header.height),
            )
        });
    // The changes get room first, then each badge that fits whole. The activity
    // comes last.
    let mut used = used;
    let changes = change_spans(entry.info.changes, end.saturating_sub(used + 3), theme);
    if !changes.is_empty() {
        used += 2 + changes.iter().map(Span::width).sum::<usize>();
        spans.push(Span::raw(" ·").fg(theme.muted));
        spans.extend(changes);
    }
    if let Some(count) = entry.info.todos.as_ref().map(todo::count)
        && used + 3 + width(&count) <= end
    {
        used += 3 + width(&count);
        spans.push(Span::raw(" · ").fg(theme.muted));
        spans.push(Span::raw(count).fg(theme.muted));
    }
    if let Some(badge) = subagents::badge(entry.info.subagents.len())
        && used + 3 + width(&badge) <= end
    {
        used += 3 + width(&badge);
        spans.push(Span::raw(" · ").fg(theme.muted));
        spans.push(Span::raw(badge).fg(theme.working));
    }
    if let Some(badge) = queue_badge(&entry.info)
        && used + 3 + width(&badge) <= end
    {
        used += 3 + width(&badge);
        spans.push(Span::raw(" · ").fg(theme.muted));
        spans.push(Span::raw(badge).fg(theme.accent));
    }
    if let Some(activity) = &entry.info.activity {
        let room = end.saturating_sub(used + 3);
        if room > 0 {
            let color = if activity.kind == octo_protocol::ActivityKind::Permission {
                theme.waiting
            } else {
                theme.muted
            };
            spans.push(Span::raw(" · ").fg(theme.muted));
            spans.push(Span::styled(
                truncate(&activity.text, room),
                Style::default().fg(color),
            ));
        }
    }
    let surface = if focused {
        theme.surface_focused
    } else {
        theme.surface
    };
    let header_bg = pulse_style(app, entry).bg.unwrap_or(surface);
    f.render_widget(
        Paragraph::new(Line::from(spans)).style(Style::default().fg(theme.text).bg(header_bg)),
        header,
    );
    if let Some((place, rect)) = place {
        f.render_widget(
            Paragraph::new(place).style(Style::default().fg(theme.muted)),
            rect,
        );
    }

    if focused && let Some(diff) = &app.diff {
        let drafts = app.drafts.get(&diff.pane).map_or(&[][..], Vec::as_slice);
        let (panel, area) = diff_areas(app, diff, term);
        if let Some(panel) = panel {
            let shared = app
                .panes
                .iter()
                .find(|p| p.info.id == diff.pane)
                .map(|p| shared_files(&p.info))
                .unwrap_or_default();
            draw_file_panel(f, diff, drafts, &shared, theme, panel);
        }
        diff::draw(f, diff, drafts, theme, area);
        return;
    }

    // A pane being selected in shows its frozen copy.
    let selection = app.selection.as_ref().filter(|s| s.pane() == entry.info.id);
    let screen = selection.map_or_else(|| entry.mirror.screen(), |s| s.screen());
    let matches = app.search.as_ref().filter(|_| focused).and_then(|search| {
        Some(Matches {
            query: search.query.as_ref()?,
            current: search.current,
            style: Style::default().bg(theme.selection),
            current_style: Style::default().bg(theme.accent).fg(theme.on_accent),
        })
    });
    // An exited pane keeps its last screen, dimmed, under a card with how it
    // ended. The card gets out of the way when the output is being read.
    let card = exit_card_over(app, id, term.width, term.height);
    let term_view = TermView::new(screen)
        .selection(selection)
        .matches(matches)
        .dim(card);
    f.render_widget(term_view, term);
    if card {
        let prefix = app.prefix.to_string();
        let lines = exit_card_lines(
            &entry.info,
            octo_protocol::now_ms(),
            &prefix,
            term.width,
            theme,
        );
        let inner_w = lines.iter().map(Line::width).max().unwrap_or(0) as u16 + 2;
        let w = (inner_w + 2).clamp(EXIT_CARD_MIN.0, term.width);
        let h = (lines.len() as u16 + 2).min(term.height);
        let area = Rect::new(
            term.x + (term.width - w) / 2,
            term.y + (term.height - h) / 2,
            w,
            h,
        );
        f.render_widget(Clear, area);
        let block = overlay_block(theme);
        let inner = block.inner(area);
        f.render_widget(block, area);
        f.render_widget(Paragraph::new(lines).centered(), inner);
    }
    if focused
        && selection.is_none()
        && app.mode == Mode::Normal
        && !screen.hide_cursor()
        && !entry.info.state.is_exited()
    {
        let (row, col) = screen.cursor_position();
        if row < term.height && col < term.width {
            f.set_cursor_position((term.x + col, term.y + row));
        }
    }
}

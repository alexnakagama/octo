//! The phone view dialog and its paired devices.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState, Padding, Paragraph};

use super::dialogs::{menu_highlight, overlay_block};
use super::text::{ago, clock, hints, now_ms, printable, width};
use crate::app::App;
use crate::phone;

/// The phone view's QR code, address and state. The code is left out when the
/// screen is too small for all of it.
pub(super) fn draw_phone_view(f: &mut Frame, app: &App) {
    let theme = app.theme();
    let screen = f.area();
    let status = app.web.clone().unwrap_or_default();
    // A border and a space on each side.
    let room = usize::from(screen.width.saturating_sub(4)).max(1);
    let chunks = |text: &str| -> Vec<String> {
        let chars: Vec<char> = printable(text).chars().collect();
        chars.chunks(room).map(|c| c.iter().collect()).collect()
    };

    let build = |with_alt: bool| -> Vec<Line> {
        let mut text: Vec<Line> = Vec::new();
        match &status.url {
            Some(url) => text.extend(chunks(url).into_iter().map(Line::from)),
            None if !status.enabled => text.push("not being served".into()),
            None => {}
        }
        if let Some(alt) = status.alt_url.as_deref().filter(|_| with_alt) {
            let dim = Style::default().fg(theme.muted);
            text.push(Line::from("on the same Wi-Fi:").style(dim));
            text.extend(chunks(alt).into_iter().map(Line::from));
        }
        if let Some(error) = &status.error {
            let style = Style::default().fg(theme.warn);
            text.extend(
                chunks(error)
                    .into_iter()
                    .map(|l| Line::from(l).style(style)),
            );
        }
        if let Some(pair) = status.pair.as_ref().filter(|_| status.enabled) {
            let dim = Style::default().fg(theme.muted);
            let access = if pair.reply { "can reply" } else { "read-only" };
            let line = if now_ms() >= pair.expires_ms {
                "code expired, press n".to_string()
            } else {
                format!("single use · expires {} · {access}", clock(pair.expires_ms))
            };
            text.push(Line::from(line).style(dim));
        }
        if status.enabled && !status.reply {
            let dim = Style::default().fg(theme.muted);
            text.push(Line::from("replies are off in config").style(dim));
        }
        text.push(Line::from(hints(
            &theme,
            &[
                ("t", "toggle"),
                ("n", "new code"),
                ("r", "read/reply"),
                ("d", "devices"),
                ("esc", "close"),
            ],
        )));
        text
    };

    // The borders, above the status line.
    let above = usize::from(screen.height.saturating_sub(1));
    let qr = status
        .pair
        .as_ref()
        .filter(|p| status.enabled && now_ms() < p.expires_ms)
        .map(|p| p.url.as_str())
        .and_then(phone::qr_lines);
    let fit = |text: &[Line]| -> Vec<String> {
        qr.clone()
            .filter(|code| {
                let fits_width = code.first().is_some_and(|l| width(l) <= room);
                fits_width && code.len() + text.len() + 2 <= above
            })
            .unwrap_or_default()
    };
    // Drop the second address before the code.
    let mut text = build(true);
    let mut code = fit(&text);
    if code.is_empty() && status.alt_url.is_some() {
        let short = build(false);
        let short_code = fit(&short);
        if !short_code.is_empty() {
            text = short;
            code = short_code;
        }
    }
    // Black on white whatever the theme, as cameras expect.
    let ink = Style::default()
        .fg(Color::Indexed(16))
        .bg(Color::Indexed(231));
    let mut lines: Vec<Line> = code
        .into_iter()
        .map(|l| Line::from(Span::styled(l, ink)))
        .collect();
    lines.extend(text);

    let title = if status.enabled { "on" } else { "off" };
    let title = format!(" phone view: {title} ");
    let widest = lines.iter().map(Line::width).max().unwrap_or(0);
    let columns = widest.max(width(&title)) + 4;
    let columns = u16::try_from(columns).unwrap_or(u16::MAX).min(screen.width);
    let height = u16::try_from(lines.len() + 2)
        .unwrap_or(u16::MAX)
        .min(screen.height.saturating_sub(1));
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + screen.height.saturating_sub(height + 1) / 2,
        columns,
        height,
    );
    let block = overlay_block(&theme)
        .title(title)
        .padding(Padding::horizontal(1));
    f.render_widget(Clear, area);
    f.render_widget(Paragraph::new(lines).block(block), area);
}

/// The paired devices, one per row, with the one selected highlighted.
pub(super) fn draw_phone_devices(f: &mut Frame, app: &App, selected: usize) {
    let theme = app.theme();
    let screen = f.area();
    let devices = app.web.as_ref().map_or(&[][..], |w| &w.devices[..]);
    let now = now_ms();
    let items: Vec<ListItem> = devices
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let access = if d.reply { "reply" } else { "read" };
            let text = format!(
                " {} {} {access} {} ",
                printable(&d.name),
                printable(&d.id),
                ago(now, d.last_seen_ms)
            );
            let item = ListItem::new(text);
            if i == selected {
                item.style(menu_highlight(&theme))
            } else {
                item
            }
        })
        .collect();
    let empty = items.is_empty();
    let keys = hints(
        &theme,
        &[
            ("j/k", "move"),
            ("x", "revoke"),
            ("X", "revoke all"),
            ("esc", "back"),
        ],
    );
    let rows = if empty { 2 } else { items.len() + 1 };
    let rows = u16::try_from(rows).unwrap_or(u16::MAX);
    let columns = screen.width.min(60);
    let height = (rows + 2).min(screen.height.saturating_sub(1));
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + screen.height.saturating_sub(height + 1) / 2,
        columns,
        height,
    );
    let block = overlay_block(&theme).title(" paired devices ");
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    let (list, foot) = (
        Rect::new(
            inner.x,
            inner.y,
            inner.width,
            inner.height.saturating_sub(1),
        ),
        Rect::new(
            inner.x,
            inner.y + inner.height.saturating_sub(1),
            inner.width,
            1,
        ),
    );
    if empty {
        f.render_widget(Paragraph::new("no paired devices"), list);
    } else {
        let mut state = ListState::default().with_selected(Some(selected));
        f.render_stateful_widget(List::new(items), list, &mut state);
    }
    f.render_widget(Paragraph::new(Line::from(keys)), foot);
}

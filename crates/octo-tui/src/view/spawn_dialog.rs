//! The new agent dialog and the split picker.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Clear, List, ListItem, ListState, Padding, Paragraph};

use super::dialogs::{menu_highlight, overlay_block};
use super::labels::display_name;
use super::text::{tilde, truncate, truncate_start, width};
use crate::app::{App, SplitChoice};
use crate::review;
use crate::spawn::{Field, SpawnForm, suggest_name};
use crate::split::Dir;

/// Columns of the new agent form's labels.
const SPAWN_LABEL: usize = 10;
/// Same, when the task is a note on issues.
const NOTE_LABEL: usize = 17;
/// Most rows of the task shown at once.
const TASK_ROWS: usize = 6;

/// The new agent form in at most `height` rows of `width` columns. When short,
/// the blank rows go first, then the fields without the focus.
pub(super) fn spawn_form_lines(
    app: &App,
    form: &SpawnForm,
    width: usize,
    height: usize,
) -> Vec<Line<'static>> {
    let theme = app.theme();
    let issues = !form.issues.is_empty();
    let label_width = if issues { NOTE_LABEL } else { SPAWN_LABEL };
    let room = width.saturating_sub(label_width);
    let focused = |field: Field| form.field == field;
    let cursor = |field: Field| if focused(field) { "▏" } else { "" };
    let muted = Style::default().fg(theme.muted);

    // A column is kept free for the cursor.
    let task = review::wrap(&form.task, room.saturating_sub(1));
    let first = task.len().saturating_sub(TASK_ROWS);
    let mut task: Vec<Vec<Span>> = task
        .into_iter()
        .skip(first)
        .map(|row| vec![Span::raw(row)])
        .collect();
    if let Some(last) = task.last_mut() {
        last.push(Span::raw(cursor(Field::Task)));
    }

    // Scrolled sideways just far enough to show the chosen agent.
    let chips: Vec<String> = app.profiles.iter().map(|p| format!(" {p} ")).collect();
    let chosen = form.profile.min(chips.len().saturating_sub(1));
    let mut start = 0;
    while start < chosen
        && chips[start..=chosen]
            .iter()
            .map(|c| self::width(c))
            .sum::<usize>()
            > room
    {
        start += 1;
    }
    let agents: Vec<Span> = chips
        .into_iter()
        .enumerate()
        .skip(start)
        .map(|(i, chip)| {
            if i == chosen {
                Span::styled(chip, menu_highlight(&theme))
            } else {
                Span::raw(chip)
            }
        })
        .collect();

    let fit = |s: &str| truncate_start(s, room.saturating_sub(1));
    let name = match &form.name {
        Some(name) if !name.trim().is_empty() => {
            vec![Span::raw(fit(name)), Span::raw(cursor(Field::Name))]
        }
        _ => match suggest_name(&form.task) {
            // Typing adds to the suggestion, but replaces the profile name.
            Some(name) if form.name.is_none() => vec![
                Span::styled(fit(&name), muted),
                Span::raw(cursor(Field::Name)),
            ],
            suggested => {
                let fallback = suggested
                    .or_else(|| app.profiles.get(form.profile).cloned())
                    .unwrap_or_default();
                vec![
                    Span::raw(cursor(Field::Name)),
                    Span::styled(fit(&fallback), muted),
                ]
            }
        },
    };

    let home = app.home.as_deref();
    let folder = match &form.folder {
        Some(folder) if !folder.trim().is_empty() => {
            vec![
                Span::raw(fit(&tilde(home, folder))),
                Span::raw(cursor(Field::Folder)),
            ]
        }
        edited => {
            let default = form.default_folder.as_deref().unwrap_or_default();
            let default = Span::styled(fit(&tilde(home, default)), muted);
            // Typing adds to the default, but replaces a cleared one.
            let cursor = Span::raw(cursor(Field::Folder));
            match edited {
                None => vec![default, cursor],
                Some(_) => vec![cursor, default],
            }
        }
    };

    let worktree = match form.worktree {
        _ if issues => "[x] required",
        true => "[x] on",
        false => "[ ] off",
    };

    let mut fields = [
        (
            Field::Task,
            if issues { "note (optional)" } else { "task" },
            task,
        ),
        (Field::Agent, "agent", vec![agents]),
        (Field::Name, "name", vec![name]),
        (Field::Folder, "folder", vec![folder]),
        (Field::Worktree, "worktree", vec![vec![Span::raw(worktree)]]),
    ]
    .to_vec();
    // An agent started on an issue is named after it.
    fields.retain(|(f, _, _)| !issues || *f != Field::Name);
    let rows = |fields: &[(Field, &str, Vec<Vec<Span>>)]| {
        fields.iter().map(|(_, _, rows)| rows.len()).sum::<usize>()
    };
    let spaced = rows(&fields) + fields.len() - 1 <= height;
    for field in [
        Field::Worktree,
        Field::Name,
        Field::Folder,
        Field::Agent,
        Field::Task,
    ] {
        if rows(&fields) > height && !focused(field) {
            fields.retain(|(f, _, _)| *f != field);
        }
    }

    let mut lines = Vec::new();
    for (field, label, rows) in fields {
        if spaced && !lines.is_empty() {
            lines.push(Line::default());
        }
        let style = if focused(field) {
            Style::default().fg(theme.accent).bold()
        } else {
            Style::default()
        };
        for (i, row) in rows.into_iter().enumerate() {
            let label = if i == 0 { label } else { "" };
            let mut spans = vec![Span::styled(format!("{label:<label_width$}"), style)];
            spans.extend(row);
            lines.push(Line::from(spans));
        }
    }
    // Only a focused task can still be too tall: its end stays.
    lines.split_off(lines.len().saturating_sub(height))
}

/// `Start from #142, #150`
pub(super) fn issues_title(issues: &[u64]) -> String {
    let numbers: Vec<String> = issues.iter().map(|n| format!("#{n}")).collect();
    format!("Start from {}", numbers.join(", "))
}

pub(super) fn draw_spawn_dialog(f: &mut Frame, app: &App, form: &SpawnForm) {
    let mut screen = f.area();
    screen.height = screen.height.saturating_sub(1);
    let columns = 64.min(screen.width);
    let title = match form.split {
        _ if !form.issues.is_empty() => {
            let room = usize::from(columns).saturating_sub(4);
            format!(" {} ", truncate(&issues_title(&form.issues), room))
        }
        None => " new agent ".to_owned(),
        Some((_, Dir::Right)) => " new agent · split right ".to_owned(),
        Some((_, Dir::Down)) => " new agent · split down ".to_owned(),
    };
    let block = overlay_block(&app.theme())
        .title(title)
        .padding(Padding::horizontal(1));
    let width = block.inner(Rect::new(0, 0, columns, 3)).width;
    let lines = spawn_form_lines(
        app,
        form,
        width.into(),
        screen.height.saturating_sub(2).into(),
    );
    let height = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2)
        .min(screen.height);
    let area = Rect::new(
        screen.x + (screen.width - columns) / 2,
        screen.y + (screen.height - height) / 2,
        columns,
        height,
    );
    let inner = block.inner(area);
    f.render_widget(Clear, area);
    f.render_widget(block, area);
    f.render_widget(Paragraph::new(lines), inner);
}

pub(super) fn draw_split_menu(f: &mut Frame, app: &App, dir: Dir, selected: usize) {
    let choices = app.split_choices();
    let height = u16::try_from(choices.len())
        .unwrap_or(u16::MAX)
        .saturating_add(2);
    let width = 36;
    let screen = f.area();
    let area = Rect::new(
        screen.x + screen.width.saturating_sub(width) / 2,
        screen.y + screen.height.saturating_sub(height) / 2,
        width,
        height,
    )
    .intersection(screen);
    let items: Vec<ListItem> = choices
        .iter()
        .enumerate()
        .map(|(i, choice)| {
            let label = match *choice {
                SplitChoice::Pane(id) => app
                    .panes
                    .iter()
                    .find(|p| p.info.id == id)
                    .map_or_else(String::new, |p| display_name(&p.info)),
                SplitChoice::New(profile) => {
                    format!(
                        "new {}",
                        app.profiles.get(profile).map_or("", String::as_str)
                    )
                }
            };
            ListItem::new(Line::from(vec![
                Span::raw(format!(" {} ", i + 1)).fg(app.theme().muted),
                Span::raw(label),
            ]))
        })
        .collect();
    let title = match dir {
        Dir::Right => " split right ",
        Dir::Down => " split down ",
    };
    let list = List::new(items)
        .block(overlay_block(&app.theme()).title(title))
        .highlight_style(menu_highlight(&app.theme()));
    let mut state = ListState::default().with_selected(Some(selected));
    f.render_widget(Clear, area);
    f.render_stateful_widget(list, area, &mut state);
}

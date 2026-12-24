//! The welcome screen of an empty workspace.

use octo_protocol::GithubStatus;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Style, Stylize};
use ratatui::text::Line;
use ratatui::widgets::{Block, Paragraph};

use super::spawn_dialog::{issues_title, spawn_form_lines};
use super::text::{fit_line, tilde, truncate, truncate_start, width};
use crate::app::App;
use crate::logo;

/// Widest the welcome screen's new agent form gets.
const WELCOME_COLUMNS: u16 = 60;

pub(super) const TAGLINE: &str = "many arms, one terminal";

/// What an empty workspace shows: the logo, where you are and what isn't
/// ready, then either the agent list or how to open it. When rows run out the
/// blank ones go first, then the logo, tagline, info row and problem row.
pub(super) fn draw_welcome(f: &mut Frame, app: &App, main: Rect) {
    let theme = app.theme();
    let style = Style::default().fg(theme.text).bg(theme.base);
    f.render_widget(Block::default().style(style), main);

    let muted = |s: String| Line::from(s).fg(theme.muted);
    let no_profiles = || Line::from("The server offers no agent profiles.");
    // The body is a heading over the new agent form (if open) or a footer.
    let column = main.width.min(WELCOME_COLUMNS);
    let (head, form, footer) = match &app.spawn {
        Some(form) if !app.profiles.is_empty() => (
            if form.issues.is_empty() {
                Line::from("start an agent").bold()
            } else {
                let room = usize::from(column);
                Line::from(truncate(&issues_title(&form.issues), room)).bold()
            },
            spawn_form_lines(app, form, column.into(), main.height.into()),
            Vec::new(),
        ),
        _ if app.profiles.is_empty() => (no_profiles(), Vec::new(), Vec::new()),
        _ => (
            Line::from("press enter to start an agent").bold(),
            Vec::new(),
            vec![muted(format!(
                "{p} c new agent  {p} d detach",
                p = app.prefix
            ))],
        ),
    };

    let rows = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
    let form_rows = rows(form.len());
    let info = launch_line(app, main.width.into());
    let problem = launch_problem(app).map(|line| fit_line(line, main.width.into()));

    // The heading, form and footer come first; the rest takes what is left.
    let body = form_rows.saturating_add(1 + rows(footer.len()));
    let mut left = main.height.saturating_sub(body);
    let mut take = |wanted: bool, n: u16| {
        let fits = wanted && n <= left;
        if fits {
            left -= n;
        }
        fits
    };
    let show_problem = take(problem.is_some(), 1);
    let show_info = take(info.is_some(), 1) && (show_problem || problem.is_none());
    let tagline =
        take(true, 1) && (show_info || info.is_none()) && (show_problem || problem.is_none());
    let logo = tagline && logo::WIDTH <= main.width && take(true, logo::HEIGHT);
    // Blank lines set the logo, the header rows and the form or footer apart.
    let logo_gap = take(logo, 1);
    let head_gap = take(tagline || show_info || show_problem, 1);
    let gap = take(!form.is_empty() || !footer.is_empty(), 1);

    let logo_rows = if logo {
        logo::HEIGHT + u16::from(logo_gap)
    } else {
        0
    };
    let total = body
        .saturating_add(logo_rows)
        .saturating_add(u16::from(tagline))
        .saturating_add(u16::from(show_info))
        .saturating_add(u16::from(show_problem))
        .saturating_add(u16::from(head_gap))
        .saturating_add(u16::from(gap));

    let mut y = main.y + main.height.saturating_sub(total) / 2;
    let line = |f: &mut Frame, y: u16, line: Line| {
        let area = Rect::new(main.x, y, main.width, 1).intersection(main);
        f.render_widget(Paragraph::new(line).centered(), area);
    };
    if logo {
        // Centered as one block: the lines differ in length.
        let x = main.x + (main.width - logo::WIDTH) / 2;
        let area = Rect::new(x, y, logo::WIDTH, logo::HEIGHT).intersection(main);
        let art = logo::lines(app.frame, app.animations, &theme);
        f.render_widget(Paragraph::new(art), area);
        y += logo_rows;
    }
    if tagline {
        line(f, y, muted(TAGLINE.into()));
        y += 1;
    }
    for (text, shown) in [(info, show_info), (problem, show_problem)] {
        if let Some(text) = text.filter(|_| shown) {
            line(f, y, text);
            y += 1;
        }
    }
    y += u16::from(head_gap);

    // On a tiny screen the form keeps its rows before the heading.
    if main.height > form_rows {
        line(f, y, head);
        y += 1;
    }
    y += u16::from(gap);
    if !form.is_empty() {
        let x = main.x + (main.width - column) / 2;
        let area = Rect::new(x, y, column, form_rows).intersection(main);
        f.render_widget(Paragraph::new(form), area);
    }
    for text in footer {
        line(f, y, text);
        y = y.saturating_add(1);
    }
}

/// `~/code/octo · ⎇ master · 3 changed · 4 issues (Ctrl-B I)`: the folder a
/// new agent starts in, and what the daemon has said about it so far.
pub(super) fn launch_line(app: &App, width: usize) -> Option<Line<'static>> {
    let cwd = match &app.launch {
        Some(launch) => launch.cwd.clone(),
        None => app.default_folder()?,
    };
    let repo = app.launch.as_ref().and_then(|l| l.repo.as_ref());
    let branch = repo
        .and_then(|r| r.branch.as_deref())
        .map(|b| format!(" · ⎇ {b}"))
        .unwrap_or_default();
    let changed = match repo.map_or(0, |r| r.changed) {
        0 => String::new(),
        n => format!(" · {n} changed"),
    };
    let issues = match app.launch.as_ref().and_then(|l| l.github.as_ref()) {
        Some(&GithubStatus::OpenIssues(n)) if n > 0 => {
            // The daemon stops counting at 100.
            let count = if n >= 100 {
                "100+".to_owned()
            } else {
                n.to_string()
            };
            let s = if n == 1 { "" } else { "s" };
            format!(" · {count} issue{s} ({} I)", app.prefix)
        }
        _ => String::new(),
    };

    let folder = tilde(app.home.as_deref(), &cwd);
    let mut tail = format!("{branch}{changed}{issues}");
    for shorter in [format!("{branch}{changed}"), branch.clone()] {
        if self::width(&folder) + self::width(&tail) > width {
            tail = shorter;
        }
    }
    let room = width.saturating_sub(self::width(&tail));
    let text = if room >= 2 {
        format!("{}{tail}", truncate_start(&folder, room))
    } else {
        truncate(&format!("{folder}{tail}"), width)
    };
    Some(Line::from(text).fg(app.theme().muted))
}

/// The first thing that would keep an agent, or what the welcome screen
/// offers, from working.
pub(super) fn launch_problem(app: &App) -> Option<Line<'static>> {
    let launch = app.launch.as_ref()?;
    let repo = launch.repo.as_ref();
    // Only the agent about to be started is worth a warning.
    let missing = app
        .spawn
        .as_ref()
        .and_then(|form| app.profiles.get(form.profile))
        .filter(|p| repo.is_some_and(|r| r.missing_profiles.contains(p)));
    let text = if repo.is_some_and(|r| r.git_missing) {
        "git is not installed".to_owned()
    } else if let Some(profile) = missing {
        format!("the command for {profile} is not installed")
    } else {
        match launch.github {
            Some(GithubStatus::NotInstalled) => "gh is not installed".to_owned(),
            Some(GithubStatus::NotLoggedIn) => "gh is not logged in: run gh auth login".to_owned(),
            _ => return None,
        }
    };
    Some(Line::from(text).fg(app.theme().warn))
}

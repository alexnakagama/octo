//! octo's interactive frontend. Talks to the daemon only through
//! `octo-client`; renders pane mirrors with ratatui.

mod age;
mod app;
mod away;
mod board;
mod cards;
mod catch_up;
mod clipboard;
mod commands;
mod diff;
mod files;
mod frame_gate;
mod help;
mod highlight;
pub mod icons;
mod issues;
mod keys;
mod link;
mod logo;
mod mirror;
mod notify;
mod palette;
mod phone;
mod review;
mod search;
mod select;
mod spawn;
mod split;
mod status;
mod subagents;
mod summary;
mod theme;
mod toast;
mod todo;
mod usage;
mod view;
mod widget;

pub use age::age_label;
pub use app::{DiffSplit, Prefix, SIDEBAR_MAX, SIDEBAR_MIN, SIDEBAR_WIDTH, SidebarOrder};
pub use icons::{IconSet, IconStyle, ProfileIcon};
pub use notify::NotifyStyle;
pub use ratatui::style::Color;
pub use theme::{NamedTheme, Theme};
pub use todo::count as todo_count;
pub use view::pr_label;

use std::future::Future;
use std::io::{self, Write};
use std::pin::Pin;
use std::time::{Duration, Instant};

use octo_client::{ClientError, Connection, MsgReader, Welcome};
use octo_protocol::ServerMsg;
use ratatui::crossterm::cursor::SetCursorStyle;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyEventKind, KeyboardEnhancementFlags, PopKeyboardEnhancementFlags,
    PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::supports_keyboard_enhancement;
use ratatui::layout::Rect;
use tokio::sync::mpsc;
use tokio::task::{JoinHandle, JoinSet};

use crate::app::{Action, App};
use crate::frame_gate::FrameGate;

/// Frame interval for animations (spinner) and flash expiry.
const TICK: Duration = Duration::from_millis(100);
/// Max server messages applied before redrawing, so floods don't starve input.
const MAX_BATCH: usize = 512;
/// The shortest time between two redraws caused by server messages (60 a
/// second). Anything else redraws at once.
const MIN_FRAME_GAP: Duration = Duration::from_micros(16_667);
/// How long one attempt to reconnect may take.
const RETRY_TIMEOUT: Duration = Duration::from_secs(15);
/// The longest wait between two attempts, in seconds.
const MAX_BACKOFF: u64 = 10;

/// One attempt to reach the daemon again.
pub type Reconnect = Box<
    dyn Fn() -> Pin<Box<dyn Future<Output = Result<(Connection, Welcome), ClientError>> + Send>>
        + Send,
>;

/// What the UI needs to know when the daemon is on another machine.
pub struct RemoteOptions {
    pub host: String,
    /// The home directory there.
    pub home: String,
    pub reconnect: Reconnect,
}

/// See [`TuiOptions::save_theme`].
type SaveTheme = Box<dyn Fn(&str) -> Result<(), String> + Send>;

/// See [`TuiOptions::load_themes`].
type LoadThemes = Box<dyn Fn() -> Result<Vec<NamedTheme>, String> + Send>;

/// See [`TuiOptions::save_sidebar_width`].
type SaveSidebarWidth = Box<dyn Fn(u16) -> Result<(), String> + Send>;

pub struct TuiOptions {
    /// Working directory for agents started from this client.
    pub cwd: Option<String>,
    /// How to tell the user that a pane is waiting.
    pub notify: NotifyStyle,
    /// The key that starts an octo command.
    pub prefix: Prefix,
    /// Capture the mouse for the whole session.
    pub mouse: bool,
    /// Draw the status line with Nerd Font arrows.
    pub nerd_font: bool,
    /// Color the code in diffs by syntax.
    pub diff_highlight: bool,
    pub diff_split: DiffSplit,
    /// Whether a state change makes the agent glow for a moment.
    pub animations: bool,
    /// Minutes away after which the list of what happened opens; 0 is never.
    pub away_digest_min: u32,
    /// How the sidebar orders the agents at startup.
    pub sidebar_order: SidebarOrder,
    /// Columns of the full sidebar at startup.
    pub sidebar_width: u16,
    /// Colors of the UI chrome.
    pub theme: NamedTheme,
    /// The user's own themes, offered after the presets.
    pub themes: Vec<NamedTheme>,
    /// Icons drawn next to a pane's name, by agent profile.
    pub icons: IconSet,
    /// Keeps the theme of this name for future sessions; the error is shown to
    /// the user. The client itself never touches files.
    pub save_theme: SaveTheme,
    /// Reads the custom themes again, each time the theme picker opens.
    pub load_themes: LoadThemes,
    /// Keeps the sidebar's width for future sessions, like `save_theme`.
    pub save_sidebar_width: SaveSidebarWidth,
    /// Set for a daemon on another machine: a lost connection is then
    /// retried instead of ending the UI.
    pub remote: Option<RemoteOptions>,
}

/// Why the TUI stopped.
#[derive(Debug)]
pub enum Exit {
    Detached,
    ServerClosed,
    /// Reconnecting can't work until the user fixes something.
    Refused(ClientError),
}

/// What a failed attempt to reconnect means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    Retry,
    /// The daemon was stopped: the session is over.
    ServerClosed,
    Refused,
}

fn sort_failure(error: &ClientError) -> Failure {
    match error {
        ClientError::NotRunning => Failure::ServerClosed,
        ClientError::Rejected(_) | ClientError::RemoteMissing | ClientError::RemoteTooOld => {
            Failure::Refused
        }
        _ => Failure::Retry,
    }
}

/// The wait before attempt `attempt`, counted from 0.
fn backoff(attempt: u32) -> Duration {
    let secs = 1u64.checked_shl(attempt).unwrap_or(MAX_BACKOFF);
    Duration::from_secs(secs.min(MAX_BACKOFF))
}

type Attempts = JoinSet<Result<(Connection, Welcome), ClientError>>;

fn retry(attempts: &mut Attempts, reconnect: &Reconnect, attempt: u32) {
    let connect = reconnect();
    attempts.spawn(async move {
        tokio::time::sleep(backoff(attempt)).await;
        tokio::time::timeout(RETRY_TIMEOUT, connect)
            .await
            .unwrap_or_else(|_| Err(ClientError::Ssh("timed out".to_owned())))
    });
}

/// Server reads aren't cancel-safe; give them their own task.
fn read_server(mut reader: MsgReader) -> (JoinHandle<()>, mpsc::Receiver<ServerMsg>) {
    let (tx, rx) = mpsc::channel(1024);
    let task = tokio::spawn(async move {
        while let Ok(Some(msg)) = reader.recv().await {
            if tx.send(msg).await.is_err() {
                break;
            }
        }
    });
    (task, rx)
}

/// Restores the terminal however the TUI exits.
struct TerminalGuard {
    keyboard_enhanced: bool,
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let mut out = io::stdout();
        if self.keyboard_enhanced {
            let _ = execute!(out, PopKeyboardEnhancementFlags);
        }
        let _ = execute!(
            out,
            SetCursorStyle::DefaultUserShape,
            DisableMouseCapture,
            DisableBracketedPaste
        );
        ratatui::restore();
    }
}

pub async fn run(conn: Connection, welcome: Welcome, opts: TuiOptions) -> io::Result<Exit> {
    let (reader, writer) = conn.into_split();
    let mut terminal = ratatui::try_init()?;
    let keyboard_enhanced = supports_keyboard_enhancement().unwrap_or(false);
    let _guard = TerminalGuard { keyboard_enhanced };
    execute!(io::stdout(), EnableBracketedPaste)?;
    if opts.mouse {
        execute!(io::stdout(), EnableMouseCapture)?;
    }
    if keyboard_enhanced {
        // Lets us tell Shift+Enter from Enter, among others.
        execute!(
            io::stdout(),
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )?;
    }

    // Terminal input is blocking; read it on its own thread.
    let (input_tx, mut input_rx) = mpsc::channel::<Event>(256);
    std::thread::Builder::new()
        .name("octo-input".into())
        .spawn(move || {
            while let Ok(ev) = event::read() {
                if input_tx.blocking_send(ev).is_err() {
                    break;
                }
            }
        })?;

    let (mut server_task, mut server_rx) = read_server(reader);
    // `None` while the connection is down.
    let mut writer = Some(writer);
    let mut attempts = Attempts::new();
    let mut attempt = 0;

    let mut app = App::new(welcome, opts.cwd, opts.prefix, opts.mouse);
    app.sidebar_order = opts.sidebar_order;
    app.sidebar_width = opts.sidebar_width;
    app.saved_theme = opts.theme.theme;
    app.saved_theme_name = opts.theme.name;
    app.custom_themes = opts.themes;
    app.nerd_font = opts.nerd_font;
    app.diff_highlight = opts.diff_highlight;
    app.diff_split = opts.diff_split;
    app.animations = opts.animations;
    app.icons = opts.icons;
    let reconnect = opts.remote.map(|remote| {
        app.host = Some(remote.host);
        app.home = Some(remote.home).filter(|home| !home.is_empty());
        remote.reconnect
    });
    app.open_away_at_startup(opts.away_digest_min);
    // The shape the real terminal's cursor has now.
    let mut cursor_style = vt100::CursorStyle::Default;
    let mut tick = tokio::time::interval(TICK);
    let mut frames = FrameGate::new(MIN_FRAME_GAP);
    let exit = 'main: loop {
        let size = terminal.size()?;
        let areas = view::layout(
            Rect::new(0, 0, size.width, size.height),
            app.sidebar_cols(),
            app.show_bar(),
        );
        app.overview_cols = view::overview_cols(&app, Rect::new(0, 0, size.width, size.height));
        app.preview_size = view::pr_preview_size(Rect::new(0, 0, size.width, size.height));
        app.help_bounds = view::help_bounds(&app, Rect::new(0, 0, size.width, size.height));
        let tiles = view::tile_areas(&app, areas.main);
        let sizes = tiles
            .iter()
            .map(|&(pane, _, term)| octo_protocol::PaneSize {
                pane,
                size: octo_protocol::Size::clamped(term.height, term.width),
            })
            .collect();
        let mut actions: Vec<Action> = app
            .set_sizes(areas.term_size(), sizes)
            .into_iter()
            .collect();
        let now = Instant::now();
        if frames.due(now) {
            let wanted = app.cursor_style();
            if wanted != cursor_style {
                execute!(io::stdout(), widget::set_cursor_style(wanted))?;
                cursor_style = wanted;
            }
            terminal.draw(|f| view::draw(f, &app))?;
            frames.drawn(now);
        }
        let deadline = frames.deadline();

        let focused = app.focused();
        let mut lost = false;
        tokio::select! {
            ev = input_rx.recv() => { frames.request_now(); match ev {
                Some(Event::Key(key)) if key.kind != KeyEventKind::Release => {
                    actions.extend(app.on_key(key));
                }
                Some(Event::Paste(text)) => actions.extend(app.on_paste(text)),
                Some(Event::Mouse(mouse)) => {
                    let screen = Rect::new(0, 0, size.width, size.height);
                    let target = view::hit(&app, screen, mouse.column, mouse.row);
                    actions.extend(app.on_mouse(mouse, target));
                }
                Some(_) => {}
                None => break 'main Exit::Detached,
            }
            actions.extend(app.seen_since(focused));
            }
            msg = server_rx.recv(), if writer.is_some() => {
                if let Some(msg) = msg {
                    frames.request();
                    app.on_server(msg);
                    for _ in 0..MAX_BATCH {
                        match server_rx.try_recv() {
                            Ok(msg) => app.on_server(msg),
                            Err(_) => break,
                        }
                    }
                } else {
                    frames.request_now();
                    lost = true;
                }
            }
            Some(outcome) = attempts.join_next() => {
                frames.request_now();
                let outcome = outcome.unwrap_or_else(|e| Err(io::Error::other(e).into()));
                match outcome {
                    Ok((conn, welcome)) => {
                        let (reader, new_writer) = conn.into_split();
                        (server_task, server_rx) = read_server(reader);
                        writer = Some(new_writer);
                        app.resync(welcome);
                    }
                    Err(error) => match (sort_failure(&error), &reconnect) {
                        (Failure::Retry, Some(reconnect)) => {
                            app.go_offline(error.to_string());
                            attempt += 1;
                            retry(&mut attempts, reconnect, attempt);
                        }
                        (Failure::Refused, _) => break 'main Exit::Refused(error),
                        _ => break 'main Exit::ServerClosed,
                    },
                }
            }
            _ = tick.tick() => {
                frames.request_now();
                app.tick();
            }
            // Only wakes the loop: the waiting draw is due on the next pass.
            // The expression is evaluated even when the branch is disabled.
            _ = tokio::time::sleep_until(deadline.unwrap_or(now).into()), if deadline.is_some() => {}
        }

        actions.extend(app.take_actions());
        for action in actions {
            match action {
                // Dropped while offline: sent late, it could do harm.
                Action::Send(msg) => {
                    if !lost && let Some(writer) = writer.as_mut() {
                        lost = writer.send(&msg).await.is_err();
                    }
                }
                Action::SetMouseCapture(true) => execute!(io::stdout(), EnableMouseCapture)?,
                Action::SetMouseCapture(false) => execute!(io::stdout(), DisableMouseCapture)?,
                Action::Notify { title, body } => {
                    let bytes = notify::encode(opts.notify, &title, &body);
                    if !bytes.is_empty() {
                        let mut out = io::stdout();
                        out.write_all(&bytes)?;
                        out.flush()?;
                    }
                }
                Action::Copy(text) => clipboard::copy(text)?,
                Action::OpenLink(url) => {
                    if link::open(&url) {
                        app.set_flash("opening link");
                    } else {
                        clipboard::copy(url)?;
                        app.set_flash("no browser here: link copied");
                    }
                    frames.request_now();
                }
                Action::SaveTheme(name) => {
                    let result = (opts.save_theme)(&name);
                    app.theme_saved(&name, result);
                }
                Action::LoadThemes => app.themes_loaded((opts.load_themes)()),
                Action::SaveSidebarWidth(width) => {
                    let result = (opts.save_sidebar_width)(width);
                    app.sidebar_width_saved(result);
                }
                Action::Detach => break 'main Exit::Detached,
            }
        }
        if lost {
            let Some(reconnect) = &reconnect else {
                break 'main Exit::ServerClosed;
            };
            server_task.abort();
            writer = None;
            app.go_offline("connection lost".to_owned());
            frames.request_now();
            attempt = 0;
            retry(&mut attempts, reconnect, attempt);
        }
    };

    server_task.abort();
    Ok(exit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconnect_backs_off_up_to_ten_seconds() {
        let waits: Vec<u64> = (0..6).map(|n| backoff(n).as_secs()).collect();
        assert_eq!(waits, [1, 2, 4, 8, 10, 10]);
        assert_eq!(backoff(u32::MAX).as_secs(), 10);
    }

    #[test]
    fn reconnect_errors_are_sorted() {
        let cases = [
            (ClientError::NotRunning, Failure::ServerClosed),
            (ClientError::Rejected("no".into()), Failure::Refused),
            (ClientError::RemoteMissing, Failure::Refused),
            (ClientError::RemoteTooOld, Failure::Refused),
            (ClientError::Ssh("unreachable".into()), Failure::Retry),
            (ClientError::Closed, Failure::Retry),
        ];
        for (error, expected) in cases {
            assert_eq!(sort_failure(&error), expected, "{error}");
        }
    }
}

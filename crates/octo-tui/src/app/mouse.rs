//! Mouse events.

use std::time::Instant;

use octo_protocol::{ClientMsg, PaneId, WorkspaceId};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use super::App;
use super::modes::{Action, MenuFor, Mode};
use super::sidebar::{SidebarDrag, SidebarOrder};
use crate::keys;
use crate::link;
use crate::select::Selection;
use crate::view::Target;

/// Lines scrolled per wheel notch.
const WHEEL_LINES: isize = 3;

/// A drag in the workspace bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkspaceDrag {
    /// The workspace being dragged.
    pub workspace: WorkspaceId,
    /// The workspace whose place it would take if released now.
    pub over: Option<WorkspaceId>,
    /// Whether releasing opens its menu: it was already current when pressed
    /// and the pointer has not left its entry.
    pub(super) menu: bool,
}

/// The message for a mouse event passed on to a program. Only a press can
/// answer an agent: the release may belong to the click that focused it.
fn mouse_input(kind: MouseEventKind, pane: PaneId, data: Vec<u8>) -> ClientMsg {
    match kind {
        MouseEventKind::Down(_) => ClientMsg::Input { pane, data },
        _ => ClientMsg::Pointer { pane, data },
    }
}

impl App {
    /// Handles a mouse event already resolved to a [`Target`] by `view::hit`.
    /// Left presses focus tiles, toggle zoom and pick overview rows; right
    /// presses open the menu of a workspace or agent, whose selection follows the pointer.
    pub fn on_mouse(&mut self, ev: MouseEvent, target: Option<Target>) -> Vec<Action> {
        if self.offline.is_some() {
            return Vec::new();
        }
        // A drag in progress is ours: the program under the pointer must not
        // see it.
        if let Some(actions) = self.on_selecting(&ev) {
            return actions;
        }
        if let Some(actions) = self.on_link(&ev, target) {
            return actions;
        }
        if let Some(resize) = self.sidebar_resize {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    self.sidebar_press = None;
                    self.drag_sidebar_edge(resize, ev.column);
                    return Vec::new();
                }
                MouseEventKind::Up(_) => {
                    let width = self.end_sidebar_resize();
                    return width.map(Action::SaveSidebarWidth).into_iter().collect();
                }
                // The release was lost; this press starts over.
                MouseEventKind::Down(_) => {
                    self.end_sidebar_resize();
                }
                _ => return Vec::new(),
            }
        }
        // The card being replied to must stay the selected one.
        if self.reply.is_some() {
            return Vec::new();
        }
        if self.mode == Mode::PrPreview {
            let lines = WHEEL_LINES;
            match ev.kind {
                MouseEventKind::ScrollUp => self.scroll_pr_preview(-lines),
                MouseEventKind::ScrollDown => self.scroll_pr_preview(lines),
                _ => {}
            }
            return Vec::new();
        }
        if self.mode == Mode::CatchUp {
            let lines = WHEEL_LINES;
            match ev.kind {
                MouseEventKind::ScrollUp => self.scroll_catch_up(-lines),
                MouseEventKind::ScrollDown => self.scroll_catch_up(lines),
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Files { selected } = self.mode {
            match ev.kind {
                MouseEventKind::ScrollUp => self.files_move(selected, -1),
                MouseEventKind::ScrollDown => self.files_move(selected, 1),
                MouseEventKind::Down(_) if target == Some(Target::FilesOutside) => {
                    self.mode = Mode::Normal;
                }
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Board { selected } = self.mode {
            let selected = self.board_selected(selected);
            match ev.kind {
                MouseEventKind::ScrollUp => self.board_move(selected, 0, -1),
                MouseEventKind::ScrollDown => self.board_move(selected, 0, 1),
                MouseEventKind::Down(MouseButton::Left) => {
                    if let Some(Target::BoardCard(id)) = target {
                        self.show(id);
                        self.mode = Mode::Normal;
                    }
                }
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Away { selected } = self.mode {
            match ev.kind {
                MouseEventKind::ScrollUp => self.away_move(selected, -1),
                MouseEventKind::ScrollDown => self.away_move(selected, 1),
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Help { scroll } = self.mode {
            match ev.kind {
                MouseEventKind::ScrollUp => self.scroll_help(scroll, -WHEEL_LINES),
                MouseEventKind::ScrollDown => self.scroll_help(scroll, WHEEL_LINES),
                MouseEventKind::Down(_) if target == Some(Target::HelpOutside) => {
                    self.mode = Mode::Normal;
                }
                _ => {}
            }
            return Vec::new();
        }
        if let Some((index, area)) = self.drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let width = u32::from(area.width.max(1));
                    let x = u32::from(ev.column.saturating_sub(area.x)).min(width);
                    let ratio = u16::try_from(x * 100 / width).unwrap_or(100);
                    if let Some(tree) = self.splits.as_mut() {
                        tree.set_ratio(index, ratio);
                    }
                }
                MouseEventKind::Up(_) => self.drag = None,
                _ => {}
            }
            return Vec::new();
        }
        if let Some(drag) = self.sidebar_drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let over = match target {
                        Some(Target::Sidebar(id))
                            if id != drag.pane && self.same_pin(drag.pane, id) =>
                        {
                            Some(id)
                        }
                        _ => None,
                    };
                    self.sidebar_drag = Some(SidebarDrag { over, ..drag });
                    return Vec::new();
                }
                MouseEventKind::Up(_) => {
                    self.sidebar_drag = None;
                    return match drag.over {
                        Some(to)
                            if self.can_sidebar_drag(drag.pane)
                                && self.can_sidebar_drag(to)
                                && self.same_pin(drag.pane, to) =>
                        {
                            vec![Action::Send(ClientMsg::MovePane {
                                pane: drag.pane,
                                to,
                            })]
                        }
                        _ => Vec::new(),
                    };
                }
                // The release was lost; this press starts over.
                MouseEventKind::Down(_) => self.sidebar_drag = None,
                _ => {}
            }
        }
        if let Some(drag) = self.workspace_drag {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => {
                    let (over, left) = match target {
                        Some(Target::Workspace(id)) if id == drag.workspace => (None, false),
                        Some(Target::Workspace(id)) => (Some(id), true),
                        _ => (None, true),
                    };
                    self.workspace_drag = Some(WorkspaceDrag {
                        over,
                        menu: drag.menu && !left,
                        ..drag
                    });
                    return Vec::new();
                }
                MouseEventKind::Up(_) => {
                    self.workspace_drag = None;
                    return self.drop_workspace(drag, target);
                }
                // The release was lost; this press starts over.
                MouseEventKind::Down(_) => self.workspace_drag = None,
                _ => {}
            }
        }
        if ev.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(Target::Divider { index, area }) = target
            && matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff)
        {
            self.drag = Some((index, area));
            return Vec::new();
        }
        if ev.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(Target::SidebarEdge { max }) = target
            && matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff)
        {
            return self.press_sidebar_edge(max, Instant::now());
        }
        if ev.kind == MouseEventKind::Down(MouseButton::Left)
            && let Some(Target::Toast(i)) = target
        {
            // The pane may have been closed since the toast appeared.
            if let Some(id) = self.toasts.remove(i).and_then(|t| t.pane)
                && self.workspace_of(id).is_some()
            {
                self.show(id);
            }
            return self.take_actions();
        }
        if let Some(actions) = self.on_wheel_or_passthrough(&ev, target) {
            return actions;
        }
        match ev.kind {
            MouseEventKind::Down(MouseButton::Left) => {}
            MouseEventKind::Down(MouseButton::Right) => return self.on_right_press(&ev, target),
            MouseEventKind::Moved | MouseEventKind::Drag(_) => {
                if let Mode::Menu { selected, .. } = &mut self.mode
                    && let Some(Target::MenuItem(i)) = target
                {
                    *selected = i;
                }
                return Vec::new();
            }
            _ => return Vec::new(),
        }
        if self.mode == Mode::Diff
            && let Some(Target::DiffFile(index)) = target
        {
            self.jump_to_file(index);
            return Vec::new();
        }
        if matches!(self.mode, Mode::Overview { .. }) {
            match target {
                Some(Target::OverviewRow(i)) => {
                    if let Some(&id) = self.overview_order().get(i) {
                        self.show(id);
                    }
                    self.mode = Mode::Normal;
                }
                Some(Target::OverviewOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Navigator { .. } = self.mode {
            match target {
                Some(Target::NavigatorRow(row)) => self.navigator_pick(row),
                Some(Target::NavigatorOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Menu { on, .. } = self.mode {
            match target {
                Some(Target::MenuItem(i)) => return self.menu_pick(on, i),
                Some(Target::MenuOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::ThemePick { .. } = self.mode {
            match target {
                Some(Target::ThemeRow(i)) => return self.apply_theme(i),
                Some(Target::ThemeOutside) => self.mode = Mode::Normal,
                _ => {}
            }
            return Vec::new();
        }
        if let Mode::Palette { .. } = self.mode {
            match target {
                Some(Target::PaletteRow(row)) => return self.palette_pick(row),
                Some(Target::PaletteOutside) => self.close_palette(),
                _ => {}
            }
            return Vec::new();
        }
        if !matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff) {
            return Vec::new();
        }
        // The current workspace's menu waits for the release: see
        // `drop_workspace`.
        if let Some(Target::Workspace(id)) = target {
            self.workspace_drag = Some(WorkspaceDrag {
                workspace: id,
                over: None,
                menu: id == self.current,
            });
        }
        let actions = match target {
            Some(Target::Workspace(id)) if id != self.current => {
                // Leaving scroll mode is queued by `switch_workspace`.
                self.switch_workspace(id);
                self.take_actions()
            }
            Some(Target::Header(id)) if self.focused == Some(id) => {
                self.zoomed = !self.zoomed;
                Vec::new()
            }
            Some(Target::Sidebar(id) | Target::Header(id) | Target::Term { pane: id, .. })
                if self.focused != Some(id) =>
            {
                let actions = if self.mode == Mode::Scroll {
                    self.leave_scroll()
                } else {
                    Vec::new()
                };
                self.show(id);
                actions
            }
            _ => Vec::new(),
        };
        self.start_selection(&ev, target);
        if let Some(Target::Sidebar(pane)) = target
            && self.can_sidebar_drag(pane)
        {
            self.sidebar_drag = Some(SidebarDrag { pane, over: None });
        }
        actions
    }

    /// Ctrl+click on a link opens it, even if the program under it uses the
    /// mouse; that program sees neither the press nor its release.
    /// `None` means the caller should go on.
    fn on_link(&mut self, ev: &MouseEvent, target: Option<Target>) -> Option<Vec<Action>> {
        if self.link_pressed {
            match ev.kind {
                MouseEventKind::Drag(MouseButton::Left) => return Some(Vec::new()),
                MouseEventKind::Up(MouseButton::Left) => {
                    self.link_pressed = false;
                    return Some(Vec::new());
                }
                // The release was lost; this press starts over.
                MouseEventKind::Down(_) => self.link_pressed = false,
                _ => {}
            }
        }
        if ev.kind != MouseEventKind::Down(MouseButton::Left)
            || !ev.modifiers.contains(KeyModifiers::CONTROL)
            || !matches!(self.mode, Mode::Normal | Mode::Scroll)
        {
            return None;
        }
        let Some(Target::Term { pane, col, row }) = target else {
            return None;
        };
        let entry = self.panes.iter().find(|p| p.info.id == pane)?;
        let url = link::at(entry.mirror.screen(), col, row)?;
        self.link_pressed = true;
        Some(vec![Action::OpenLink(url)])
    }

    /// Ends a drag in the workspace bar, released over `target`.
    fn drop_workspace(&mut self, drag: WorkspaceDrag, target: Option<Target>) -> Vec<Action> {
        let listed = |id| self.workspaces.iter().any(|w| w.id == id);
        if let Some(to) = drag.over {
            return if listed(drag.workspace) && listed(to) {
                vec![Action::Send(ClientMsg::MoveWorkspace {
                    workspace: drag.workspace,
                    to,
                })]
            } else {
                Vec::new()
            };
        }
        if drag.menu
            && target == Some(Target::Workspace(drag.workspace))
            && matches!(self.mode, Mode::Normal | Mode::Scroll | Mode::Diff)
        {
            return self.open_menu(MenuFor::Workspace(drag.workspace));
        }
        Vec::new()
    }

    /// Whether `pane` can take part in a sidebar drag: an agent of the current
    /// workspace, in a sidebar ordered by hand.
    fn can_sidebar_drag(&self, pane: PaneId) -> bool {
        self.sidebar_order == SidebarOrder::Created && self.workspace_of(pane) == Some(self.current)
    }

    /// Whether both panes are pinned or both are not: a move across that line
    /// would not show.
    fn same_pin(&self, a: PaneId, b: PaneId) -> bool {
        let pinned = |id| {
            self.panes
                .iter()
                .find(|p| p.info.id == id)
                .map(|p| p.info.pinned)
        };
        pinned(a) == pinned(b)
    }

    /// Starts selecting at a left press in the focused pane's terminal area,
    /// unless its program gets the drags.
    fn start_selection(&mut self, ev: &MouseEvent, target: Option<Target>) {
        let Some(Target::Term { pane, col, row }) = target else {
            return;
        };
        if !matches!(self.mode, Mode::Normal | Mode::Scroll) || self.focused != Some(pane) {
            return;
        }
        let Some(entry) = self.focused_entry() else {
            return;
        };
        let screen = entry.mirror.screen();
        if self.mode == Mode::Normal
            && screen.mouse_protocol_mode() != vt100::MouseProtocolMode::None
        {
            return;
        }
        let origin = (ev.column.saturating_sub(col), ev.row.saturating_sub(row));
        self.selection = Some(Selection::new(
            pane,
            screen.clone(),
            origin,
            ev.column,
            ev.row,
        ));
    }

    /// Drags, wheel turns and the release belong to the selection in progress.
    /// `None` means the caller should go on.
    fn on_selecting(&mut self, ev: &MouseEvent) -> Option<Vec<Action>> {
        let sel = self.selection.as_mut()?;
        match ev.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                sel.drag_to(ev.column, ev.row);
                sel.autoscroll();
            }
            MouseEventKind::ScrollUp => sel.scroll_by(WHEEL_LINES),
            MouseEventKind::ScrollDown => sel.scroll_by(-WHEEL_LINES),
            MouseEventKind::Up(MouseButton::Left) => {
                let text = self.selection.take().and_then(|s| s.text());
                return Some(text.map_or_else(Vec::new, |text| {
                    let lines = text.lines().count();
                    let s = if lines == 1 { "" } else { "s" };
                    self.set_flash(format!("copied {lines} line{s}"));
                    vec![Action::Copy(text)]
                }));
            }
            // Another press means the release got lost.
            MouseEventKind::Down(_) => {
                self.selection = None;
                return None;
            }
            _ => {}
        }
        Some(Vec::new())
    }

    /// Opens the menu of the workspace or agent under the pointer, without
    /// switching to it; with the menu open, a press outside closes it.
    fn on_right_press(&mut self, ev: &MouseEvent, target: Option<Target>) -> Vec<Action> {
        match (self.mode, target) {
            (Mode::Normal | Mode::Scroll | Mode::Diff, Some(Target::Workspace(id))) => {
                return self.open_menu(MenuFor::Workspace(id));
            }
            (
                Mode::Normal | Mode::Scroll | Mode::Diff,
                Some(Target::Sidebar(pane) | Target::Header(pane)),
            ) => {
                return self.open_menu(MenuFor::Pane {
                    pane,
                    col: ev.column,
                    row: ev.row,
                });
            }
            (Mode::Menu { .. }, Some(Target::MenuOutside)) => self.mode = Mode::Normal,
            _ => {}
        }
        Vec::new()
    }

    /// Wheel events and events for a program that asked for the mouse.
    /// `None` means the event is neither and the caller should go on.
    fn on_wheel_or_passthrough(
        &mut self,
        ev: &MouseEvent,
        target: Option<Target>,
    ) -> Option<Vec<Action>> {
        let dir: isize = match ev.kind {
            MouseEventKind::ScrollUp => 1,
            MouseEventKind::ScrollDown => -1,
            _ => 0,
        };
        // Issue picker: the wheel moves the highlight, nothing else gets through.
        if self.mode == Mode::Issues {
            if let Some(picker) = self.issues.as_mut().filter(|_| dir != 0) {
                picker.move_by(if dir > 0 { -1 } else { 1 });
            }
            return Some(Vec::new());
        }
        // Overview: the wheel moves the selection.
        if let Mode::Overview { selected } = self.mode {
            if dir != 0 {
                self.overview_move_rows(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Navigator: likewise.
        if let Mode::Navigator { selected } = self.mode {
            if dir != 0 {
                self.navigator_move(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Theme picker: likewise.
        if let Mode::ThemePick { selected } = self.mode {
            if dir != 0 {
                self.theme_move(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Palette: likewise.
        if let Mode::Palette { selected } = self.mode {
            if dir != 0 {
                self.palette_move(selected, -dir);
            }
            return (dir != 0).then(Vec::new);
        }
        // Diff view: the wheel scrolls the diff.
        if self.mode == Mode::Diff {
            if dir != 0 {
                let page = usize::from(self.focused_size().rows.max(1));
                if let Some(diff) = self.diff.as_mut() {
                    let step = WHEEL_LINES.unsigned_abs();
                    let offset = if dir > 0 {
                        diff.offset.saturating_sub(step)
                    } else {
                        diff.offset + step
                    };
                    diff.scroll_to(offset, page);
                }
                return Some(Vec::new());
            }
            return None;
        }
        if !matches!(self.mode, Mode::Normal | Mode::Scroll) {
            return None;
        }
        // Passthrough to a program that asked for mouse events.
        if self.mode == Mode::Normal
            && let Some(Target::Term { pane, col, row }) = target
            && self.focused == Some(pane)
            && let Some(entry) = self.focused_entry()
        {
            let screen = entry.mirror.screen();
            let mode = screen.mouse_protocol_mode();
            if mode != vt100::MouseProtocolMode::None {
                let data = keys::encode_mouse(ev, col, row, mode, screen.mouse_protocol_encoding());
                return Some(data.map_or_else(Vec::new, |data| {
                    vec![Action::Send(mouse_input(ev.kind, pane, data))]
                }));
            }
        }
        if dir == 0 {
            return None;
        }
        let pane = match target {
            Some(Target::Sidebar(id) | Target::Header(id) | Target::Term { pane: id, .. }) => id,
            _ => return Some(Vec::new()),
        };
        let mut actions = Vec::new();
        if self.focused != Some(pane) {
            if self.mode == Mode::Scroll {
                actions = self.leave_scroll();
            }
            self.show(pane);
        }
        if self.mode == Mode::Normal
            && let Some(Target::Term { col, row, .. }) = target
            && let Some(data) = self.wheel_input(ev, dir, col, row)
        {
            actions.push(Action::Send(mouse_input(ev.kind, pane, data)));
            return Some(actions);
        }
        if dir > 0 {
            let history = self.focused_mirror_mut().map_or(0, |m| m.scrollback_len());
            if history == 0 {
                return Some(actions);
            }
            if self.mode != Mode::Scroll {
                self.mode = Mode::Scroll;
                if !self.mouse {
                    actions.push(Action::SetMouseCapture(true));
                }
            }
            self.forget_match();
            if let Some(mirror) = self.focused_mirror_mut() {
                mirror.scroll_by(WHEEL_LINES);
            }
        } else if self.mode == Mode::Scroll {
            self.forget_match();
            if let Some(mirror) = self.focused_mirror_mut() {
                mirror.scroll_by(-WHEEL_LINES);
            }
            if self
                .focused_mirror_mut()
                .is_some_and(|m| m.scroll_offset() == 0)
            {
                actions.extend(self.leave_scroll());
            }
        }
        Some(actions)
    }

    /// What a wheel turn types into the focused pane's program, if it takes
    /// the wheel itself: a mouse event if it asked for the mouse, else arrow
    /// keys if it is full screen and so has no history to scroll.
    fn wheel_input(&self, ev: &MouseEvent, dir: isize, col: u16, row: u16) -> Option<Vec<u8>> {
        let screen = self.focused_entry()?.mirror.screen();
        let mode = screen.mouse_protocol_mode();
        if mode != vt100::MouseProtocolMode::None {
            return keys::encode_mouse(ev, col, row, mode, screen.mouse_protocol_encoding());
        }
        if !screen.alternate_screen() {
            return None;
        }
        let code = if dir > 0 { KeyCode::Up } else { KeyCode::Down };
        let arrow = KeyEvent::new(code, KeyModifiers::NONE);
        let bytes = keys::encode(arrow, screen.application_cursor())?;
        Some(bytes.repeat(WHEEL_LINES.unsigned_abs()))
    }
}

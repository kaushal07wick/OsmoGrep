//! Per-terminal file viewer. A preview is local UI state, never an attachment or a prompt.
mod paint;
mod preview;

use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use crate::{
    file_guard::workspace_path,
    state::{AgentState, InputMode},
};
use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind};
use ratatui::layout::Rect;

use preview::{Document, Kind};

const MIN_SPLIT: u16 = 92;
const MAX_TABS: usize = 8;

#[derive(Default)]
pub(super) struct Viewer {
    root: PathBuf,
    shown: bool,
    arrow_hovered: bool,
    arrow_dirty: bool,
    focused: bool,
    dir: PathBuf,
    entries: Vec<Entry>,
    selected: usize,
    tabs: Vec<PathBuf>,
    active: Option<usize>,
    document: Document,
    offset: usize,
    horizontal: usize,
    source: bool,
    last_poll: Option<Instant>,
    modified: Option<(SystemTime, u64)>,
    notice: Option<String>,
    area: Rect,
    hits: Vec<(Rect, Action)>,
    dirty: bool,
    graphic: Option<preview::Graphic>,
    previous: Option<ratatui::buffer::Buffer>,
}

struct Entry {
    name: String,
    directory: bool,
}

#[derive(Clone, Copy)]
enum Action {
    Close,
    Files,
    Tab(usize),
    CloseTab,
    Select(usize),
    Switch,
    Mode(bool),
    Navigate(isize),
    External,
    Reveal,
    Copy,
    Chat,
}

fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = path.metadata().ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

fn available(state: &AgentState) -> bool {
    let ui = &state.ui;
    ui.pending_permission.is_none()
        && ui.pending_update.is_none()
        && ui.input_mode != InputMode::ApiKey
        && !ui.input_masked
        && ui.panel.is_none()
        && ui.experience.is_none()
}

fn layout(screen: Rect, shown: bool) -> Rect {
    if screen.width < 8 || screen.height < 4 {
        return Rect::default();
    }
    if !shown {
        return Rect::new(screen.right() - 3, 0, 3, 1);
    }
    let width = if screen.width < MIN_SPLIT {
        screen.width
    } else {
        (u32::from(screen.width) * 2 / 5) as u16
    };
    Rect::new(screen.right() - width, 0, width, screen.height)
}

impl Viewer {
    fn arrow(&self) -> Rect {
        let width = self.area.width.min(3);
        Rect::new(self.area.right() - width, 0, width, 1)
    }

    pub fn hover(&mut self, column: u16, row: u16) -> bool {
        let hovered = self.arrow().contains((column, row).into());
        let changed = hovered != self.arrow_hovered;
        self.arrow_hovered = hovered;
        self.arrow_dirty |= changed;
        changed
    }

    pub(super) fn playing(&self) -> bool {
        self.document.playing()
    }

    pub(super) fn needs_draw(&self) -> bool {
        self.dirty || self.arrow_dirty
    }

    pub(super) fn chat_layout(&self) -> (bool, bool) {
        (self.shown, self.focused())
    }

    pub fn focused(&self) -> bool {
        self.shown && !self.area.is_empty() && (self.focused || self.area.x == 0)
    }

    pub fn chat_width(&self, width: u16) -> u16 {
        if self.shown && self.area.x > 0 {
            self.area.x
        } else {
            width
        }
    }

    pub fn covers_chat(&self) -> bool {
        self.shown && self.area.x == 0 && !self.area.is_empty()
    }

    fn target(&self) -> &Path {
        self.active.map_or(&self.dir, |index| &self.tabs[index])
    }

    fn list(&mut self) -> Result<(), String> {
        let path = workspace_path(&self.root, &self.dir, false)?;
        self.entries = fs::read_dir(path)
            .map_err(|e| e.to_string())?
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let kind = entry.file_type().ok()?;
                if matches!(name.as_str(), ".git" | ".context")
                    || name.chars().any(char::is_control)
                    || !(kind.is_dir() || kind.is_file())
                {
                    return None;
                }
                Some(Entry {
                    name,
                    directory: kind.is_dir(),
                })
            })
            .collect();
        self.entries
            .sort_by_cached_key(|e| (!e.directory, e.name.to_lowercase()));
        if !self.dir.as_os_str().is_empty() {
            self.entries.insert(
                0,
                Entry {
                    name: "..".into(),
                    directory: true,
                },
            );
        }
        self.selected = self.selected.min(self.entries.len().saturating_sub(1));
        Ok(())
    }

    fn reload(&mut self, reset: bool) {
        self.dirty = true;
        self.last_poll = Some(Instant::now());
        self.notice = None;
        self.modified = stamp(&self.root.join(self.target()));
        if reset {
            self.offset = 0;
            self.horizontal = 0;
            self.source = false;
        }
        self.document = Document::default();
        if let Some(index) = self.active {
            match Document::load(&self.root, &self.tabs[index], !self.source) {
                Ok(doc) => self.document = doc,
                Err(error) => self.notice = Some(error),
            }
        } else {
            self.entries.clear();
            if let Err(error) = self.list() {
                self.notice = Some(error);
            }
        }
    }

    pub fn poll(&mut self, state: &AgentState, screen: Rect) -> bool {
        if self.root != state.repo_root {
            *self = Self {
                root: state.repo_root.clone(),
                graphic: self.graphic.take(),
                dirty: true,
                ..Self::default()
            };
        }
        let area = if available(state) {
            layout(screen, self.shown)
        } else {
            Rect::default()
        };
        if area.is_empty() {
            self.document.pause();
        }
        if self.area != area {
            if self.area.right() != area.right() {
                self.arrow_hovered = false;
            }
            self.area = area;
            self.hits.clear();
            self.dirty = true;
        }
        if self.shown && !self.area.is_empty() {
            if self
                .last_poll
                .is_none_or(|t| t.elapsed() >= Duration::from_millis(600))
            {
                self.last_poll = Some(Instant::now());
                if self.modified != stamp(&self.root.join(self.target()))
                    || self.document.styles_changed()
                {
                    self.reload(false);
                }
            }
            if self.document.poll() {
                self.dirty = true;
            }
        }
        self.needs_draw()
    }

    fn open(&mut self, path: &Path, line: Option<usize>) -> Result<(), String> {
        let path = workspace_path(&self.root, path, false)?;
        if !path.is_file() || path.to_string_lossy().chars().any(char::is_control) {
            return Err("File unavailable".into());
        }
        let relative = path
            .strip_prefix(self.root.canonicalize().map_err(|e| e.to_string())?)
            .map_err(|_| "Outside the workspace")?
            .to_owned();
        if let Some(i) = self.tabs.iter().position(|p| *p == relative) {
            self.active = Some(i);
        } else {
            if self.tabs.len() == MAX_TABS {
                self.tabs.remove(0);
            }
            self.tabs.push(relative);
            self.active = Some(self.tabs.len() - 1);
        }
        self.shown = true;
        self.focused = true;
        self.source = line.is_some();
        self.offset = line.unwrap_or(1).saturating_sub(3);
        self.horizontal = 0;
        self.reload(false);
        Ok(())
    }

    pub fn open_link(&mut self, label: &str) -> Result<(), String> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Link {
            path: String,
            line: Option<usize>,
        }
        let link: Link = serde_json::from_str(label).map_err(|_| "Invalid file link")?;
        self.open(Path::new(&link.path), link.line)
    }

    fn select(&mut self, index: usize) -> Result<(), String> {
        let Some(entry) = self.entries.get(index) else {
            return Ok(());
        };
        self.selected = index;
        if entry.directory {
            if entry.name == ".." {
                self.dir.pop();
            } else {
                self.dir.push(&entry.name);
            }
            self.selected = 0;
            self.reload(true);
        } else {
            self.open(&self.dir.join(&entry.name), None)?;
        }
        Ok(())
    }

    fn act(&mut self, action: Action) -> Result<(), String> {
        self.dirty = true;
        self.notice = None;
        self.focused = true;
        match action {
            Action::Close => {
                self.shown = false;
                self.focused = false;
                self.document = Document::default();
                self.entries.clear();
            }
            Action::Chat => self.focused = false,
            Action::Files => {
                self.active = None;
                self.reload(true);
            }
            Action::Tab(index) if index < self.tabs.len() && self.active != Some(index) => {
                self.active = Some(index);
                self.reload(true);
            }
            Action::CloseTab => {
                let Some(i) = self.active.take() else {
                    return Ok(());
                };
                self.tabs.remove(i);
                self.active = self.tabs.len().checked_sub(1).map(|last| last.min(i));
                self.reload(true);
            }
            Action::Select(index) => self.select(index)?,
            Action::Switch | Action::Mode(_) if self.document.switchable() => {
                self.source = if let Action::Mode(source) = action {
                    source
                } else {
                    !self.source
                };
                self.offset = 0;
                self.horizontal = 0;
                if self.document.kind == Kind::Html && self.document.image.is_none() {
                    self.reload(false);
                }
            }
            Action::Navigate(by) if self.document.kind == Kind::Pages => {
                self.offset = 0;
                self.document.turn(by);
            }
            Action::Navigate(_) | Action::External | Action::Reveal | Action::Copy
                if self.active.is_some() =>
            {
                let path = workspace_path(&self.root, self.target(), false)?;
                if !path.is_file() || self.modified != stamp(&path) {
                    return Err("File changed · reopen to continue".into());
                }
                if let Action::Navigate(by) = action {
                    if self.document.kind == Kind::Video {
                        self.document.playback(&path, 5 * by)?;
                    }
                } else if matches!(action, Action::Copy) {
                    crate::clipboard::copy_text_to_clipboard(&path.to_string_lossy())
                        .map_err(|e| e.to_string())?;
                    self.notice = Some("Path copied".into());
                } else {
                    preview::desktop(&path, self.document.kind, matches!(action, Action::Reveal))?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn run(&mut self, action: Action) {
        if let Err(error) = self.act(action) {
            self.notice = Some(error);
        }
    }

    fn shift(&mut self, by: isize) {
        if self.active.is_none() {
            self.selected = self
                .selected
                .saturating_add_signed(by)
                .min(self.entries.len().saturating_sub(1));
        } else if matches!(self.document.kind, Kind::Image | Kind::Video) {
            return; // Still images and video always fit the pane.
        } else {
            self.offset = self.offset.saturating_add_signed(by);
        }
        self.dirty = true;
    }

    fn toggle(&mut self) {
        if self.shown {
            self.run(Action::Close);
        } else {
            self.shown = true;
            self.focused = true;
            self.reload(false);
        }
    }

    pub fn handle(&mut self, event: &Event, state: &AgentState) -> bool {
        if !available(state) {
            return false;
        }
        match event {
            Event::Mouse(mouse) => {
                let point = (mouse.column, mouse.row).into();
                let click = mouse.kind == MouseEventKind::Down(MouseButton::Left);
                self.hover(mouse.column, mouse.row);
                if !self.area.contains(point) {
                    if click && self.focused {
                        self.run(Action::Chat);
                    }
                    return false;
                }
                if click && self.arrow_hovered {
                    self.toggle();
                } else if self.shown {
                    match mouse.kind {
                        MouseEventKind::ScrollUp => self.shift(-3),
                        MouseEventKind::ScrollDown => self.shift(3),
                        _ if click => {
                            self.focused = true;
                            self.dirty = true;
                            if let Some(&(_, action)) =
                                self.hits.iter().find(|(area, _)| area.contains(point))
                            {
                                self.run(action);
                            }
                        }
                        _ => {}
                    }
                }
                true
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                if super::keymap::chord(*key).as_deref()
                    == Some(super::keymap::effective(
                        &state.preferences,
                        &super::keymap::FILES,
                    ))
                {
                    self.toggle();
                    return true;
                }
                if self.shown
                    && key.code == KeyCode::Esc
                    && !state.ui.agent_running
                    && state.ui.command_items.is_empty()
                {
                    self.run(Action::Close);
                    return true;
                }
                if !self.focused()
                    || key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
                {
                    return false;
                }
                let step = self.area.height.saturating_sub(5).max(1) as isize;
                match key.code {
                    KeyCode::Esc => self.run(Action::Close),
                    KeyCode::Up => self.shift(-1),
                    KeyCode::Down => self.shift(1),
                    KeyCode::PageUp => self.shift(-step),
                    KeyCode::PageDown => self.shift(step),
                    KeyCode::Home => self.shift(isize::MIN),
                    KeyCode::End => self.shift(isize::MAX),
                    KeyCode::Tab if !self.tabs.is_empty() => self.run(match self.active {
                        Some(i) if i + 1 == self.tabs.len() => Action::Files,
                        Some(i) => Action::Tab(i + 1),
                        None => Action::Tab(0),
                    }),
                    KeyCode::Backspace if self.active.is_some() => self.run(Action::Files),
                    KeyCode::Backspace if !self.dir.as_os_str().is_empty() => {
                        self.run(Action::Select(0))
                    }
                    KeyCode::Enter if self.active.is_none() => {
                        self.run(Action::Select(self.selected))
                    }
                    KeyCode::Char(' ') if self.document.kind == Kind::Video => {
                        self.run(Action::Navigate(0));
                    }
                    KeyCode::Left | KeyCode::Right
                        if self.document.page().is_some() || self.document.kind == Kind::Video =>
                    {
                        self.run(Action::Navigate(if key.code == KeyCode::Left {
                            -1
                        } else {
                            1
                        }));
                    }
                    KeyCode::Left => {
                        self.horizontal = self.horizontal.saturating_sub(8);
                        self.dirty = true;
                    }
                    KeyCode::Right => {
                        self.horizontal = self.horizontal.saturating_add(8);
                        self.dirty = true;
                    }
                    KeyCode::Char('v') if self.document.switchable() => self.run(Action::Switch),
                    KeyCode::Char('x') if self.active.is_some() => self.run(Action::CloseTab),
                    KeyCode::Char('c') if self.active.is_some() => self.run(Action::Copy),
                    KeyCode::Char('f') if self.active.is_some() => self.run(Action::Reveal),
                    KeyCode::Char('o')
                        if matches!(self.document.kind, Kind::Media | Kind::Video) =>
                    {
                        self.run(Action::External)
                    }
                    KeyCode::Enter if !self.covers_chat() => self.run(Action::Chat),
                    _ if !self.covers_chat() => {
                        self.run(Action::Chat);
                        return false;
                    }
                    _ => {}
                }
                true
            }
            Event::Paste(_) if self.focused() => {
                if self.covers_chat() {
                    self.run(Action::Close);
                } else {
                    self.run(Action::Chat);
                }
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;

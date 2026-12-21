use std::{error::Error, io, time::Duration};

use ratatui::{backend::CrosstermBackend, layout::Rect, Terminal};

use crate::{
    agent::ModelConfig,
    state::{AgentState, LogLevel},
    ui::tui::draw_with_files,
};

use super::frame::FrameClock;

// Keep Node warm between keystrokes, but release it while the user reads.
const RENDERER_IDLE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct TuiRuntime {
    // Ratatui allocates two full cell grids. Only the fallback draws into them.
    fallback: Option<Terminal<CrosstermBackend<io::Stdout>>>,
    files: super::files::Viewer,
    frame: FrameClock,
    dirty: bool,
    input_rect: Rect,
    exec_rect: Rect,
    typescript: Option<super::typescript::TypeScriptUi>,
    renderer_error: Option<String>,
    animating: bool,
    last_visual: Option<std::time::Instant>,
    last_size: Rect,
    cursor_theme: Option<crate::state::UiTheme>,
    revision: u64,
    request_revision: Option<u64>,
}

impl Default for TuiRuntime {
    fn default() -> Self {
        let (typescript, renderer_error) =
            if std::env::var("OSMOGREP_UI").as_deref() == Ok("native") {
                (None, None)
            } else {
                match super::typescript::TypeScriptUi::start() {
                    Ok(ui) => (Some(ui), None),
                    Err(error) => (None, Some(error)),
                }
            };
        Self {
            fallback: None,
            files: super::files::Viewer::default(),
            frame: FrameClock::default(),
            dirty: true,
            input_rect: Rect::default(),
            exec_rect: Rect::default(),
            typescript,
            renderer_error,
            animating: false,
            last_visual: None,
            last_size: Rect::default(),
            cursor_theme: None,
            revision: 0,
            request_revision: None,
        }
    }
}

impl TuiRuntime {
    pub fn draw_if_due(
        &mut self,
        state: &mut AgentState,
        model: &ModelConfig,
    ) -> Result<(), Box<dyn Error>> {
        let now = std::time::Instant::now();
        let (width, height) = crossterm::terminal::size()?;
        let size = Rect::new(0, 0, width, height);
        if size != self.last_size {
            self.last_size = size;
            self.mark_dirty();
        }
        let files_dirty = self.files.poll(state, size);
        let settled = !self.dirty && !self.animating && self.request_revision.is_none();
        if settled
            && self
                .last_visual
                .is_some_and(|last| now.duration_since(last) >= RENDERER_IDLE_TIMEOUT)
        {
            if let Some(ui) = &mut self.typescript {
                ui.release_renderer();
            }
        }
        if (settled && !files_dirty) || !self.frame.draw_due(now) {
            return Ok(());
        }
        // A settled chat needs no snapshot, renderer IPC or image updates for pane navigation.
        if files_dirty && settled && self.cursor_theme == Some(state.theme) {
            if let Some(ui) = &self.typescript {
                ui.draw_files(&mut self.files, state.theme)?;
                self.frame.mark_drawn(now);
                return Ok(());
            }
        }
        self.dirty |= files_dirty;
        state.ui.presentation_model = Some(model.clone());
        let animation_interval = self
            .typescript
            .as_ref()
            .and_then(|ui| ui.animation_interval_ms)
            .unwrap_or(
                if !state.ui.agent_running
                    || state.ui.panel.as_ref().is_some_and(|p| p.section == 8)
                {
                    32
                } else {
                    70
                },
            );
        if !self.dirty
            && self.animating
            && self.last_visual.is_some_and(|last| {
                now.duration_since(last) < Duration::from_millis(animation_interval)
            })
        {
            return Ok(());
        }
        if self.cursor_theme != Some(state.theme) {
            use std::io::Write;
            io::stdout().write_all(super::terminal::cursor_appearance(state.theme).as_bytes())?;
            io::stdout().flush()?;
            self.cursor_theme = Some(state.theme);
        }
        if let Some(ui) = self.typescript.as_mut() {
            self.request_revision.get_or_insert(self.revision);
            match ui.draw(state, model, size.width, size.height, &mut self.files) {
                Ok(Some((input, exec, editor_width, animate))) => {
                    self.input_rect = input;
                    self.exec_rect = exec;
                    state.ui.input_wrap_width = editor_width;
                    self.animating = animate;
                    self.last_visual = Some(now);
                    self.frame.mark_drawn(now);
                    self.dirty = self.request_revision.take() != Some(self.revision);
                    return Ok(());
                }
                Ok(None) => {
                    self.frame.mark_drawn(now);
                    return Ok(());
                }
                Err(error) => {
                    self.request_revision = None;
                    self.typescript = None;
                    self.renderer_error = Some(error);
                    self.animating = false;
                }
            }
        }
        let terminal = match &mut self.fallback {
            Some(terminal) => terminal,
            None => self
                .fallback
                .insert(Terminal::new(CrosstermBackend::new(io::stdout()))?),
        };
        if let Some(error) = self.renderer_error.take() {
            terminal.clear()?;
            state.logs.push(
                LogLevel::Warn,
                format!("Native UI restored: {error}. OSMOGREP_UI=native selects it explicitly."),
            );
        }

        state.ui.exec_scroll_max = usize::MAX;
        let (input, _, exec) = draw_with_files(terminal, state, Some(&mut self.files))?;
        self.animating = state
            .ui
            .copy_notice
            .is_some_and(|(_, at)| at.elapsed().as_secs() < 3)
            || !state.preferences.reduce_motion
                && state
                    .ui
                    .pending_update
                    .as_ref()
                    .is_some_and(|update| update.installing);
        self.input_rect = input;
        self.exec_rect = exec;
        state.ui.input_wrap_width = input.width.saturating_sub(3).max(1) as usize;
        self.frame.mark_drawn(std::time::Instant::now());
        self.dirty = false;
        Ok(())
    }

    pub fn poll_timeout(&self, live_activity: bool) -> Duration {
        self.frame.poll_timeout(
            std::time::Instant::now(),
            self.dirty || self.files.needs_draw(),
            live_activity || self.animating || self.files.playing(),
        )
    }

    pub fn input_rect(&self) -> Rect {
        self.input_rect
    }

    pub fn exec_rect(&self) -> Rect {
        self.exec_rect
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    pub fn handle_visual_event(
        &mut self,
        event: &crossterm::event::Event,
        state: &mut AgentState,
    ) -> bool {
        use crossterm::event::{Event, MouseEventKind};
        // Motion reports arrive for the whole screen. Only crossing the arrow changes the UI.
        if let Event::Mouse(mouse) = event {
            if mouse.kind == MouseEventKind::Moved {
                self.files.hover(mouse.column, mouse.row);
                return true;
            }
        }
        let layout = self.files.chat_layout();
        if self.files.handle(event, state) {
            if layout != self.files.chat_layout() {
                self.mark_dirty();
            }
            return true;
        }
        self.mark_dirty();
        self.typescript
            .as_mut()
            .is_some_and(|ui| ui.handle_visual_event(event, state, &mut self.files))
    }
}

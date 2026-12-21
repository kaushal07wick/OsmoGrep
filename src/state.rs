use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Instant;

pub const MAX_LOGS: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputMode {
    AgentText,
    Shell,
    Command,
    ApiKey,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum LogLevel {
    Info,
    Success,
    Warn,
    Error,
}

#[derive(Clone, Debug, Serialize)]
pub struct LogLine {
    pub kind: LogKind,
    pub level: LogLevel,
    pub text: String,
    #[serde(skip)]
    pub at: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum LogKind {
    Output,
    Peer,
}

pub struct LogBuffer {
    revision: u64,
    logs: VecDeque<LogLine>,
}

impl LogBuffer {
    pub fn new() -> Self {
        Self {
            logs: VecDeque::with_capacity(MAX_LOGS),
            revision: 0,
        }
    }

    pub fn clear(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        self.logs.clear();
    }

    pub fn push(&mut self, level: LogLevel, text: impl Into<String>) {
        self.push_kind(level, text.into(), LogKind::Output);
    }

    pub fn push_peer(&mut self, text: String) {
        self.push_kind(LogLevel::Info, text, LogKind::Peer);
    }

    fn push_kind(&mut self, level: LogLevel, text: String, kind: LogKind) {
        self.revision = self.revision.wrapping_add(1);
        if self.logs.len() >= MAX_LOGS {
            self.logs.pop_front();
        }

        self.logs.push_back(LogLine {
            kind,
            level,
            text,
            at: Instant::now(),
        });
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &LogLine> + ExactSizeIterator {
        self.logs.iter()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffSnapshot {
    pub tool: String,
    pub target: String,
    pub before: String,
    pub after: String,
}

#[derive(Clone, Copy)]
pub struct CommandItem {
    pub cmd: &'static str,
    pub desc: &'static str,
}

pub struct UiState {
    pub copy_notice: Option<(usize, Instant)>,
    pub user_turns: u64,
    pub open_session: Option<SessionTarget>,
    pub team: crate::team::Snapshot,
    pub compact_requested: bool,
    pub run_started_at: Option<Instant>,
    pub permission_selected: usize,
    pub expand_tools: bool,
    pub cancelling: bool,
    pub presentation_model: Option<crate::agent::ModelConfig>,
    pub panel: Option<crate::ui::workbench::Panel>,
    pub jump_log: Option<usize>,
    pub experience: Option<crate::ui::experience::Panel>,
    pub references: Vec<crate::ui::references::Reference>,
    pub reviewed_hunks: std::collections::BTreeSet<String>,
    pub timing: crate::ui::timing::Timing,
    pub requested_command: Option<String>,
    pub attachments: Vec<crate::attachments::Attachment>,
    pub next_attachment_id: u32,
    // input
    pub input: String,
    pub input_cursor: usize,
    pub input_clipboard: String,
    pub input_all_selected: bool,
    pub input_selection_anchor: Option<usize>,
    pub input_wrap_width: usize,
    pub input_mode: InputMode,
    pub input_masked: bool,
    pub input_placeholder: Option<String>,
    pub execution_pending: bool,
    pub should_exit: bool,
    pub indexing: bool,
    pub indexed: bool,
    pub account: Option<crate::account::Identity>,
    pub history: Vec<String>,
    pub history_index: Option<usize>,
    pub hint: Option<String>,
    pub autocomplete: Option<String>,
    pub diff_active: bool,
    diff_snapshot: Vec<DiffSnapshot>,
    diff_revision: u64,
    pub command_items: Vec<CommandItem>,
    pub command_selected: usize,
    pub last_activity: Instant,
    pub exec_scroll: usize,
    pub exec_scroll_max: usize,
    pub transcript_selection: Option<[[usize; 2]; 2]>,
    pub run_change_start: usize,
    pub follow_tail: bool,
    pub spinner_started_at: Option<Instant>,
    pub agent_running: bool,
    pub run_phase: String,
    pub run_detail: Option<String>,
    pub run_iteration: usize,
    pub run_iteration_limit: usize,
    pub current_tool: Option<String>,
    pub current_tool_detail: Option<String>,
    pub last_tool_status: Option<String>,
    pub cancel_requested: bool,
    pub auto_approve: bool,
    pub pending_permission: Option<PendingPermission>,
    pub pending_update: Option<PendingUpdate>,
    pub update_check_status: Option<String>,
    pub update_install_requested: bool,
    pub update_skip_requested: bool,
    pub update_later_requested: bool,
    pub streaming_buffer: String,
    pub streaming_transcript: String,
    pub last_rendered_output: Option<String>,
    pub streaming_active: bool,
    pub streaming_lines_logged: usize,
    pub editor_session: Option<crate::editor::Session>,
    pub editor_follow: Option<crate::editor::Follower>,
    pub workspace_task: Option<std::sync::mpsc::Receiver<crate::workspace::Event>>,
    pub workspace_status: Option<String>,
    pub active_edit_target: Option<String>,
    pub queued_agent_prompts: VecDeque<String>,
    pub queue_paused: bool,
    pub repo_branch: Option<String>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            copy_notice: None,
            user_turns: 0,
            open_session: None,
            team: crate::team::Snapshot::default(),
            compact_requested: false,
            run_started_at: None,
            permission_selected: 0,
            expand_tools: false,
            cancelling: false,
            panel: None,
            jump_log: None,
            experience: None,
            references: Vec::new(),
            reviewed_hunks: Default::default(),
            timing: Default::default(),
            presentation_model: None,
            requested_command: None,
            attachments: Vec::new(),
            next_attachment_id: 1,
            input: String::new(),
            input_cursor: 0,
            input_clipboard: String::new(),
            input_all_selected: false,
            input_selection_anchor: None,
            input_wrap_width: 0,
            input_mode: InputMode::AgentText,
            input_masked: false,
            input_placeholder: None,
            execution_pending: false,
            should_exit: false,
            indexing: false,
            indexed: false,
            account: None,
            history: Vec::new(),
            history_index: None,
            hint: None,
            autocomplete: None,
            diff_active: false,
            diff_snapshot: Vec::new(),
            diff_revision: 0,
            command_items: Vec::new(),
            command_selected: 0,
            last_activity: Instant::now(),
            exec_scroll: usize::MAX,
            exec_scroll_max: usize::MAX,
            transcript_selection: None,
            run_change_start: 0,
            follow_tail: true,
            spinner_started_at: None,
            agent_running: false,
            run_phase: "idle".to_string(),
            run_detail: None,
            run_iteration: 0,
            run_iteration_limit: 0,
            current_tool: None,
            current_tool_detail: None,
            last_tool_status: None,
            cancel_requested: false,
            auto_approve: false,
            pending_permission: None,
            pending_update: None,
            update_check_status: None,
            update_install_requested: false,
            update_skip_requested: false,
            update_later_requested: false,
            streaming_buffer: String::new(),
            streaming_transcript: String::new(),
            last_rendered_output: None,
            streaming_active: false,
            streaming_lines_logged: 0,
            editor_session: None,
            editor_follow: None,
            workspace_task: None,
            workspace_status: None,
            active_edit_target: None,
            queued_agent_prompts: VecDeque::new(),
            queue_paused: false,
            repo_branch: None,
        }
    }
}

#[derive(Clone)]
pub struct SessionTarget {
    pub root: PathBuf,
    pub id: Option<String>,
    pub fork: bool,
}

pub struct AgentState {
    pub session: crate::persistence::Session,
    pub preferences: crate::preferences::Preferences,
    pub ui: UiState,
    pub logs: LogBuffer,
    pub session_changes: Vec<DiffSnapshot>,
    pub reviewed_change_count: usize,
    pub undo_stack: Vec<DiffSnapshot>,
    pub usage: UsageStats,
    pub steer: Option<String>,
    pub auto_eval: bool,
    pub permission_profile: PermissionProfile,
    pub jobs: Vec<JobRecord>,
    pub job_queue: Vec<JobRequest>,
    pub next_job_id: u64,
    pub plan_items: Vec<PlanItem>,
    pub session_name: Option<String>,
    pub theme: UiTheme,
    pub accent: UiAccent,
    pub density: UiDensity,
    pub plan_mode: bool,

    pub started_at: Instant,
    pub repo_root: PathBuf,
    pub voice: VoiceState,
    pub conversation: ConversationHistory,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UiTheme {
    Dark,
    Light,
}

impl UiTheme {
    pub fn as_str(self) -> &'static str {
        match self {
            UiTheme::Dark => "dark",
            UiTheme::Light => "light",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "dark" | "night" => Some(Self::Dark),
            "light" | "day" => Some(Self::Light),
            _ => None,
        }
    }
}

impl Default for UiTheme {
    fn default() -> Self {
        Self::Dark
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UiAccent {
    Orange,
    Blue,
    Green,
    Violet,
    Rose,
}

impl UiAccent {
    pub fn as_str(self) -> &'static str {
        match self {
            UiAccent::Orange => "orange",
            UiAccent::Blue => "blue",
            UiAccent::Green => "green",
            UiAccent::Violet => "violet",
            UiAccent::Rose => "rose",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "orange" | "amber" => Some(Self::Orange),
            "blue" | "cyan" => Some(Self::Blue),
            "green" | "emerald" => Some(Self::Green),
            "violet" | "purple" => Some(Self::Violet),
            "rose" | "red" | "pink" => Some(Self::Rose),
            _ => None,
        }
    }
}

impl Default for UiAccent {
    fn default() -> Self {
        Self::Orange
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum UiDensity {
    Compact,
    Standard,
    Spacious,
}

impl UiDensity {
    pub fn as_str(self) -> &'static str {
        match self {
            UiDensity::Compact => "compact",
            UiDensity::Standard => "standard",
            UiDensity::Spacious => "spacious",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "compact" | "small" | "dense" => Some(Self::Compact),
            "standard" | "normal" | "default" => Some(Self::Standard),
            "spacious" | "large" | "roomy" => Some(Self::Spacious),
            _ => None,
        }
    }
}

impl Default for UiDensity {
    fn default() -> Self {
        Self::Standard
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PermissionProfile {
    ReadOnly,
    WorkspaceAuto,
    FullAccess,
}

impl PermissionProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            PermissionProfile::ReadOnly => "read-only",
            PermissionProfile::WorkspaceAuto => "workspace-auto",
            PermissionProfile::FullAccess => "full-access",
        }
    }

    pub fn parse(v: &str) -> Option<Self> {
        match v.trim().to_ascii_lowercase().as_str() {
            "read-only" | "readonly" => Some(Self::ReadOnly),
            "workspace-auto" | "workspace" | "auto" => Some(Self::WorkspaceAuto),
            "full-access" | "full" => Some(Self::FullAccess),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Swarm,
    Test,
    Review,
}

impl JobKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            JobKind::Swarm => "swarm",
            JobKind::Test => "test",
            JobKind::Review => "review",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Queued,
    Running,
    Done,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: u64,
    pub kind: JobKind,
    pub input: String,
    pub status: JobStatus,
    pub output: Option<String>,
}

#[derive(Clone, Debug)]
pub struct JobRequest {
    pub id: u64,
    pub kind: JobKind,
    pub input: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PlanItem {
    pub text: String,
    pub done: bool,
    #[serde(default)]
    pub active: bool,
}

impl UiState {
    fn attachment_labels(&self) -> impl Iterator<Item = &str> {
        self.attachments
            .iter()
            .map(|a| a.label.as_str())
            .chain(self.references.iter().map(|r| r.label.as_str()))
    }

    // Queued messages can still own attachments after the draft is cleared.
    pub fn has_draft_attachments(&self) -> bool {
        self.attachment_labels()
            .any(|label| self.input.contains(label))
    }

    pub fn diff_snapshot(&self) -> &[DiffSnapshot] {
        &self.diff_snapshot
    }
    pub fn diff_revision(&self) -> u64 {
        self.diff_revision
    }
    pub fn set_diff_snapshot(&mut self, diffs: Vec<DiffSnapshot>) {
        self.diff_snapshot = diffs;
        self.diff_revision = self.diff_revision.wrapping_add(1);
    }
}

impl AgentState {
    pub fn discard_diff_preview(&mut self) {
        if self
            .ui
            .diff_snapshot()
            .iter()
            .any(|diff| diff.tool.starts_with("preview:"))
        {
            self.ui.set_diff_snapshot(Vec::new());
            self.ui.diff_active = false;
        }
    }
    pub fn push_char(&mut self, c: char) {
        let mut buf = [0; 4];
        self.insert_text(c.encode_utf8(&mut buf));
    }

    pub fn insert_text(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        self.delete_input_selection();

        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        self.ui.input.insert_str(cursor, text);
        self.ui.input_cursor = cursor + text.len();
        self.ui.history_index = None;
    }

    pub fn backspace(&mut self) {
        if self.delete_input_selection() {
            return;
        }

        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        if cursor == 0 {
            return;
        }

        let previous = previous_char_boundary(&self.ui.input, cursor);
        self.delete_input_range(previous..cursor);
    }

    pub fn delete_forward(&mut self) {
        if self.delete_input_selection() {
            return;
        }

        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        if cursor >= self.ui.input.len() {
            return;
        }

        let next = next_char_boundary(&self.ui.input, cursor);
        self.delete_input_range(cursor..next);
    }

    pub fn move_cursor_left(&mut self) {
        self.ui.input_all_selected = false;
        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        self.ui.input_cursor = previous_char_boundary(&self.ui.input, cursor);
    }

    pub fn move_cursor_right(&mut self) {
        self.ui.input_all_selected = false;
        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        self.ui.input_cursor = next_char_boundary(&self.ui.input, cursor);
    }

    pub fn move_cursor_line_start(&mut self) {
        self.ui.input_all_selected = false;
        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        self.ui.input_cursor = current_line_bounds(&self.ui.input, cursor).0;
    }

    pub fn move_cursor_line_end(&mut self) {
        self.ui.input_all_selected = false;
        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        self.ui.input_cursor = current_line_bounds(&self.ui.input, cursor).1;
    }

    pub fn move_cursor_up(&mut self) -> bool {
        self.move_cursor_vertical(-1)
    }

    pub fn move_cursor_down(&mut self) -> bool {
        self.move_cursor_vertical(1)
    }

    fn move_cursor_vertical(&mut self, direction: i8) -> bool {
        self.ui.input_all_selected = false;
        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        if self.ui.input_wrap_width > 0 {
            let positions = input_display_positions(&self.ui.input, self.ui.input_wrap_width);
            let (_, row, col) = positions
                .iter()
                .find(|p| p.0 == cursor)
                .copied()
                .unwrap_or((0, 0, 0));
            let target = if direction < 0 {
                row.checked_sub(1)
            } else {
                Some(row + 1)
            };
            let next = target.and_then(|target| {
                positions
                    .iter()
                    .filter(|p| p.1 == target && p.2 <= col)
                    .last()
            });
            if let Some(next) = next {
                self.ui.input_cursor = next.0;
                return true;
            }
            return false;
        }
        let (start, end) = current_line_bounds(&self.ui.input, cursor);
        let column = self.ui.input[start..cursor].chars().count();

        let Some((target_start, target_end)) =
            adjacent_line_bounds(&self.ui.input, start, end, direction)
        else {
            return false;
        };

        self.ui.input_cursor =
            byte_index_at_char_column(&self.ui.input, target_start, target_end, column);
        true
    }

    pub fn select_all_input(&mut self) -> bool {
        if self.ui.input.is_empty() {
            return false;
        }

        self.ui.input_all_selected = true;
        self.ui.input_selection_anchor = None;
        true
    }

    pub fn input_selection(&self) -> Option<std::ops::Range<usize>> {
        if self.ui.input_all_selected {
            return Some(0..self.ui.input.len());
        }
        let anchor = clamp_char_boundary(&self.ui.input, self.ui.input_selection_anchor?);
        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        (anchor != cursor)
            .then(|| self.attachment_edit_range(anchor.min(cursor)..anchor.max(cursor)))
    }

    fn attachment_edit_range(&self, mut range: std::ops::Range<usize>) -> std::ops::Range<usize> {
        for label in self.ui.attachment_labels() {
            for (start, label) in self.ui.input.match_indices(label) {
                let end = start + label.len();
                if start < range.end && range.start < end {
                    range.start = range.start.min(start);
                    range.end = range.end.max(end);
                }
            }
        }
        range
    }

    fn delete_input_range(&mut self, range: std::ops::Range<usize>) -> String {
        let range = self.attachment_edit_range(range);
        let removed: String = self.ui.input.drain(range.clone()).collect();
        self.ui.input_cursor = range.start;
        self.ui.input_selection_anchor = None;
        self.ui.input_all_selected = false;
        self.ui.history_index = None;
        removed
    }

    fn delete_input_selection(&mut self) -> bool {
        let Some(range) = self.input_selection() else {
            self.ui.input_selection_anchor = None;
            return false;
        };
        self.delete_input_range(range);
        true
    }

    pub fn move_cursor_word(&mut self, direction: i8) {
        let mut index = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        let mut word = false;
        loop {
            let next = if direction < 0 {
                previous_char_boundary(&self.ui.input, index)
            } else {
                next_char_boundary(&self.ui.input, index)
            };
            if next == index {
                break;
            }
            let ch = self.ui.input[index.min(next)..index.max(next)]
                .chars()
                .next()
                .unwrap();
            if ch.is_whitespace() && word {
                break;
            }
            if !ch.is_whitespace() {
                word = true;
            }
            index = next;
        }
        self.ui.input_cursor = index;
        self.ui.input_all_selected = false;
    }

    pub fn copy_input(&mut self) -> bool {
        if self.ui.input.is_empty() {
            return false;
        }

        self.ui.input_clipboard = self
            .input_selection()
            .map(|r| self.ui.input[r].to_owned())
            .unwrap_or_else(|| self.ui.input.clone());
        true
    }

    pub fn cut_input(&mut self) -> bool {
        if !self.copy_input() {
            return false;
        }

        if !self.delete_input_selection() {
            self.clear_input();
        }
        true
    }

    pub fn kill_to_line_end(&mut self) -> bool {
        if self.input_selection().is_some() {
            return self.cut_input();
        }

        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        if cursor >= self.ui.input.len() {
            return false;
        }

        let (_, line_end) = current_line_bounds(&self.ui.input, cursor);
        let kill_end = if cursor < line_end {
            line_end
        } else {
            next_char_boundary(&self.ui.input, cursor)
        };

        if kill_end <= cursor {
            return false;
        }

        self.ui.input_clipboard = self.delete_input_range(cursor..kill_end);
        true
    }

    pub fn delete_previous_word(&mut self) -> bool {
        if self.input_selection().is_some() {
            return self.cut_input();
        }

        let cursor = clamp_char_boundary(&self.ui.input, self.ui.input_cursor);
        if cursor == 0 {
            return false;
        }

        let mut start = cursor;
        while start > 0 {
            let prev = previous_char_boundary(&self.ui.input, start);
            let ch = self.ui.input[prev..start].chars().next().unwrap_or(' ');
            if !ch.is_whitespace() {
                break;
            }
            start = prev;
        }
        while start > 0 {
            let prev = previous_char_boundary(&self.ui.input, start);
            let ch = self.ui.input[prev..start].chars().next().unwrap_or(' ');
            if ch.is_whitespace() {
                break;
            }
            start = prev;
        }

        if start == cursor {
            return false;
        }

        self.ui.input_clipboard = self.delete_input_range(start..cursor);
        true
    }

    pub fn paste_input(&mut self) -> bool {
        if self.ui.input_clipboard.is_empty() {
            return false;
        }

        let clipboard = self.ui.input_clipboard.clone();
        self.insert_text(&clipboard);
        true
    }

    pub fn clear_input(&mut self) -> bool {
        self.ui.input_selection_anchor = None;
        let changed = !self.ui.input.is_empty() || self.ui.input_all_selected;
        self.ui.input.clear();
        self.ui.input_cursor = 0;
        self.ui.input_all_selected = false;
        self.ui.history_index = None;
        changed
    }

    pub fn history_prev(&mut self) {
        if self.ui.history.is_empty() {
            return;
        }

        let idx = match self.ui.history_index {
            Some(i) if i > 0 => i - 1,
            Some(i) => i,
            None => self.ui.history.len() - 1,
        };

        self.ui.history_index = Some(idx);
        self.ui.input = self.ui.history[idx].clone();
        self.ui.input_cursor = self.ui.input.len();
        self.ui.input_all_selected = false;
    }

    pub fn history_next(&mut self) {
        match self.ui.history_index {
            Some(i) if i + 1 < self.ui.history.len() => {
                self.ui.history_index = Some(i + 1);
                self.ui.input = self.ui.history[i + 1].clone();
                self.ui.input_cursor = self.ui.input.len();
                self.ui.input_all_selected = false;
            }
            _ => {
                self.ui.history_index = None;
                self.ui.input.clear();
                self.ui.input_cursor = 0;
                self.ui.input_all_selected = false;
            }
        }
    }

    pub fn commit_input(&mut self) -> String {
        self.ui.input_selection_anchor = None;
        let raw = self.ui.input.clone();
        let trimmed = raw.trim();

        if !trimmed.is_empty() && self.ui.input_mode != InputMode::ApiKey {
            self.ui.history.push(raw.clone());
        }

        self.ui.input.clear();
        self.ui.input_cursor = 0;
        self.ui.input_all_selected = false;
        self.ui.history_index = None;
        self.ui.hint = None;
        self.ui.autocomplete = None;

        raw
    }

    pub fn clear_hint(&mut self) {
        self.ui.hint = None;
    }

    pub fn clear_autocomplete(&mut self) {
        self.ui.autocomplete = None;
    }
}

fn clamp_char_boundary(value: &str, index: usize) -> usize {
    let mut index = index.min(value.len());
    while index > 0 && !value.is_char_boundary(index) {
        index -= 1;
    }
    index
}

fn previous_char_boundary(value: &str, index: usize) -> usize {
    let index = clamp_char_boundary(value, index);
    if index == 0 {
        return 0;
    }

    value[..index]
        .char_indices()
        .last()
        .map(|(idx, _)| idx)
        .unwrap_or(0)
}

fn next_char_boundary(value: &str, index: usize) -> usize {
    let index = clamp_char_boundary(value, index);
    if index >= value.len() {
        return value.len();
    }

    value[index..]
        .char_indices()
        .nth(1)
        .map(|(idx, _)| index + idx)
        .unwrap_or(value.len())
}

fn current_line_bounds(value: &str, cursor: usize) -> (usize, usize) {
    let cursor = clamp_char_boundary(value, cursor);
    let start = value[..cursor]
        .rfind('\n')
        .map(|idx| idx + '\n'.len_utf8())
        .unwrap_or(0);
    let end = value[cursor..]
        .find('\n')
        .map(|idx| cursor + idx)
        .unwrap_or(value.len());
    (start, end)
}

fn adjacent_line_bounds(
    value: &str,
    start: usize,
    end: usize,
    direction: i8,
) -> Option<(usize, usize)> {
    if direction < 0 {
        if start == 0 {
            return None;
        }

        let previous_end = start.saturating_sub('\n'.len_utf8());
        let previous_start = value[..previous_end]
            .rfind('\n')
            .map(|idx| idx + '\n'.len_utf8())
            .unwrap_or(0);
        Some((previous_start, previous_end))
    } else {
        if end >= value.len() {
            return None;
        }

        let next_start = end + '\n'.len_utf8();
        let next_end = value[next_start..]
            .find('\n')
            .map(|idx| next_start + idx)
            .unwrap_or(value.len());
        Some((next_start, next_end))
    }
}

fn byte_index_at_char_column(value: &str, start: usize, end: usize, column: usize) -> usize {
    for (current_column, (offset, _)) in value[start..end].char_indices().enumerate() {
        if current_column == column {
            return start + offset;
        }
    }
    end
}

pub struct VoiceState {
    pub visible: bool,
    pub enabled: bool,
    pub connected: bool,
    pub status: Option<String>,
    pub partial: Option<String>,
    pub last_final: Option<String>,
    pub buffer: String,
    pub last_activity: Option<Instant>,
    pub last_inserted: Option<String>,
    pub url: String,
    pub model: String,
}

impl Default for VoiceState {
    fn default() -> Self {
        Self {
            visible: false,
            enabled: false,
            connected: false,
            status: None,
            partial: None,
            last_final: None,
            buffer: String::new(),
            last_activity: None,
            last_inserted: None,
            url: String::new(),
            model: String::new(),
        }
    }
}

#[derive(Default)]
pub struct UsageStats {
    pub prompt_tokens: usize,
    pub completion_tokens: usize,
}

pub struct PendingPermission {
    pub tool_name: String,
    pub args_summary: String,
    pub reply_tx: Sender<bool>,
}

pub struct PendingUpdate {
    pub current_version: String,
    pub latest_version: String,
    pub asset_url: String,
    pub asset_name: String,
    pub checksum_url: String,
    pub installing: bool,
    pub selected: usize,
    pub notes: Vec<String>,
    pub progress: crate::updater::InstallProgress,
}

pub struct ConversationHistory {
    pub messages: Vec<Value>,
    pub token_estimate: usize,
}

impl ConversationHistory {
    pub fn new() -> Self {
        let messages = vec![json!({
            "role": "system",
            "content": include_str!("prompts/agent.md").trim()
        })];

        let mut this = Self {
            messages,
            token_estimate: 0,
        };
        this.recompute_estimate();
        this
    }

    pub fn clear(&mut self) {
        let system = self
            .messages
            .iter()
            .find(|m| m.get("role").and_then(Value::as_str) == Some("system"))
            .cloned()
            .unwrap_or_else(|| ConversationHistory::new().messages[0].clone());

        self.messages = vec![system];
        self.recompute_estimate();
    }

    pub fn set_messages(&mut self, messages: Vec<Value>) {
        self.messages = messages;
        self.recompute_estimate();
    }

    fn recompute_estimate(&mut self) {
        self.token_estimate = self.messages.iter().map(estimate_message_tokens).sum();
    }
}

fn estimate_message_tokens(msg: &Value) -> usize {
    crate::compaction::estimate(msg)
}

fn input_display_positions(text: &str, width: usize) -> Vec<(usize, usize, usize)> {
    use unicode_width::UnicodeWidthChar;
    let width = width.max(1);
    let (mut row, mut col) = (0, 0);
    let mut positions = vec![(0, 0, 0)];
    for (byte, ch) in text.char_indices() {
        let cells = ch.width().unwrap_or(0);
        if ch != '\n' && col > 0 && col + cells > width {
            row += 1;
            col = 0;
            *positions.last_mut().unwrap() = (byte, row, col);
        }
        if ch == '\n' {
            row += 1;
            col = 0;
        } else {
            col += cells;
            if col >= width {
                row += 1;
                col = 0;
            }
        }
        positions.push((byte + ch.len_utf8(), row, col));
    }
    positions
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn partial_unicode_selection_cuts_and_replaces_at_the_cursor() {
        let mut state = agent_state_with_input("before 界middle after");
        state.ui.input_selection_anchor = Some("before ".len());
        state.ui.input_cursor = "before 界middle".len();
        assert!(state.cut_input());
        assert_eq!(state.ui.input_clipboard, "界middle");
        assert_eq!(state.ui.input, "before  after");
        state.insert_text("replacement");
        assert_eq!(state.ui.input, "before replacement after");
        state.ui.input_selection_anchor = Some(0);
        state.ui.input_cursor = "before".len();
        state.insert_text("new");
        assert_eq!(state.ui.input, "new replacement after");
    }

    #[test]
    fn large_drafts_remain_editable_at_start_middle_and_end() {
        let mut state = agent_state_with_input(&"line 界\n".repeat(25_000));
        let length = state.ui.input.len();
        state.ui.input_cursor = length;
        state.insert_text("end");
        state.ui.input_cursor = 0;
        state.insert_text("start");
        state.ui.input_cursor = "startline 界\n".len();
        state.insert_text("middle");
        assert_eq!(state.ui.input.len(), length + 14);
        assert!(state.ui.input.starts_with("startline 界\nmiddle"));
        assert!(state.ui.input.ends_with("end"));
    }

    #[test]
    fn arrows_edit_wrapped_rows_instead_of_replacing_draft_with_history() {
        let mut state = agent_state_with_input("123456789abcdef");
        state.ui.input_wrap_width = 5;
        state.ui.input_cursor = 12;
        assert!(state.move_cursor_up());
        assert_eq!(state.ui.input_cursor, 7);
        assert!(state.move_cursor_up());
        assert_eq!(state.ui.input_cursor, 2);
        assert!(state.move_cursor_down());
        assert_eq!(state.ui.input_cursor, 7);
        state.insert_text("X");
        assert_eq!(state.ui.input, "1234567X89abcdef");
    }

    #[test]
    fn submitted_text_keeps_whitespace_and_credentials_never_enter_history() {
        let mut state = agent_state_with_input("  hello\n  world\n");
        let expected = state.ui.input.clone();
        assert_eq!(state.commit_input(), expected);
        assert_eq!(state.ui.history.last(), Some(&expected));
        state.ui.input_mode = InputMode::ApiKey;
        state.ui.input = "example-key".into();
        state.commit_input();
        assert_eq!(state.ui.history.len(), 1);
    }

    fn agent_state_with_input(input: &str) -> AgentState {
        AgentState {
            session: Default::default(),
            ui: UiState {
                input: input.to_string(),
                ..UiState::default()
            },
            logs: LogBuffer::new(),
            session_changes: Vec::new(),
            reviewed_change_count: 0,
            undo_stack: Vec::new(),
            preferences: crate::preferences::Preferences::default(),
            usage: UsageStats::default(),
            steer: None,
            auto_eval: false,
            permission_profile: PermissionProfile::WorkspaceAuto,
            jobs: Vec::new(),
            job_queue: Vec::new(),
            next_job_id: 1,
            plan_items: Vec::new(),
            session_name: None,
            theme: UiTheme::default(),
            accent: UiAccent::default(),
            density: UiDensity::default(),
            plan_mode: false,
            started_at: Instant::now(),
            repo_root: PathBuf::from("."),
            voice: VoiceState::default(),
            conversation: ConversationHistory::new(),
        }
    }

    #[test]
    fn select_all_replaces_input_on_next_character() {
        let mut state = agent_state_with_input("large pasted prompt");

        assert!(state.select_all_input());
        assert!(state.ui.input_all_selected);

        state.push_char('x');

        assert_eq!(state.ui.input, "x");
        assert!(!state.ui.input_all_selected);
    }

    #[test]
    fn select_all_replaces_input_on_next_text_insert() {
        let mut state = agent_state_with_input("large pasted prompt");

        assert!(state.select_all_input());
        state.insert_text("first\nsecond");

        assert_eq!(state.ui.input, "first\nsecond");
        assert_eq!(state.ui.input_cursor, "first\nsecond".len());
        assert!(!state.ui.input_all_selected);
    }

    #[test]
    fn backspace_after_select_all_clears_entire_input() {
        let mut state = agent_state_with_input("first line\nsecond line");

        assert!(state.select_all_input());
        state.backspace();

        assert!(state.ui.input.is_empty());
        assert!(!state.ui.input_all_selected);
    }

    #[test]
    fn cut_and_paste_round_trips_internal_clipboard() {
        let mut state = agent_state_with_input("keep this");

        assert!(state.cut_input());
        assert_eq!(state.ui.input_clipboard, "keep this");
        assert!(state.ui.input.is_empty());

        assert!(state.paste_input());
        assert_eq!(state.ui.input, "keep this");
    }

    #[test]
    fn kill_to_line_end_and_yank_round_trip() {
        let mut state = agent_state_with_input("first line\nsecond line");
        state.ui.input_cursor = "first ".len();

        assert!(state.kill_to_line_end());
        assert_eq!(state.ui.input_clipboard, "line");
        assert_eq!(state.ui.input, "first \nsecond line");
        assert_eq!(state.ui.input_cursor, "first ".len());

        assert!(state.paste_input());
        assert_eq!(state.ui.input, "first line\nsecond line");
    }

    #[test]
    fn kill_to_line_end_removes_newline_at_line_end() {
        let mut state = agent_state_with_input("first\nsecond");
        state.ui.input_cursor = "first".len();

        assert!(state.kill_to_line_end());
        assert_eq!(state.ui.input_clipboard, "\n");
        assert_eq!(state.ui.input, "firstsecond");
    }

    #[test]
    fn delete_previous_word_is_utf8_safe() {
        let mut state = agent_state_with_input("alpha  界beta");
        state.ui.input_cursor = "alpha  界beta".len();

        assert!(state.delete_previous_word());

        assert_eq!(state.ui.input_clipboard, "界beta");
        assert_eq!(state.ui.input, "alpha  ");
        assert_eq!(state.ui.input_cursor, "alpha  ".len());
    }

    #[test]
    fn inserts_and_deletes_at_cursor_without_splitting_multibyte_chars() {
        let mut state = agent_state_with_input("a界c");
        state.ui.input_cursor = "a界".len();

        state.push_char('b');
        assert_eq!(state.ui.input, "a界bc");
        assert_eq!(state.ui.input_cursor, "a界b".len());

        state.move_cursor_left();
        state.backspace();
        assert_eq!(state.ui.input, "abc");
        assert_eq!(state.ui.input_cursor, "a".len());

        state.delete_forward();
        assert_eq!(state.ui.input, "ac");
        assert_eq!(state.ui.input_cursor, "a".len());
    }

    #[test]
    fn vertical_cursor_motion_preserves_character_column() {
        let mut state = agent_state_with_input("one\ntwo words\nthree");
        state.ui.input_cursor = "one\ntwo".len();

        assert!(state.move_cursor_down());
        assert_eq!(state.ui.input_cursor, "one\ntwo words\nthr".len());

        assert!(state.move_cursor_up());
        assert_eq!(state.ui.input_cursor, "one\ntwo".len());
    }

    #[test]
    fn parses_user_theme_controls() {
        assert_eq!(UiTheme::parse("dark"), Some(UiTheme::Dark));
        assert_eq!(UiTheme::parse("day"), Some(UiTheme::Light));
        assert_eq!(UiTheme::parse("sepia"), None);
    }

    #[test]
    fn parses_user_accent_controls() {
        assert_eq!(UiAccent::parse("orange"), Some(UiAccent::Orange));
        assert_eq!(UiAccent::parse("cyan"), Some(UiAccent::Blue));
        assert_eq!(UiAccent::parse("pink"), Some(UiAccent::Rose));
        assert_eq!(UiAccent::parse("mono"), None);
    }

    #[test]
    fn parses_user_density_controls() {
        assert_eq!(UiDensity::parse("compact"), Some(UiDensity::Compact));
        assert_eq!(UiDensity::parse("default"), Some(UiDensity::Standard));
        assert_eq!(UiDensity::parse("roomy"), Some(UiDensity::Spacious));
        assert_eq!(UiDensity::parse("huge"), None);
    }
}

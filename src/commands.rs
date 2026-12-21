// src/commands.rs

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::agent::Agent;
use crate::clipboard;
use crate::logger::{log, parse_user_input_log};
use crate::persistence;
use crate::state::{
    AgentState, CommandItem, InputMode, JobKind, JobRecord, JobRequest, JobStatus, LogBuffer,
    LogLevel, PermissionProfile, PlanItem, UiAccent, UiDensity, UiTheme,
};
use crate::test_harness::run_tests;
use crate::voice::VoiceCommand;
use serde::Deserialize;
use serde_json::Value;
use std::sync::mpsc::Sender;

pub fn handle_command(
    state: &mut AgentState,
    raw: &str,
    voice_tx: Option<&Sender<VoiceCommand>>,
    agent: Option<&mut Agent>,
    steer_tx: Option<&Sender<String>>,
) {
    state.ui.last_activity = Instant::now();
    state.clear_hint();
    state.clear_autocomplete();

    let cmd_raw = raw.trim();
    let cmd = normalize_command_prefix(cmd_raw);
    if cmd.starts_with("/team ") {
        let parts = cmd.splitn(4, ' ').collect::<Vec<_>>();
        let mut receipts = Vec::new();
        let result = (|| -> Result<Vec<String>, String> {
            let mut peer =
                crate::team::for_root(&state.repo_root).ok_or("Team runtime is unavailable")?;
            match parts.get(1).copied().unwrap_or("") {
                "on"|"off"=>{state.preferences.team_messages=parts[1]=="on";crate::team::enable(&state.repo_root,state.preferences.team_messages)?;persistence::save(state)?;Ok(vec![format!("Team messaging {}. Incoming messages enter active turns only; idle delivery does not start a model call.",parts[1])])},
                "inbox" => {
                    let messages = peer.inbox()?;
                    crate::team::show_messages(state, &peer)?;
                    receipts = messages.iter().map(|m| m.id).collect();
                    Ok(if messages.is_empty() { vec!["No unread team messages".into()] } else { vec![] })
                },
                "history"=>Ok(peer.history(None)?.into_iter().map(|m|format!("#{} · {} → {}\n{}\nAcknowledgements: {}",m["message"]["id"],m["message"]["sender_title"],m["message"]["recipient"],m["message"]["body"].as_str().unwrap_or(""),m["receipts"].as_array().map_or(0,Vec::len))).collect()),
                "updates"=>Ok(peer.updates(0)?.into_iter().map(|u|format!("{} · {} · {} · {}",u.session,u.kind,u.target,u.summary)).collect()),
                "send"=>{peer.enabled=true;let recipient=parts.get(2).ok_or("Use /team send <session UUID> <message>")?;let body=parts.get(3).ok_or("Missing message")?;let id=peer.send(Some(recipient),body,&uuid::Uuid::new_v4().to_string())?;Ok(vec![format!("Message #{id} queued durably")])},
                _=>Err("Use /team, /team on|off, /team inbox, /team updates, or /team send <session UUID> <message>".into())
            }
        })();
        match result {
            Ok(lines) => {
                for line in lines {
                    log(state, LogLevel::Info, line)
                }
                if !receipts.is_empty() {
                    let result = persistence::save(state).and_then(|_| {
                        crate::team::for_root(&state.repo_root)
                            .ok_or("Team runtime unavailable")?
                            .acknowledge(&receipts)
                    });
                    if let Err(e) = result {
                        log(state, LogLevel::Error, e);
                    }
                }
            }
            Err(e) => log(state, LogLevel::Error, e),
        }
        return;
    }
    if cmd == "/key migrate" {
        if let Some(agent) = agent {
            match agent.migrate_credentials(){Ok(count)=>log(state,LogLevel::Success,format!("Moved {count} saved provider credentials to the OS store; removed their plaintext config entries.")),Err(error)=>log(state,LogLevel::Error,error)}
        }
        return;
    }
    if cmd == "/subagents" {
        match crate::subagents::overview(&state.repo_root) {
            Ok(rows) => {
                if rows.is_empty() {
                    log(
                        state,
                        LogLevel::Info,
                        "No workers. Subagents start only when you explicitly request delegation.",
                    );
                }
                for row in rows {
                    log(
                        state,
                        LogLevel::Info,
                        format!(
                            "{}  {}  {}",
                            row["id"].as_str().unwrap_or(""),
                            row["status"].as_str().unwrap_or(""),
                            row["workspace"].as_str().unwrap_or("")
                        ),
                    );
                }
            }
            Err(error) => log(state, LogLevel::Error, error),
        }
        return;
    }
    if cmd == "/reasoning" || cmd.starts_with("/reasoning ") {
        if let Some(agent) = agent {
            if let Some(effort) = cmd.strip_prefix("/reasoning ") {
                if let Err(error) =
                    crate::model_options::set_reasoning(agent.model_config(), effort.trim())
                {
                    log(state, LogLevel::Error, error);
                    return;
                }
            }
            log(
                state,
                LogLevel::Info,
                format!(
                    "Model options: {}",
                    crate::model_options::get(agent.model_config())
                ),
            );
        }
        return;
    }
    if cmd == "/checkpoints" {
        match crate::checkpoints::list(&state.repo_root) {
            Ok(turns) => {
                for (id, prompt, count) in turns {
                    log(
                        state,
                        LogLevel::Info,
                        format!("{id}  {count} files  {prompt}"),
                    );
                }
            }
            Err(error) => log(state, LogLevel::Error, error),
        }
        log(state,LogLevel::Info,"/rewind <id> code|conversation|both · file-tool changes only; shell effects are not reversed");
        return;
    }
    if cmd.starts_with("/rewind ") {
        if state.ui.agent_running {
            log(
                state,
                LogLevel::Warn,
                "Interrupt the active run before rewinding.",
            );
            return;
        }
        let parts = cmd.split_whitespace().collect::<Vec<_>>();
        if parts.len() != 3 || !matches!(parts[2], "code" | "conversation" | "both") {
            log(
                state,
                LogLevel::Warn,
                "Use /rewind <checkpoint UUID> code|conversation|both",
            );
            return;
        }
        if parts[2] != "conversation" && state.permission_profile == PermissionProfile::ReadOnly {
            log(
                state,
                LogLevel::Warn,
                "Read-only mode cannot restore workspace files.",
            );
            return;
        }
        let result = (|| -> Result<usize, String> {
            let turn = crate::checkpoints::load(&state.repo_root, parts[1])?;
            persistence::save(state)?;
            let count = if parts[2] != "conversation" {
                crate::checkpoints::restore_files(&state.repo_root, &turn)?
            } else {
                0
            };
            if parts[2] != "code" {
                persistence::new_session(state)?;
                state.conversation.set_messages(turn.conversation);
                state.ui.queue_paused = true;
            }
            persistence::save(state)?;
            Ok(count)
        })();
        match result {
            Ok(count) => log(
                state,
                LogLevel::Success,
                format!(
                    "Restored {count} files; {} restored. Send a request when ready.",
                    if parts[2] == "code" {
                        "code"
                    } else {
                        "conversation"
                    }
                ),
            ),
            Err(error) => log(state, LogLevel::Error, error),
        }
        return;
    }
    if cmd == "/sandbox" || cmd.starts_with("/sandbox ") {
        if state.ui.agent_running {
            log(
                state,
                LogLevel::Warn,
                "Interrupt the active run before changing OS enforcement.",
            );
            return;
        }
        if let Some(mode) = cmd.strip_prefix("/sandbox ") {
            if let Err(error) = crate::sandbox::set(mode.trim()) {
                log(state, LogLevel::Error, error);
                return;
            }
        }
        log(state,LogLevel::Info,format!("OS sandbox: {}. /sandbox off|workspace|read-only. Network denied when sandboxed unless [sandbox].network=true.",crate::sandbox::mode()));
        return;
    }

    if cmd.starts_with("/sessions ") {
        match persistence::search_sessions(cmd.strip_prefix("/sessions").unwrap().trim()) {
            Ok(sessions) => {
                for session in sessions.into_iter().take(30) {
                    log(
                        state,
                        LogLevel::Info,
                        format!(
                            "{}  {}",
                            session.id,
                            session.name.as_deref().unwrap_or("Untitled")
                        ),
                    );
                }
            }
            Err(error) => log(state, LogLevel::Error, error),
        }
        return;
    }
    if cmd.starts_with("/recover ") {
        if state.ui.agent_running {
            log(
                state,
                LogLevel::Warn,
                "Interrupt the active run before recovery.",
            );
            return;
        }
        if let Err(error) = persistence::recover(state, cmd.split_whitespace().nth(1).unwrap_or(""))
        {
            log(state, LogLevel::Error, error);
        }
        return;
    }
    if cmd.starts_with("/resume ") || cmd.starts_with("/fork ") {
        if state.ui.agent_running {
            log(
                state,
                LogLevel::Warn,
                "Interrupt the active run before changing sessions.",
            );
            return;
        }
        if let Err(error) = persistence::save(state).and_then(|_| {
            persistence::load_id(
                state,
                cmd.split_whitespace().nth(1).unwrap_or(""),
                cmd.starts_with("/fork "),
            )
        }) {
            log(state, LogLevel::Error, error);
        }
        return;
    }

    if cmd == "/login" {
        crate::ui::workbench::open_login(state, agent.as_ref().map(|agent| agent.model_config()));
        return;
    }
    if let Some(page) = match cmd.as_str() {
        "/find" => Some(crate::ui::experience::Page::Find),
        "/context" => Some(crate::ui::experience::Page::Context),
        "/queue" => Some(crate::ui::experience::Page::Queue),
        "/changes" => Some(crate::ui::experience::Page::Changes),
        "/retry" => Some(crate::ui::experience::Page::Retry),
        "/pins" => Some(crate::ui::experience::Page::Pins),
        "/layout" => Some(crate::ui::experience::Page::Layout),
        "/timing" => Some(crate::ui::experience::Page::Timing),
        _ => None,
    } {
        crate::ui::experience::open(state, page);
        return;
    }
    if let Some(section) = crate::ui::workbench::section_for(&cmd) {
        crate::ui::workbench::open(state, section, agent.as_ref().map(|a| a.model_config()));
        return;
    }

    if cmd.starts_with("/model ") {
        set_model(state, &cmd, agent);
        return;
    }
    if cmd.starts_with("/test ") {
        run_test(state, &cmd);
        return;
    }
    if cmd.starts_with("/steer ") {
        set_steer(state, &cmd, steer_tx);
        return;
    }
    if cmd.starts_with("/profile ") {
        set_profile(state, &cmd);
        return;
    }
    if cmd.starts_with("/theme ") {
        set_theme(state, &cmd);
        return;
    }
    if cmd.starts_with("/color ") {
        set_color(state, &cmd);
        return;
    }
    if cmd.starts_with("/type ") {
        set_type(state, &cmd);
        return;
    }
    if cmd.starts_with("/copy ") {
        copy_output(state, &cmd);
        return;
    }
    if cmd.starts_with("/rename ") || cmd.starts_with("/session rename ") {
        rename_session(state, &cmd);
        return;
    }
    if cmd.starts_with("/swarm ") {
        run_swarm_now(state, &cmd, agent);
        return;
    }
    if cmd.starts_with("/job ") {
        handle_job(state, &cmd);
        return;
    }
    if cmd.starts_with("/plan add ") {
        plan_add(state, &cmd);
        return;
    }
    if cmd.starts_with("/plan done ") {
        plan_done(state, &cmd);
        return;
    }
    if cmd.starts_with("/plan mode ") {
        set_plan_mode(state, &cmd);
        return;
    }
    if cmd.starts_with("/autofix ") {
        set_autofix(state, &cmd);
        return;
    }
    if cmd.starts_with("/triage") || cmd.starts_with("/traige") {
        run_triage_agent(state, &cmd);
        return;
    }
    if cmd.starts_with("/gh ") {
        handle_gh_command(state, &cmd);
        return;
    }
    if cmd.starts_with("/nv ") {
        open_nv(state, &cmd);
        return;
    }
    if cmd.starts_with("/workspace ") {
        crate::workspace::handle(state, &cmd);
        return;
    }

    match cmd.as_str() {
        "/help" => help(state),
        "/clear" => clear_logs(state),
        "/voice" => voice_status(state),
        "/voice on" => voice_on(state, voice_tx),
        "/voice off" => voice_off(state, voice_tx),

        "/exit" => exit_app(state),
        "/quit" | "/q" => log(
            state,
            LogLevel::Warn,
            "Use Escape to interrupt the current run, or /exit to close OsmoGrep.",
        ),

        "/key" => {
            if state.voice.enabled {
                voice_off(state, voice_tx);
            }
            enter_api_key_mode(state);
        }
        "/resume" | "/fork" => {
            crate::ui::workbench::open(state, 10, agent.as_ref().map(|a| a.model_config()));
        }
        "/recover" => log(
            state,
            LogLevel::Info,
            "Use /recover <run ID> to recover an interrupted run.",
        ),
        "/rewind" => log(
            state,
            LogLevel::Info,
            "Choose a checkpoint with /checkpoints, then /rewind <id> code|conversation|both.",
        ),
        "/new" => new_conversation(state),
        "/approve" => toggle_auto_approve(state),
        "/status" => show_status(state, agent),
        "/account" => show_account(state, agent),
        "/model" => show_model(state, agent),
        "/test" => run_test(state, &cmd),
        "/verify" => show_verify(state),
        "/mcp" => show_mcp(state),
        "/providers" => show_providers(state),
        "/undo" => undo_last_change(state),
        "/diff" => show_session_diff(state),
        "/steer" => show_steer(state),
        "/compact" => compact_context(state),
        "/usage" => show_usage(state),
        "/metrics" => show_metrics(state),
        "/profile" => show_profile(state),
        "/theme" => show_theme(state),
        "/color" => show_color(state),
        "/type" => show_type(state),
        "/copy" => copy_output(state, &cmd),
        "/rename" | "/session" => show_session(state),
        "/jobs" => show_jobs(state),
        "/autofix" => show_autofix(state),
        "/triage" | "/traige" => run_triage_agent(state, &cmd),
        "/gh" => handle_gh_command(state, &cmd),
        "/nv" => open_nv(state, &cmd),
        "/plan" => show_plan(state),
        "/plan clear" => plan_clear(state),
        "/plan mode" => show_plan_mode(state),

        "" => {}

        _ => {
            log(state, LogLevel::Warn, "Unknown command. Type /help");
        }
    }
}

pub fn copy_latest_output(state: &mut AgentState) {
    copy_output(state, "/copy");
}

pub fn is_transcript_command(text: &str) -> bool {
    if matches!(
        text.trim(),
        "/find" | "/context" | "/queue" | "/changes" | "/retry" | "/pins" | "/layout" | "/timing"
    ) {
        return false;
    }
    crate::ui::workbench::section_for(&normalize_command_prefix(text.trim())).is_none()
}

fn help(state: &mut AgentState) {
    log(state, LogLevel::Info, "Workspace controls");
    for item in command_palette_items() {
        log(
            state,
            LogLevel::Info,
            format!("  {:<15} {}", item.cmd, item.desc),
        );
    }
    log(
        state,
        LogLevel::Info,
        "Ask the agent to test, debug, review, plan, or coordinate work in plain language.",
    );
    log(
        state,
        LogLevel::Info,
        "!<command> runs a shell command directly. Legacy workflow commands still work.",
    );
}

fn clear_logs(state: &mut AgentState) {
    state.logs.clear();
    state.ui.diff_active = false;
    state.ui.set_diff_snapshot(Vec::new());
    state.ui.transcript_selection = None;
    state.ui.exec_scroll = usize::MAX;
    state.ui.exec_scroll_max = usize::MAX;
    state.ui.follow_tail = true;
    // Keep the complete response for stream deduplication, but hide its rendered prefix.
    state.ui.streaming_buffer.clear();
    state.ui.streaming_lines_logged = 0;

    log(state, LogLevel::Info, "Logs cleared.");
}

enum CopyTarget {
    LatestAssistant(usize),
    Transcript,
}

fn copy_output(state: &mut AgentState, cmd: &str) {
    let arg = cmd.strip_prefix("/copy").unwrap_or("").trim();
    let target = match parse_copy_target(arg) {
        Ok(target) => target,
        Err(message) => {
            log(state, LogLevel::Warn, message);
            return;
        }
    };

    let text = match target {
        CopyTarget::LatestAssistant(nth) => {
            let Some(text) = latest_assistant_response(&state.logs, nth) else {
                log(
                    state,
                    LogLevel::Warn,
                    "No assistant response found to copy.",
                );
                return;
            };
            text
        }
        CopyTarget::Transcript => {
            let text = transcript_text(&state.logs);
            if text.trim().is_empty() {
                log(state, LogLevel::Warn, "No transcript text found to copy.");
                return;
            }
            text
        }
    };

    match clipboard::copy_text_to_clipboard(&text) {
        Ok(_) => state.ui.copy_notice = Some((text.chars().count(), std::time::Instant::now())),
        Err(err) => log(state, LogLevel::Error, format!("Copy failed: {err}")),
    }
}

fn parse_copy_target(arg: &str) -> Result<CopyTarget, String> {
    if arg.is_empty() || arg.eq_ignore_ascii_case("latest") {
        return Ok(CopyTarget::LatestAssistant(1));
    }

    if matches!(
        arg.to_ascii_lowercase().as_str(),
        "all" | "transcript" | "main" | "screen"
    ) {
        return Ok(CopyTarget::Transcript);
    }

    match arg.parse::<usize>() {
        Ok(0) => Err("Usage: /copy [N] or /copy all".to_string()),
        Ok(nth) => Ok(CopyTarget::LatestAssistant(nth)),
        Err(_) => Err("Usage: /copy [N] or /copy all".to_string()),
    }
}

fn latest_assistant_response(logs: &LogBuffer, nth_from_latest: usize) -> Option<String> {
    let blocks = assistant_response_blocks(logs);
    if nth_from_latest == 0 || nth_from_latest > blocks.len() {
        return None;
    }

    blocks.get(blocks.len() - nth_from_latest).cloned()
}

fn assistant_response_blocks(logs: &LogBuffer) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut current = Vec::new();

    for line in logs.iter() {
        if line.kind == crate::state::LogKind::Peer {
            continue;
        }
        if is_assistant_copy_line(line.level, &line.text) {
            current.push(line.text.clone());
        } else {
            push_copy_block(&mut blocks, &mut current);
        }
    }

    push_copy_block(&mut blocks, &mut current);
    blocks
}

fn push_copy_block(blocks: &mut Vec<String>, current: &mut Vec<String>) {
    let Some(start) = current.iter().position(|line| !line.trim().is_empty()) else {
        current.clear();
        return;
    };
    let end = current
        .iter()
        .rposition(|line| !line.trim().is_empty())
        .unwrap_or(start);
    let block = current[start..=end].join("\n");
    if !block.trim().is_empty() {
        blocks.push(block);
    }
    current.clear();
}

fn is_assistant_copy_line(level: LogLevel, text: &str) -> bool {
    level == LogLevel::Info
        && parse_user_input_log(text).is_none()
        && !text.starts_with("· ")
        && !text.starts_with("● (")
        && !text.starts_with("  └ ")
        && !text.starts_with("└ ")
}

fn transcript_text(logs: &LogBuffer) -> String {
    logs.iter()
        .filter(|line| line.kind != crate::state::LogKind::Peer)
        .map(|line| {
            parse_user_input_log(&line.text)
                .map(|input| format!("> {input}"))
                .unwrap_or_else(|| line.text.clone())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn exit_app(state: &mut AgentState) {
    log(state, LogLevel::Info, "Exiting Osmogrep.");
    state.ui.should_exit = true;
}

fn new_conversation(state: &mut AgentState) {
    if state.ui.agent_running {
        log(
            state,
            LogLevel::Warn,
            "Interrupt the active run before starting a new session.",
        );
        return;
    }
    match persistence::new_session(state) {
        Ok(()) => log(
            state,
            LogLevel::Info,
            "Started a new session. Previous threads remain available in /sessions.",
        ),
        Err(error) => log(state, LogLevel::Error, error),
    }
}

fn toggle_auto_approve(state: &mut AgentState) {
    state.ui.auto_approve = !state.ui.auto_approve;
    log(
        state,
        LogLevel::Info,
        format!(
            "Dangerous tool auto-approve: {}",
            if state.ui.auto_approve { "on" } else { "off" }
        ),
    );
}

fn show_status(state: &mut AgentState, agent: Option<&mut Agent>) {
    let model = agent
        .map(|agent| {
            let cfg = agent.model_config();
            format!("{}:{}", cfg.provider, cfg.model)
        })
        .unwrap_or_else(|| "unavailable".to_string());
    let session = state.session_name.as_deref().unwrap_or("untitled session");
    let branch = current_git_branch(&state.repo_root);
    let uptime = crate::ui::helper::elapsed_text(
        state.started_at.elapsed().as_millis().min(u64::MAX as u128) as u64,
        false,
    );
    let jobs_active = state
        .jobs
        .iter()
        .filter(|job| matches!(job.status, JobStatus::Queued | JobStatus::Running))
        .count();

    log(
        state,
        LogLevel::Info,
        format!(
            "Status: session=\"{}\" run={} model={} repo={} branch={} profile={} approvals={} jobs_active={} uptime={}",
            session,
            if state.ui.agent_running {
                state.ui.run_phase.as_str()
            } else {
                "idle"
            },
            model,
            state.repo_root.display(),
            branch.unwrap_or_else(|| "unknown".to_string()),
            state.permission_profile.as_str(),
            if state.ui.auto_approve { "auto" } else { "ask" },
            jobs_active,
            uptime
        ),
    );
}

fn show_account(state: &mut AgentState, agent: Option<&mut Agent>) {
    let Some(agent) = agent else {
        log(state, LogLevel::Warn, "Agent unavailable.");
        return;
    };
    let cfg = agent.model_config();
    let key_status = agent
        .api_key()
        .as_deref()
        .map(mask_secret)
        .unwrap_or_else(|| "missing".to_string());
    log(
        state,
        LogLevel::Info,
        format!(
            "Account: provider={} model={} api_key={} env={} base_url={}",
            cfg.provider,
            cfg.model,
            key_status,
            cfg.api_key_env.as_deref().unwrap_or("OPENAI_API_KEY"),
            cfg.base_url.as_deref().unwrap_or("(default)")
        ),
    );
}

fn show_model(state: &mut AgentState, agent: Option<&mut Agent>) {
    let Some(agent) = agent else {
        log(state, LogLevel::Warn, "Agent unavailable.");
        return;
    };

    let cfg = agent.model_config();
    log(
        state,
        LogLevel::Info,
        format!(
            "Model: provider={} model={} base_url={}",
            cfg.provider,
            cfg.model,
            cfg.base_url
                .clone()
                .unwrap_or_else(|| "(default)".to_string())
        ),
    );
}

fn set_model(state: &mut AgentState, cmd: &str, agent: Option<&mut Agent>) {
    let Some(agent) = agent else {
        log(state, LogLevel::Warn, "Agent unavailable.");
        return;
    };

    let parts: Vec<&str> = cmd.split_whitespace().collect();
    if parts.len() < 3 {
        log(
            state,
            LogLevel::Warn,
            "Usage: /model <provider> <model> [base_url] [--api=auto|responses|chat-completions|anthropic-messages]",
        );
        return;
    }

    let provider = parts[1].to_string();
    let model = parts[2].to_string();
    let mut base_url = None;
    let mut api = if provider == agent.model_config().provider {
        agent.model_config().api
    } else {
        None
    };
    for part in &parts[3..] {
        if let Some(value) = part.strip_prefix("--api=") {
            match crate::agent::provider::Api::parse(value) {
                Ok(value) => api = value,
                Err(error) => {
                    log(state, LogLevel::Warn, error);
                    return;
                }
            }
        } else if base_url.is_none()
            && (part.starts_with("http://") || part.starts_with("https://"))
            && !part.contains('@')
        {
            base_url = Some(part.to_string());
        } else {
            log(
                state,
                LogLevel::Warn,
                "Use a valid HTTP(S) base URL without embedded credentials and --api=<protocol>",
            );
            return;
        }
    }
    if let Err(error) =
        agent.set_model_config(provider.clone(), model.clone(), base_url.clone(), api)
    {
        log(state, LogLevel::Error, error);
        return;
    }
    log(
        state,
        LogLevel::Success,
        format!(
            "Switched model: provider={} model={} base_url={}",
            provider,
            model,
            base_url.unwrap_or_else(|| "(default)".to_string())
        ),
    );
    persistence::save_or_log(state);
}

fn run_test(state: &mut AgentState, cmd: &str) {
    let target = cmd.strip_prefix("/test").map(str::trim).unwrap_or("");
    let target = if target.is_empty() {
        None
    } else {
        Some(target)
    };

    log(
        state,
        LogLevel::Info,
        format!(
            "Running tests{}",
            target.map(|t| format!(" ({})", t)).unwrap_or_default()
        ),
    );

    match run_tests(&state.repo_root, target) {
        Ok(run) => {
            log(
                state,
                if run.success {
                    LogLevel::Success
                } else {
                    LogLevel::Error
                },
                format!(
                    "Test run [{}] exit={} passed={} failed={} duration={}ms timed_out={}",
                    run.framework,
                    run.exit_code,
                    run.passed,
                    run.failed,
                    run.duration_ms,
                    run.timed_out
                ),
            );
            for line in run
                .output
                .lines()
                .rev()
                .take(30)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
            {
                log(state, LogLevel::Info, line.to_string());
            }
        }
        Err(e) => {
            log(state, LogLevel::Error, format!("Test run failed: {}", e));
        }
    }
}

fn show_mcp(state: &mut AgentState) {
    let enabled = crate::mcp::is_enabled();
    let servers = crate::mcp::list_servers();
    log(
        state,
        LogLevel::Info,
        format!(
            "MCP: {} (servers: {})",
            if enabled { "enabled" } else { "disabled" },
            servers.len()
        ),
    );
    if !servers.is_empty() {
        log(
            state,
            LogLevel::Info,
            format!("Servers: {}", servers.join(", ")),
        );
    }
}

fn show_providers(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        "Providers: openai, anthropic, openrouter, groq, mistral, deepseek, xai, ollama, lmstudio. Custom endpoints support --api=<protocol>.",
    );
}

fn undo_last_change(state: &mut AgentState) {
    let Some(last) = state.undo_stack.pop() else {
        log(state, LogLevel::Warn, "Nothing to undo.");
        return;
    };

    let restore =
        crate::file_guard::workspace_path(&state.repo_root, Path::new(&last.target), true)
            .and_then(|path| {
                crate::file_guard::replace(
                    &path,
                    Some(last.after.as_bytes()),
                    last.before.as_bytes(),
                )
            });
    if let Err(e) = restore {
        log(
            state,
            LogLevel::Error,
            format!("Undo failed for {}: {}", last.target, e),
        );
        return;
    }

    if let Some(pos) = state
        .session_changes
        .iter()
        .rposition(|s| s.target == last.target && s.after == last.after)
    {
        state.session_changes.remove(pos);
        state.reviewed_change_count = state.reviewed_change_count.min(state.session_changes.len());
    }

    state.ui.diff_active = true;
    state.ui.set_diff_snapshot(vec![last.clone()]);
    log(
        state,
        LogLevel::Success,
        format!("Undid last change on {}", last.target),
    );
    persistence::save_or_log(state);
}

fn show_session_diff(state: &mut AgentState) {
    if state.session_changes.is_empty() {
        log(state, LogLevel::Info, "No session changes to show.");
        return;
    }

    state.ui.diff_active = true;
    state.ui.set_diff_snapshot(state.session_changes.clone());
    log(
        state,
        LogLevel::Info,
        format!(
            "Showing {} session change(s).",
            state.ui.diff_snapshot().len()
        ),
    );
}

fn show_verify(state: &mut AgentState) {
    let status = crate::verification::latest_status(&state.repo_root);
    let level = match status.status.as_str() {
        "passed" => LogLevel::Success,
        "failed" => LogLevel::Error,
        "stale" => LogLevel::Warn,
        _ => LogLevel::Info,
    };
    log(
        state,
        level,
        format!(
            "Verification status: {}{}",
            status.status,
            if status.needs_verification {
                " (needs fresh passing evidence)"
            } else {
                ""
            }
        ),
    );

    if let Some(ev) = status.evidence.as_ref() {
        log(
            state,
            LogLevel::Info,
            format!(
                "Last evidence: {} [{}:{}:{}] exit={}",
                ev.canonical_command, ev.kind, ev.scope, ev.status, ev.exit_code
            ),
        );
    } else {
        log(state, LogLevel::Info, "Last evidence: none recorded");
    }

    if !status.verifiable_changed_paths.is_empty() {
        log(
            state,
            LogLevel::Warn,
            format!(
                "Changed code/config paths since evidence: {}",
                format_path_list(&status.verifiable_changed_paths, 8)
            ),
        );
    } else if !status.changed_paths.is_empty() {
        log(
            state,
            LogLevel::Info,
            format!(
                "Changed paths since evidence are doc/data-only: {}",
                format_path_list(&status.changed_paths, 8)
            ),
        );
    }
}

fn format_path_list(paths: &[String], limit: usize) -> String {
    let mut shown = paths
        .iter()
        .take(limit)
        .map(|path| format!("`{path}`"))
        .collect::<Vec<_>>();
    let remaining = paths.len().saturating_sub(limit);
    if remaining > 0 {
        shown.push(format!("+{remaining} more"));
    }
    shown.join(", ")
}

fn show_steer(state: &mut AgentState) {
    match state.steer.as_deref() {
        Some(s) if !s.trim().is_empty() => {
            log(state, LogLevel::Info, format!("Steer: {}", s.trim()));
        }
        _ => log(state, LogLevel::Info, "Steer: (not set)"),
    }
}

fn set_steer(state: &mut AgentState, cmd: &str, steer_tx: Option<&Sender<String>>) {
    let value = cmd.strip_prefix("/steer").map(str::trim).unwrap_or("");
    if let Some(now_text) = value.strip_prefix("now ").map(str::trim) {
        if now_text.is_empty() {
            log(state, LogLevel::Warn, "Usage: /steer now <instruction>");
            return;
        }
        state.steer = Some(now_text.to_string());
        if state.ui.agent_running {
            if let Some(tx) = steer_tx {
                if tx.send(now_text.to_string()).is_ok() {
                    log(
                        state,
                        LogLevel::Info,
                        "Steer-now injected into running agent.",
                    );
                } else {
                    state
                        .ui
                        .queued_agent_prompts
                        .push_back(now_text.to_string());
                    state.ui.queue_paused = false;
                    log(
                        state,
                        LogLevel::Warn,
                        "Live steer channel unavailable. Queued follow-up prompt instead.",
                    );
                }
            } else {
                state
                    .ui
                    .queued_agent_prompts
                    .push_back(now_text.to_string());
                state.ui.queue_paused = false;
                log(
                    state,
                    LogLevel::Warn,
                    "Live steer channel unavailable. Queued follow-up prompt instead.",
                );
            }
        } else {
            state
                .ui
                .queued_agent_prompts
                .push_back(now_text.to_string());
            state.ui.queue_paused = false;
            log(
                state,
                LogLevel::Info,
                "Steer-now queued for immediate launch.",
            );
        }
        persistence::save_or_log(state);
        return;
    }

    if value.eq_ignore_ascii_case("clear") || value.eq_ignore_ascii_case("off") {
        state.steer = None;
        log(state, LogLevel::Success, "Steer instruction cleared.");
        persistence::save_or_log(state);
        return;
    }

    if value.is_empty() {
        show_steer(state);
        return;
    }

    state.steer = Some(value.to_string());
    log(state, LogLevel::Success, "Steer instruction updated.");
    persistence::save_or_log(state);
}

fn compact_context(state: &mut AgentState) {
    if state.ui.agent_running {
        log(
            state,
            LogLevel::Warn,
            "Finish or interrupt the active run before manual compaction.",
        );
        return;
    }
    state.ui.compact_requested = true;
}

fn show_usage(state: &mut AgentState) {
    let total_tokens = state.usage.prompt_tokens + state.usage.completion_tokens;
    let est_cost = estimated_usage_cost(state);
    log(
        state,
        LogLevel::Info,
        format!(
            "Usage: prompt_tokens={} completion_tokens={} total_tokens={} context_tokens={} estimated_cost=${:.4}",
            state.usage.prompt_tokens,
            state.usage.completion_tokens,
            total_tokens,
            state.conversation.token_estimate,
            est_cost
        ),
    );
}

fn show_metrics(state: &mut AgentState) {
    let total_tokens = state.usage.prompt_tokens + state.usage.completion_tokens;
    let est_cost = estimated_usage_cost(state);
    let queued = state
        .jobs
        .iter()
        .filter(|j| matches!(j.status, JobStatus::Queued | JobStatus::Running))
        .count();
    log(
        state,
        LogLevel::Info,
        format!(
            "tokens={} cost=${:.4} context_tokens={} jobs_active={}",
            total_tokens, est_cost, state.conversation.token_estimate, queued
        ),
    );
}

fn show_theme(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!("Theme: {}. Use /theme <dark|light>.", state.theme.as_str()),
    );
}

fn set_theme(state: &mut AgentState, cmd: &str) {
    let value = cmd.strip_prefix("/theme").map(str::trim).unwrap_or("");
    let Some(theme) = UiTheme::parse(value) else {
        log(state, LogLevel::Warn, "Usage: /theme <dark|light>");
        return;
    };
    state.theme = theme;
    log(
        state,
        LogLevel::Success,
        format!("Theme set to {}", theme.as_str()),
    );
    persistence::save_or_log(state);
}

fn show_color(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!(
            "Accent color: {}. Use /color <orange|blue|green|violet|rose>.",
            state.accent.as_str()
        ),
    );
}

fn set_color(state: &mut AgentState, cmd: &str) {
    let value = cmd.strip_prefix("/color").map(str::trim).unwrap_or("");
    let Some(accent) = UiAccent::parse(value) else {
        log(
            state,
            LogLevel::Warn,
            "Usage: /color <orange|blue|green|violet|rose>",
        );
        return;
    };
    state.accent = accent;
    log(
        state,
        LogLevel::Success,
        format!("Accent color set to {}", accent.as_str()),
    );
    persistence::save_or_log(state);
}

fn show_type(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!(
            "UI type: {}. Use /type <compact|standard|spacious>.",
            state.density.as_str()
        ),
    );
}

fn set_type(state: &mut AgentState, cmd: &str) {
    let value = cmd.strip_prefix("/type").map(str::trim).unwrap_or("");
    let Some(density) = UiDensity::parse(value) else {
        log(
            state,
            LogLevel::Warn,
            "Usage: /type <compact|standard|spacious>",
        );
        return;
    };
    state.density = density;
    log(
        state,
        LogLevel::Success,
        format!("UI type set to {}", density.as_str()),
    );
    persistence::save_or_log(state);
}

fn show_session(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!(
            "Session: {}",
            state.session_name.as_deref().unwrap_or("untitled session")
        ),
    );
}

fn rename_session(state: &mut AgentState, cmd: &str) {
    let value = cmd
        .strip_prefix("/session rename")
        .or_else(|| cmd.strip_prefix("/rename"))
        .map(str::trim)
        .unwrap_or("");
    if value.is_empty() {
        log(state, LogLevel::Warn, "Usage: /rename <session name>");
        return;
    }

    state.session_name = Some(value.chars().take(80).collect());
    log(
        state,
        LogLevel::Success,
        format!(
            "Session renamed to {}",
            state.session_name.as_deref().unwrap_or("untitled session")
        ),
    );
    persistence::save_or_log(state);
}

fn show_profile(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!("Permission profile: {}", state.permission_profile.as_str()),
    );
}

fn set_profile(state: &mut AgentState, cmd: &str) {
    let value = cmd.strip_prefix("/profile").map(str::trim).unwrap_or("");
    let Some(profile) = PermissionProfile::parse(value) else {
        log(
            state,
            LogLevel::Warn,
            "Usage: /profile <read-only|workspace-auto|full-access>",
        );
        return;
    };
    state.permission_profile = profile;
    state.ui.auto_approve = matches!(profile, PermissionProfile::FullAccess);
    log(
        state,
        LogLevel::Success,
        format!("Permission profile set to {}", profile.as_str()),
    );
    persistence::save_or_log(state);
}

fn run_swarm_now(state: &mut AgentState, cmd: &str, agent: Option<&mut Agent>) {
    let prompt = cmd.strip_prefix("/swarm").map(str::trim).unwrap_or("");
    if prompt.is_empty() {
        log(state, LogLevel::Warn, "Usage: /swarm <task>");
        return;
    }
    let Some(agent) = agent else {
        log(state, LogLevel::Warn, "Agent unavailable.");
        return;
    };

    match agent.run_swarm(prompt) {
        Ok(outputs) => {
            log(state, LogLevel::Success, "Swarm completed.");
            for (role, text) in outputs {
                log(state, LogLevel::Info, format!("[{}]", role));
                for line in text.lines().take(20) {
                    log(state, LogLevel::Info, line.to_string());
                }
            }
        }
        Err(e) => log(state, LogLevel::Error, format!("Swarm failed: {}", e)),
    }
}

fn handle_job(state: &mut AgentState, cmd: &str) {
    let rest = cmd.strip_prefix("/job").map(str::trim).unwrap_or("");

    if rest == "cancel all" {
        let mut ids = Vec::new();
        for req in &state.job_queue {
            ids.push(req.id);
        }
        state.job_queue.clear();
        for id in ids {
            if let Some(job) = state.jobs.iter_mut().find(|j| j.id == id) {
                job.status = JobStatus::Cancelled;
            }
        }
        log(state, LogLevel::Info, "Cancelled queued jobs.");
        persistence::save_or_log(state);
        return;
    }

    if let Some(arg) = rest.strip_prefix("resume ") {
        let Ok(id) = arg.trim().parse::<u64>() else {
            log(state, LogLevel::Warn, "Usage: /job resume <id>");
            return;
        };
        let Some(old) = state.jobs.iter().find(|j| j.id == id).cloned() else {
            log(state, LogLevel::Warn, format!("Job #{} not found.", id));
            return;
        };
        queue_job(state, old.kind, old.input);
        return;
    }

    if let Some(arg) = rest.strip_prefix("swarm ") {
        let arg = arg.trim();
        if arg.is_empty() {
            log(state, LogLevel::Warn, "Usage: /job swarm <task>");
            return;
        }
        queue_job(state, JobKind::Swarm, arg.to_string());
        return;
    }

    if let Some(arg) = rest.strip_prefix("test") {
        queue_job(state, JobKind::Test, arg.trim().to_string());
        return;
    }

    log(
        state,
        LogLevel::Warn,
        "Usage: /job test [target] | /job swarm <task> | /job resume <id> | /job cancel all",
    );
}

fn queue_job(state: &mut AgentState, kind: JobKind, input: String) {
    let id = state.next_job_id;
    state.next_job_id += 1;
    state.jobs.push(JobRecord {
        id,
        kind: kind.clone(),
        input: input.clone(),
        status: JobStatus::Queued,
        output: None,
    });
    state.job_queue.push(JobRequest { id, kind, input });
    log(state, LogLevel::Info, format!("Queued job #{}", id));
    persistence::save_or_log(state);
}

fn show_jobs(state: &mut AgentState) {
    if state.jobs.is_empty() {
        log(state, LogLevel::Info, "No jobs yet.");
        return;
    }

    let rows: Vec<String> = state
        .jobs
        .iter()
        .rev()
        .take(15)
        .map(|job| {
            let status = match job.status {
                JobStatus::Queued => "queued",
                JobStatus::Running => "running",
                JobStatus::Done => "done",
                JobStatus::Failed => "failed",
                JobStatus::Cancelled => "cancelled",
            };
            format!(
                "#{} [{}] {} - {}",
                job.id,
                job.kind.as_str(),
                status,
                compact_line(&job.input, 80)
            )
        })
        .collect();

    for row in rows {
        log(state, LogLevel::Info, row);
    }
}

fn show_plan(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!("Plan mode: {}", if state.plan_mode { "on" } else { "off" }),
    );
    if state.plan_items.is_empty() {
        log(state, LogLevel::Info, "Plan is empty.");
        return;
    }
    let rows: Vec<String> = state
        .plan_items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            format!(
                "{}. [{}] {}",
                idx + 1,
                if item.done {
                    "x"
                } else if item.active {
                    ">"
                } else {
                    " "
                },
                item.text
            )
        })
        .collect();
    for row in rows {
        log(state, LogLevel::Info, row);
    }
}

fn show_plan_mode(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!(
            "Plan mode: {}. Use /plan mode <on|off>.",
            if state.plan_mode { "on" } else { "off" }
        ),
    );
}

fn set_plan_mode(state: &mut AgentState, cmd: &str) {
    let value = cmd.strip_prefix("/plan mode").map(str::trim).unwrap_or("");
    let enabled = match value.to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => true,
        "off" | "false" | "no" | "0" => false,
        _ => {
            log(state, LogLevel::Warn, "Usage: /plan mode <on|off>");
            return;
        }
    };
    state.plan_mode = enabled;
    log(
        state,
        LogLevel::Success,
        format!(
            "Plan mode {}. Agent runs will {}.",
            if enabled { "enabled" } else { "disabled" },
            if enabled {
                "inspect safely and return a plan without edits"
            } else {
                "use the normal implementation loop"
            }
        ),
    );
    persistence::save_or_log(state);
}

fn plan_add(state: &mut AgentState, cmd: &str) {
    let text = cmd.strip_prefix("/plan add").map(str::trim).unwrap_or("");
    if text.is_empty() {
        log(state, LogLevel::Warn, "Usage: /plan add <text>");
        return;
    }
    state.plan_items.push(PlanItem {
        text: text.to_string(),
        done: false,
        active: state.plan_items.is_empty(),
    });
    log(state, LogLevel::Success, "Plan item added.");
    persistence::save_or_log(state);
}

fn plan_done(state: &mut AgentState, cmd: &str) {
    let idx = cmd.strip_prefix("/plan done").map(str::trim).unwrap_or("");
    let Ok(n) = idx.parse::<usize>() else {
        log(state, LogLevel::Warn, "Usage: /plan done <id>");
        return;
    };
    if n == 0 || n > state.plan_items.len() {
        log(state, LogLevel::Warn, "Plan item out of range.");
        return;
    }
    if let Some(item) = state.plan_items.get_mut(n - 1) {
        item.done = true;
        item.active = false;
    }
    if let Some(next) = state
        .plan_items
        .iter_mut()
        .find(|item| !item.done && !item.active)
    {
        next.active = true;
    }
    log(
        state,
        LogLevel::Success,
        format!("Plan item {} marked done.", n),
    );
    persistence::save_or_log(state);
}

fn plan_clear(state: &mut AgentState) {
    state.plan_items.clear();
    log(state, LogLevel::Info, "Plan cleared.");
    persistence::save_or_log(state);
}

fn compact_line(s: &str, max: usize) -> String {
    let flat = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= max {
        flat
    } else {
        let mut out: String = flat.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

fn show_autofix(state: &mut AgentState) {
    log(
        state,
        LogLevel::Info,
        format!("Auto-eval: {}", if state.auto_eval { "on" } else { "off" }),
    );
}

fn set_autofix(state: &mut AgentState, cmd: &str) {
    let value = cmd.strip_prefix("/autofix").map(str::trim).unwrap_or("");
    match value {
        "on" => state.auto_eval = true,
        "off" => state.auto_eval = false,
        _ => {
            log(state, LogLevel::Warn, "Usage: /autofix on|off");
            return;
        }
    }
    show_autofix(state);
    persistence::save_or_log(state);
}

fn run_triage_agent(state: &mut AgentState, cmd: &str) {
    let user_args = cmd
        .strip_prefix("/triage")
        .or_else(|| cmd.strip_prefix("/traige"))
        .map(str::trim)
        .unwrap_or("");

    let objective = if user_args.is_empty() {
        "Run full triage for this repo with sensible defaults.".to_string()
    } else {
        format!("Run triage with user intent/options: {user_args}")
    };

    let prompt = format!(
        "You are running an end-to-end GitHub triage workflow for the current repository.\n\
         Objective: {objective}\n\
         \n\
         Requirements:\n\
         1) Use tools (shell/read/write) and keep everything inside this repo context.\n\
         2) Verify `gh` is installed and authenticated. If not, stop and provide exact command to fix.\n\
         3) Resolve owner/repo via `gh repo view --json nameWithOwner,url,defaultBranchRef`.\n\
         4) Collect current PR and issue snapshots (open by default) using `gh pr list` and `gh issue list` with JSON fields.\n\
         5) Run `osmogrep triage` with robust defaults unless overridden by user intent:\n\
            - `--state open`\n\
            - `--limit 3000`\n\
            - `--deep-review-all`\n\
            - `--incremental`\n\
            - `--state-file .context/triage-state-<owner_repo>.json`\n\
            - include `--vision ./VISION.md` only if file exists.\n\
         6) If triage output is large, summarize top/bottom/high-risk items without losing key signals.\n\
         7) If user intent clearly asks to apply labels/comments, include `--apply-actions --comment-actions`.\n\
         \n\
         Output format (strict markdown):\n\
         - `## Triage Summary`\n\
         - `## Repo Snapshot`\n\
         - `## Top PR Candidates`\n\
         - `## Duplicate Clusters`\n\
         - `## Vision Drift / Reject Candidates`\n\
         - `## Action Plan`\n\
         - `## Commands Run`\n\
         - `## Next Steps`\n\
         \n\
         Keep content actionable and concise. Include concrete PR/Issue numbers and links where available."
    );

    state.ui.queued_agent_prompts.push_back(prompt);
    state.ui.queue_paused = false;
    log(
        state,
        LogLevel::Info,
        "Queued autonomous triage workflow. It will stream tool calls and produce a markdown report.",
    );
}

#[derive(Debug, Deserialize)]
struct GhActor {
    login: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GhLabel {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhPrRow {
    number: u64,
    title: Option<String>,
    url: Option<String>,
    is_draft: Option<bool>,
    review_decision: Option<String>,
    updated_at: Option<String>,
    author: Option<GhActor>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhIssueRow {
    number: u64,
    title: Option<String>,
    url: Option<String>,
    updated_at: Option<String>,
    author: Option<GhActor>,
    labels: Option<Vec<GhLabel>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhRepoRef {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct GhRepoInfo {
    name_with_owner: Option<String>,
    url: Option<String>,
    default_branch_ref: Option<GhRepoRef>,
}

fn handle_gh_command(state: &mut AgentState, cmd: &str) {
    let rest = cmd.strip_prefix("/gh").map(str::trim).unwrap_or("");
    if rest.is_empty() || rest == "status" || rest == "check" {
        gh_status(state);
        return;
    }

    if let Some(arg) = rest.strip_prefix("prs") {
        gh_list_prs(state, arg.trim());
        return;
    }

    if let Some(arg) = rest.strip_prefix("issues") {
        gh_list_issues(state, arg.trim());
        return;
    }

    if let Some(arg) = rest.strip_prefix("triage") {
        gh_run_triage(state, arg.trim());
        return;
    }

    log(
        state,
        LogLevel::Warn,
        "Usage: /gh [status] | /gh prs [open|closed|merged] [limit] | /gh issues [open|closed] [limit] | /gh triage [flags] (defaults: open/3000/deep-review-all)",
    );
}

fn gh_status(state: &mut AgentState) {
    if !has_cmd("gh") {
        log(
            state,
            LogLevel::Error,
            "GitHub CLI (gh) is not installed. Install it: https://cli.github.com/",
        );
        log(
            state,
            LogLevel::Info,
            "macOS: brew install gh | Ubuntu: sudo apt-get install gh",
        );
        return;
    }

    let version = run_cmd_capture("gh", &["--version"]);
    match version {
        Ok(text) => {
            if let Some(line) = text.lines().next() {
                log(state, LogLevel::Info, format!("gh: {}", line));
            }
        }
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Failed to run gh --version: {}", e),
            );
            return;
        }
    }

    match run_cmd_capture("gh", &["auth", "status", "-h", "github.com"]) {
        Ok(_) => log(state, LogLevel::Success, "GitHub auth: ok"),
        Err(e) => {
            log(
                state,
                LogLevel::Warn,
                format!("GitHub auth not ready: {}. Run: gh auth login", e),
            );
            return;
        }
    }

    match gh_repo_info() {
        Ok(repo) => {
            let name = repo
                .name_with_owner
                .unwrap_or_else(|| "(unknown repo)".to_string());
            let url = repo.url.unwrap_or_else(|| "(unknown url)".to_string());
            let branch = repo
                .default_branch_ref
                .and_then(|r| r.name)
                .unwrap_or_else(|| "(unknown)".to_string());
            log(
                state,
                LogLevel::Info,
                format!("Repo: {} [{}] {}", name, branch, url),
            );
        }
        Err(e) => {
            log(
                state,
                LogLevel::Warn,
                format!(
                    "Could not resolve repo from current directory: {}. Run this inside a cloned GitHub repo.",
                    e
                ),
            );
        }
    }
}

fn gh_list_prs(state: &mut AgentState, arg: &str) {
    if !ensure_gh_ready(state) {
        return;
    }

    let mut pr_state = "open".to_string();
    let mut limit = 30usize;
    for tok in arg.split_whitespace() {
        match tok {
            "open" | "closed" | "merged" => pr_state = tok.to_string(),
            "all" => pr_state = "open".to_string(),
            _ => {
                if let Ok(n) = tok.parse::<usize>() {
                    limit = n.clamp(1, 500);
                }
            }
        }
    }

    let limit_s = limit.to_string();
    let args = [
        "pr",
        "list",
        "--state",
        pr_state.as_str(),
        "--limit",
        limit_s.as_str(),
        "--json",
        "number,title,url,isDraft,reviewDecision,updatedAt,author",
    ];

    let output = match run_cmd_capture("gh", &args) {
        Ok(v) => v,
        Err(e) => {
            log(state, LogLevel::Error, format!("Failed to list PRs: {}", e));
            return;
        }
    };

    let prs: Vec<GhPrRow> = match serde_json::from_str(&output) {
        Ok(v) => v,
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Failed to parse PR list JSON: {}", e),
            );
            return;
        }
    };

    log(
        state,
        LogLevel::Info,
        format!("PRs [{}] count={}", pr_state, prs.len()),
    );
    for pr in prs {
        let title = compact_line(pr.title.as_deref().unwrap_or(""), 72);
        let author = pr
            .author
            .and_then(|a| a.login)
            .unwrap_or_else(|| "unknown".to_string());
        let review = pr
            .review_decision
            .unwrap_or_else(|| "UNREVIEWED".to_string());
        let draft = if pr.is_draft.unwrap_or(false) {
            " draft"
        } else {
            ""
        };
        let updated = pr.updated_at.unwrap_or_else(|| "-".to_string());
        log(
            state,
            LogLevel::Info,
            format!(
                "#{} [{}{}] {} (@{}, {})",
                pr.number, review, draft, title, author, updated
            ),
        );
        if let Some(url) = pr.url {
            log(state, LogLevel::Info, format!("  {}", url));
        }
    }
}

fn gh_list_issues(state: &mut AgentState, arg: &str) {
    if !ensure_gh_ready(state) {
        return;
    }

    let mut issue_state = "open".to_string();
    let mut limit = 30usize;
    for tok in arg.split_whitespace() {
        match tok {
            "open" | "closed" => issue_state = tok.to_string(),
            "all" => issue_state = "open".to_string(),
            _ => {
                if let Ok(n) = tok.parse::<usize>() {
                    limit = n.clamp(1, 500);
                }
            }
        }
    }

    let limit_s = limit.to_string();
    let args = [
        "issue",
        "list",
        "--state",
        issue_state.as_str(),
        "--limit",
        limit_s.as_str(),
        "--json",
        "number,title,url,updatedAt,author,labels",
    ];

    let output = match run_cmd_capture("gh", &args) {
        Ok(v) => v,
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Failed to list issues: {}", e),
            );
            return;
        }
    };

    let issues: Vec<GhIssueRow> = match serde_json::from_str(&output) {
        Ok(v) => v,
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Failed to parse issue list JSON: {}", e),
            );
            return;
        }
    };

    log(
        state,
        LogLevel::Info,
        format!("Issues [{}] count={}", issue_state, issues.len()),
    );
    for issue in issues {
        let title = compact_line(issue.title.as_deref().unwrap_or(""), 72);
        let author = issue
            .author
            .and_then(|a| a.login)
            .unwrap_or_else(|| "unknown".to_string());
        let labels = issue
            .labels
            .unwrap_or_default()
            .into_iter()
            .filter_map(|l| l.name)
            .take(3)
            .collect::<Vec<_>>();
        let label_text = if labels.is_empty() {
            String::new()
        } else {
            format!(" labels={}", labels.join(","))
        };
        let updated = issue.updated_at.unwrap_or_else(|| "-".to_string());
        log(
            state,
            LogLevel::Info,
            format!(
                "#{} {} (@{}, {}{})",
                issue.number, title, author, updated, label_text
            ),
        );
        if let Some(url) = issue.url {
            log(state, LogLevel::Info, format!("  {}", url));
        }
    }
}

fn gh_run_triage(state: &mut AgentState, arg: &str) {
    if !ensure_gh_ready(state) {
        return;
    }

    let repo = match gh_repo_info() {
        Ok(info) => info.name_with_owner.unwrap_or_default(),
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Cannot resolve repo for triage: {}", e),
            );
            return;
        }
    };
    if repo.is_empty() {
        log(
            state,
            LogLevel::Error,
            "Cannot resolve owner/repo from current directory.",
        );
        return;
    }

    let mut pass_through: Vec<String> = arg
        .split_whitespace()
        .filter(|t| !t.is_empty())
        .map(|s| s.to_string())
        .collect();

    let has_repo = has_flag(&pass_through, "--repo");
    let has_json_only = has_flag(&pass_through, "--json-only");
    let has_state_file = has_flag(&pass_through, "--state-file");
    let has_incremental = has_flag(&pass_through, "--incremental");
    let has_state = has_flag(&pass_through, "--state");
    let has_limit = has_flag(&pass_through, "--limit");
    let has_deep_review_top = has_flag(&pass_through, "--deep-review-top");
    let has_deep_review_all = has_flag(&pass_through, "--deep-review-all");
    let has_out = has_flag(&pass_through, "--out");
    let has_vision = has_flag(&pass_through, "--vision");

    let repo_slug = repo.replace('/', "_");
    let context_dir = state.repo_root.join(".context");
    let _ = fs::create_dir_all(&context_dir);
    let report_json_path = context_dir.join(format!("triage-report-{}.json", repo_slug));
    let report_md_path = context_dir.join(format!("triage-brief-{}.md", repo_slug));
    let vision_default = state.repo_root.join("VISION.md");

    let mut args: Vec<String> = vec!["triage".to_string()];
    if !has_repo {
        args.push("--repo".to_string());
        args.push(repo.clone());
    }
    if !has_state {
        args.push("--state".to_string());
        args.push("open".to_string());
    }
    if !has_limit {
        args.push("--limit".to_string());
        args.push("3000".to_string());
    }
    if !has_deep_review_all && !has_deep_review_top {
        args.push("--deep-review-all".to_string());
    }
    if !has_incremental {
        args.push("--incremental".to_string());
    }
    if !has_state_file {
        args.push("--state-file".to_string());
        args.push(format!(".context/triage-state-{}.json", repo_slug));
    }
    if !has_out {
        args.push("--out".to_string());
        args.push(report_json_path.display().to_string());
    }
    if !has_vision && vision_default.exists() {
        args.push("--vision".to_string());
        args.push("./VISION.md".to_string());
    }
    args.append(&mut pass_through);
    if !has_json_only {
        args.push("--json-only".to_string());
    }

    log(
        state,
        LogLevel::Info,
        format!("Running triage for {} ...", repo),
    );

    let exe = match env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Unable to resolve osmogrep executable: {}", e),
            );
            return;
        }
    };

    let out = match Command::new(exe)
        .args(args.iter().map(|s| s.as_str()))
        .current_dir(&state.repo_root)
        .output()
    {
        Ok(o) => o,
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Failed to start triage: {}", e),
            );
            return;
        }
    };

    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let msg = if !err.is_empty() { err } else { stdout };
        log(state, LogLevel::Error, format!("Triage failed: {}", msg));
        return;
    }

    let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let report: Value = match serde_json::from_str(&raw) {
        Ok(v) => v,
        Err(e) => {
            log(
                state,
                LogLevel::Error,
                format!("Triage output parse error: {}", e),
            );
            return;
        }
    };

    let scanned_prs = report
        .get("scanned_prs")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let scanned_issues = report
        .get("scanned_issues")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let dupes = report
        .get("duplicate_pairs")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    let actions = report
        .get("planned_actions")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    let applied = report
        .get("applied_action_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);

    log(
        state,
        LogLevel::Success,
        format!(
            "Triage done: PRs={} Issues={} Duplicates={} PlannedActions={} AppliedActions={}",
            scanned_prs, scanned_issues, dupes, actions, applied
        ),
    );

    if let Some(ranked) = report.get("ranked_prs").and_then(Value::as_array) {
        for pr in ranked.iter().take(12) {
            let number = pr.get("number").and_then(Value::as_u64).unwrap_or(0);
            let score = pr.get("score").and_then(Value::as_f64).unwrap_or(0.0);
            let decision = pr
                .get("decision")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            let title = compact_line(pr.get("title").and_then(Value::as_str).unwrap_or(""), 68);
            log(
                state,
                LogLevel::Info,
                format!("#{} [{:.1}] {} ({})", number, score, title, decision),
            );
        }
    }

    match write_triage_brief(&report, &repo, &report_md_path) {
        Ok(_) => log(
            state,
            LogLevel::Success,
            format!(
                "Wrote triage brief: {}",
                report_md_path
                    .strip_prefix(&state.repo_root)
                    .unwrap_or(&report_md_path)
                    .display()
            ),
        ),
        Err(e) => log(
            state,
            LogLevel::Warn,
            format!("Could not write triage brief markdown: {}", e),
        ),
    }
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|t| t == flag)
}

fn write_triage_brief(report: &Value, repo: &str, path: &PathBuf) -> Result<(), String> {
    let scanned_prs = report
        .get("scanned_prs")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let scanned_issues = report
        .get("scanned_issues")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let duplicates = report
        .get("duplicate_pairs")
        .and_then(Value::as_array)
        .map(|a| a.len())
        .unwrap_or(0);
    let applied = report
        .get("applied_action_count")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let generated_at = report
        .get("generated_at")
        .and_then(Value::as_str)
        .unwrap_or("-");

    let mut md = String::new();
    md.push_str("# PR/Issue Triage Brief\n\n");
    md.push_str(&format!("- Repo: `{}`\n", repo));
    md.push_str(&format!("- Generated: `{}`\n", generated_at));
    md.push_str(&format!(
        "- Scanned: **{} PRs**, **{} Issues**\n",
        scanned_prs, scanned_issues
    ));
    md.push_str(&format!("- Duplicate pairs: **{}**\n", duplicates));
    md.push_str(&format!("- Applied actions: **{}**\n\n", applied));

    md.push_str("## Top PR Candidates\n\n");
    if let Some(ranked) = report.get("ranked_prs").and_then(Value::as_array) {
        if ranked.is_empty() {
            md.push_str("_No PR rankings in report._\n\n");
        } else {
            for pr in ranked.iter().take(20) {
                let number = pr.get("number").and_then(Value::as_u64).unwrap_or(0);
                let score = pr.get("score").and_then(Value::as_f64).unwrap_or(0.0);
                let decision = pr
                    .get("decision")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown");
                let title = pr
                    .get("title")
                    .and_then(Value::as_str)
                    .map(|s| compact_line(s, 110))
                    .unwrap_or_else(|| "(untitled)".to_string());
                let url = pr.get("url").and_then(Value::as_str).unwrap_or("");
                if url.is_empty() {
                    md.push_str(&format!(
                        "- #{} [{:.1}] {} ({})\n",
                        number, score, title, decision
                    ));
                } else {
                    md.push_str(&format!(
                        "- [#{}]({}) [{:.1}] {} ({})\n",
                        number, url, score, title, decision
                    ));
                }
            }
            md.push('\n');
        }
    }

    md.push_str("## Duplicate Clusters (Top Pairs)\n\n");
    if let Some(pairs) = report.get("duplicate_pairs").and_then(Value::as_array) {
        if pairs.is_empty() {
            md.push_str("_No probable duplicates found._\n\n");
        } else {
            for pair in pairs.iter().take(25) {
                let l_num = pair.get("left_number").and_then(Value::as_u64).unwrap_or(0);
                let l_title = compact_line(
                    pair.get("left_title").and_then(Value::as_str).unwrap_or(""),
                    90,
                );
                let l_url = pair.get("left_url").and_then(Value::as_str).unwrap_or("");
                let r_num = pair
                    .get("right_number")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let r_title = compact_line(
                    pair.get("right_title")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    90,
                );
                let r_url = pair.get("right_url").and_then(Value::as_str).unwrap_or("");
                let sim = pair
                    .get("similarity")
                    .and_then(Value::as_f64)
                    .unwrap_or(0.0);

                let left = if l_url.is_empty() {
                    format!("#{} {}", l_num, l_title)
                } else {
                    format!("[#{}]({}) {}", l_num, l_url, l_title)
                };
                let right = if r_url.is_empty() {
                    format!("#{} {}", r_num, r_title)
                } else {
                    format!("[#{}]({}) {}", r_num, r_url, r_title)
                };
                md.push_str(&format!("- {:.2}: {} ↔ {}\n", sim, left, right));
            }
            md.push('\n');
        }
    }

    md.push_str("## Vision Drift / Reject Candidates\n\n");
    if let Some(ranked) = report.get("ranked_prs").and_then(Value::as_array) {
        let mut any = false;
        for pr in ranked {
            let decision = pr
                .get("decision")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_ascii_lowercase();
            if !(decision.contains("reject") || decision.contains("hold")) {
                continue;
            }
            any = true;
            let number = pr.get("number").and_then(Value::as_u64).unwrap_or(0);
            let score = pr.get("score").and_then(Value::as_f64).unwrap_or(0.0);
            let title = compact_line(pr.get("title").and_then(Value::as_str).unwrap_or(""), 95);
            let url = pr.get("url").and_then(Value::as_str).unwrap_or("");
            let rationale = pr
                .get("rationale")
                .and_then(Value::as_array)
                .and_then(|arr| arr.first())
                .and_then(Value::as_str)
                .unwrap_or("See report JSON for full rationale.");
            if url.is_empty() {
                md.push_str(&format!(
                    "- #{} [{:.1}] {} ({})\n",
                    number, score, title, decision
                ));
            } else {
                md.push_str(&format!(
                    "- [#{}]({}) [{:.1}] {} ({})\n",
                    number, url, score, title, decision
                ));
            }
            md.push_str(&format!("  - {}\n", compact_line(rationale, 140)));
        }
        if !any {
            md.push_str("_No explicit reject/hold candidates from current scoring._\n");
        }
        md.push('\n');
    }

    md.push_str("## Action Plan\n\n");
    if let Some(actions) = report.get("planned_actions").and_then(Value::as_array) {
        if actions.is_empty() {
            md.push_str("_No actions planned._\n");
        } else {
            for action in actions.iter().take(40) {
                let number = action
                    .get("item_number")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
                let kind = action
                    .get("item_kind")
                    .and_then(Value::as_str)
                    .unwrap_or("item");
                let action_type = action
                    .get("action_type")
                    .and_then(Value::as_str)
                    .unwrap_or("action");
                let value = action.get("value").and_then(Value::as_str).unwrap_or("-");
                let reason = action.get("reason").and_then(Value::as_str).unwrap_or("-");
                md.push_str(&format!(
                    "- {} #{}: `{}` => `{}` ({})\n",
                    kind,
                    number,
                    action_type,
                    value,
                    compact_line(reason, 120)
                ));
            }
        }
    }

    fs::write(path, md).map_err(|e| e.to_string())
}

fn ensure_gh_ready(state: &mut AgentState) -> bool {
    if !has_cmd("gh") {
        log(
            state,
            LogLevel::Error,
            "GitHub CLI (gh) is not installed. Install it: https://cli.github.com/",
        );
        return false;
    }
    if let Err(e) = run_cmd_capture("gh", &["auth", "status", "-h", "github.com"]) {
        log(
            state,
            LogLevel::Error,
            format!("GitHub CLI auth required: {}. Run: gh auth login", e),
        );
        return false;
    }
    true
}

fn gh_repo_info() -> Result<GhRepoInfo, String> {
    let raw = run_cmd_capture(
        "gh",
        &[
            "repo",
            "view",
            "--json",
            "nameWithOwner,url,defaultBranchRef",
        ],
    )?;
    serde_json::from_str::<GhRepoInfo>(&raw).map_err(|e| e.to_string())
}

fn run_cmd_capture(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let msg = if err.is_empty() {
            format!("{} exited with {}", cmd, out.status)
        } else {
            err
        };
        return Err(msg);
    }
    Ok(String::from_utf8_lossy(&out.stdout).to_string())
}

fn open_nv(state: &mut AgentState, cmd: &str) {
    crate::editor::open(state, cmd)
}

pub(crate) fn shell_escape(s: &str) -> String {
    if s.is_empty() {
        return "''".to_string();
    }
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        return s.to_string();
    }
    let escaped = s.replace('\'', "'\"'\"'");
    format!("'{}'", escaped)
}

fn has_cmd(name: &str) -> bool {
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {} >/dev/null 2>&1", name))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn enter_api_key_mode(state: &mut AgentState) {
    state.ui.input.clear();
    state.ui.input_mode = InputMode::ApiKey;
    state.ui.input_masked = true;
    state.ui.input_placeholder = Some("Enter provider API key".into());

    log(
        state,
        LogLevel::Info,
        "Enter your active provider API key and press Enter.",
    );
}

fn voice_status(state: &mut AgentState) {
    state.voice.visible = true;
    let status = state.voice.status.clone().unwrap_or_else(|| "idle".into());

    log(
        state,
        LogLevel::Info,
        format!(
            "Voice: {} (connected: {}, url: {}, model: {})",
            if state.voice.enabled { "on" } else { "off" },
            state.voice.connected,
            state.voice.url,
            state.voice.model
        ),
    );
    log(state, LogLevel::Info, status);
}

fn voice_on(state: &mut AgentState, voice_tx: Option<&Sender<VoiceCommand>>) {
    state.voice.visible = true;
    if state.voice.enabled {
        log(state, LogLevel::Info, "Voice already enabled.");
        return;
    }

    if let Some(tx) = voice_tx {
        let _ = tx.send(VoiceCommand::Start {
            url: state.voice.url.clone(),
            model: state.voice.model.clone(),
        });
        state.voice.enabled = true;
        log(state, LogLevel::Info, "Starting voice input...");
    } else {
        log(state, LogLevel::Error, "Voice channel unavailable.");
    }
}

fn voice_off(state: &mut AgentState, voice_tx: Option<&Sender<VoiceCommand>>) {
    state.voice.visible = true;
    if !state.voice.enabled {
        log(state, LogLevel::Info, "Voice already disabled.");
        return;
    }

    if let Some(tx) = voice_tx {
        let _ = tx.send(VoiceCommand::Stop);
        state.voice.enabled = false;
        log(state, LogLevel::Info, "Stopping voice input...");
    } else {
        log(state, LogLevel::Error, "Voice channel unavailable.");
    }
}
pub fn update_command_hints(state: &mut AgentState) {
    if state.ui.panel.is_some()
        || state.ui.experience.is_some()
        || state.ui.input_mode == InputMode::ApiKey
    {
        state.ui.command_items.clear();
        return;
    }
    let input = normalize_command_prefix(state.ui.input.trim());
    let prev_selected = state.ui.command_selected;
    let (items, selected) = command_hints_for(&input, prev_selected);

    state.ui.command_items = items;
    state.ui.command_selected = selected;
}

fn command_hints_for(input: &str, prev_selected: usize) -> (Vec<CommandItem>, usize) {
    if !input.starts_with('/') {
        return (Vec::new(), 0);
    }

    let mut all = command_palette_items().to_vec();
    if input != "/" {
        all.extend_from_slice(advanced_command_items());
    }
    if all.iter().any(|item| item.cmd == input) || input == "/plan" {
        return (Vec::new(), 0);
    }

    let mut items = Vec::new();
    for item in &all {
        if input == "/" || item.cmd.starts_with(input) {
            items.push(*item);
        }
    }

    if items.is_empty() {
        for item in &all {
            if item.cmd.contains(input)
                || item
                    .desc
                    .to_ascii_lowercase()
                    .contains(&input[1..].to_ascii_lowercase())
            {
                items.push(*item);
            }
        }
    }

    let selected = if items.is_empty() {
        0
    } else {
        prev_selected.min(items.len() - 1)
    };

    (items, selected)
}

pub(crate) fn command_palette_items() -> &'static [CommandItem] {
    &[
        CommandItem {
            cmd: "/find",
            desc: "Find anything · context, queue, changes and workspace",
        },
        CommandItem {
            cmd: "/help",
            desc: "Browse workspace controls",
        },
        CommandItem {
            cmd: "/new",
            desc: "Start a fresh conversation",
        },
        CommandItem {
            cmd: "/sessions",
            desc: "Open the session center",
        },
        CommandItem {
            cmd: "/login",
            desc: "Sign in to your OsmoGrep account in the browser",
        },
        CommandItem {
            cmd: "/model",
            desc: "Choose provider, model and reasoning",
        },
        CommandItem {
            cmd: "/permissions",
            desc: "Choose tool permissions",
        },
        CommandItem {
            cmd: "/settings",
            desc: "Configure this workspace",
        },
        CommandItem {
            cmd: "/doctor",
            desc: "Diagnose and repair setup",
        },
        CommandItem {
            cmd: "/usage",
            desc: "Inspect token and context usage",
        },
        CommandItem {
            cmd: "/diff",
            desc: "Inspect session file changes",
        },
        CommandItem {
            cmd: "/undo",
            desc: "Revert the last agent file change",
        },
        CommandItem {
            cmd: "/checkpoints",
            desc: "Review turn checkpoints and rewind options",
        },
        CommandItem {
            cmd: "/compact",
            desc: "Compress conversation context",
        },
        CommandItem {
            cmd: "/clear",
            desc: "Clear the visible transcript",
        },
        CommandItem {
            cmd: "/copy",
            desc: "Copy an assistant response",
        },
        CommandItem {
            cmd: "/workspace",
            desc: "Open editor, Mac and iPhone panes",
        },
        CommandItem {
            cmd: "/exit",
            desc: "Exit OsmoGrep",
        },
    ]
}

pub(crate) fn advanced_command_items() -> &'static [CommandItem] {
    &[
        CommandItem {
            cmd: "/context",
            desc: "Attach files, symbols, line ranges and recent output",
        },
        CommandItem {
            cmd: "/queue",
            desc: "Edit, reorder and resume queued messages",
        },
        CommandItem {
            cmd: "/changes",
            desc: "Keep or restore individual changed hunks",
        },
        CommandItem {
            cmd: "/retry",
            desc: "Edit an earlier request in a new branch",
        },
        CommandItem {
            cmd: "/pins",
            desc: "Reusable local references",
        },
        CommandItem {
            cmd: "/layout",
            desc: "Choose workspace focus and editor width",
        },
        CommandItem {
            cmd: "/timing",
            desc: "Inspect measured turn timing",
        },
        CommandItem {
            cmd: "/resume",
            desc: "Resume a saved session by ID",
        },
        CommandItem {
            cmd: "/fork",
            desc: "Branch a saved conversation by ID",
        },
        CommandItem {
            cmd: "/recover",
            desc: "Recover an interrupted run by ID",
        },
        CommandItem {
            cmd: "/rewind",
            desc: "Restore code, conversation or both from a checkpoint",
        },
        CommandItem {
            cmd: "/steer",
            desc: "Manage persistent instructions and live steering",
        },
        CommandItem {
            cmd: "/plan mode",
            desc: "Enter or leave read-only planning mode",
        },
    ]
}

fn normalize_command_prefix(input: &str) -> String {
    if let Some(rest) = input.strip_prefix('／') {
        format!("/{}", rest)
    } else if let Some(rest) = input.strip_prefix('÷') {
        format!("/{}", rest)
    } else {
        input.to_string()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn peer_notices_do_not_pollute_assistant_or_main_transcript_copy() {
        let mut logs = LogBuffer::new();
        logs.push(LogLevel::Info, "First paragraph.");
        logs.push_peer("TEAM|a durable peer message".into());
        logs.push(LogLevel::Info, "Second paragraph.");
        assert_eq!(
            latest_assistant_response(&logs, 1).as_deref(),
            Some("First paragraph.\nSecond paragraph.")
        );
        assert_eq!(
            transcript_text(&logs),
            "First paragraph.\nSecond paragraph."
        );
    }
    use super::{
        advanced_command_items, assistant_response_blocks, clear_logs, command_hints_for,
        latest_assistant_response, parse_copy_target, transcript_text, CopyTarget,
    };
    use crate::state::{LogBuffer, LogLevel};

    #[test]
    fn clearing_transcript_hides_diffs_without_losing_context_or_undo() {
        let mut state = crate::init_state();
        let change = crate::state::DiffSnapshot {
            tool: "write_file".into(),
            target: "example.py".into(),
            before: String::new(),
            after: "print('hello')\n".into(),
        };
        state.ui.diff_active = true;
        state.ui.set_diff_snapshot(vec![change.clone()]);
        state.session_changes.push(change.clone());
        state.undo_stack.push(change);
        state
            .conversation
            .messages
            .push(serde_json::json!({"role":"user", "content":"Keep this context"}));
        let history = state.conversation.messages.clone();
        state.ui.user_turns = 2;
        state.ui.transcript_selection = Some([[0, 0], [10, 3]]);
        state.ui.exec_scroll = 3;
        state.ui.follow_tail = false;
        state.ui.streaming_buffer = "previous output\nold tail".into();
        state.ui.streaming_transcript = state.ui.streaming_buffer.clone();
        state.ui.streaming_lines_logged = 1;
        state.logs.push(LogLevel::Info, "old output");

        clear_logs(&mut state);

        assert!(!state.ui.diff_active);
        assert!(state.ui.diff_snapshot().is_empty());
        assert!(state.ui.transcript_selection.is_none());
        assert!(state.ui.follow_tail);
        assert_eq!(state.ui.exec_scroll, usize::MAX);
        assert!(state.ui.streaming_buffer.is_empty());
        assert_eq!(state.ui.streaming_lines_logged, 0);
        assert_eq!(state.ui.streaming_transcript, "previous output\nold tail");
        assert_eq!(transcript_text(&state.logs), "Logs cleared.");
        assert_eq!(state.session_changes.len(), 1);
        assert_eq!(state.undo_stack[0].after, "print('hello')\n");
        assert_eq!(state.conversation.messages, history);
        assert_eq!(state.ui.user_turns, 2);

        super::show_session_diff(&mut state);
        assert!(state.ui.diff_active);
        assert_eq!(state.ui.diff_snapshot()[0].after, "print('hello')\n");
    }

    #[test]
    fn advanced_controls_are_searchable_without_cluttering_the_main_menu() {
        let (items, selected) = command_hints_for("/pla", 0);

        assert_eq!(selected, 0);
        assert!(!items.iter().any(|item| item.cmd == "/plan"));
        assert!(items.iter().any(|item| item.cmd == "/plan mode"));
        let (main, _) = command_hints_for("/", 0);
        assert_eq!(main.len(), 18);
        assert!(!main.iter().any(|item| item.cmd == "/plan mode"));
        for command in advanced_command_items() {
            let (found, _) = command_hints_for(&command.cmd[..command.cmd.len() - 1], 0);
            assert!(found.iter().any(|item| item.cmd == command.cmd));
        }
    }

    #[test]
    fn command_hints_hide_after_exact_plan_command() {
        let (items, selected) = command_hints_for("/plan", 4);

        assert!(items.is_empty());
        assert_eq!(selected, 0);
    }

    #[test]
    fn command_hints_include_copy_commands() {
        let (items, _) = command_hints_for("/cop", 0);

        assert!(items.iter().any(|item| item.cmd == "/copy"));
        assert!(!items.iter().any(|item| item.cmd == "/copy all"));
    }

    #[test]
    fn menu_exposes_controls_not_manual_agent_workflows() {
        let (items, _) = command_hints_for("/", 0);
        for manual in [
            "/test",
            "/triage",
            "/swarm",
            "/plan",
            "/plan add",
            "/plan done",
            "/plan clear",
            "/autofix",
            "/gh",
            "/q",
            "/quit",
            "/agents",
            "/team",
        ] {
            assert!(!items.iter().any(|item| item.cmd == manual), "{manual}");
        }
        assert!(items.iter().any(|item| item.cmd == "/model"));
        assert!(items.iter().any(|item| item.cmd == "/permissions"));
    }

    #[test]
    fn login_is_a_discoverable_tui_control_without_transcript_or_model_work() {
        let (items, _) = command_hints_for("/log", 0);
        assert!(items.iter().any(|item| item.cmd == "/login"));
        assert!(!super::is_transcript_command("/login"));
        assert_eq!(crate::ui::workbench::section_for("/login"), Some(22));
    }

    #[test]
    fn retired_quit_aliases_do_not_cancel_or_exit() {
        for command in ["/q", "/quit"] {
            let mut state = crate::init_state();
            state.ui.agent_running = true;
            super::handle_command(&mut state, command, None, None, None);
            assert!(!state.ui.cancel_requested);
            assert!(!state.ui.should_exit);
            assert!(transcript_text(&state.logs).contains("Escape"));
        }
    }

    #[test]
    fn copy_target_parses_latest_number_and_transcript() {
        assert!(matches!(
            parse_copy_target("").unwrap(),
            CopyTarget::LatestAssistant(1)
        ));
        assert!(matches!(
            parse_copy_target("2").unwrap(),
            CopyTarget::LatestAssistant(2)
        ));
        assert!(matches!(
            parse_copy_target("all").unwrap(),
            CopyTarget::Transcript
        ));
        assert!(parse_copy_target("0").is_err());
        assert!(parse_copy_target("wat").is_err());
    }

    #[test]
    fn assistant_blocks_skip_user_tool_and_status_lines() {
        let mut logs = LogBuffer::new();
        logs.push(LogLevel::Info, "USER|find the readme");
        logs.push(LogLevel::Success, "● (ListDir) .");
        logs.push(LogLevel::Info, "  └ ok");
        logs.push(LogLevel::Info, "· thinking");
        logs.push(LogLevel::Info, "README.md exists.");
        logs.push(LogLevel::Info, "");
        logs.push(LogLevel::Info, "- ./README.md");
        logs.push(LogLevel::Warn, "warning outside assistant output");
        logs.push(LogLevel::Info, "Second answer");

        assert_eq!(
            assistant_response_blocks(&logs),
            vec!["README.md exists.\n\n- ./README.md", "Second answer"]
        );
        assert_eq!(
            latest_assistant_response(&logs, 1).as_deref(),
            Some("Second answer")
        );
        assert_eq!(
            latest_assistant_response(&logs, 2).as_deref(),
            Some("README.md exists.\n\n- ./README.md")
        );
    }

    #[test]
    fn transcript_text_renders_user_inputs_readably() {
        let mut logs = LogBuffer::new();
        logs.push(LogLevel::Info, "USER|hi");
        logs.push(LogLevel::Info, "Hello.");

        assert_eq!(transcript_text(&logs), "> hi\nHello.");
    }
}

fn estimated_usage_cost(state: &AgentState) -> f64 {
    ((state.usage.prompt_tokens as f64) * 0.0000025)
        + ((state.usage.completion_tokens as f64) * 0.0000100)
}

fn mask_secret(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return "missing".to_string();
    }
    let suffix: String = trimmed
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("configured (...{suffix})")
}

fn current_git_branch(repo_root: &Path) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo_root)
        .args(["branch", "--show-current"])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let branch = String::from_utf8_lossy(&out.stdout).trim().to_string();
    (!branch.is_empty()).then_some(branch)
}

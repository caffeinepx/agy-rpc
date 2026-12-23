//! Per-session state machine driven by Antigravity CLI hook events.

use super::enrich;
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// How long an error stays visible before falling back to Idle.
pub const ERROR_DISPLAY_MS: u64 = 30_000;
/// Backstop for sessions without a presence lock file. Counted from the later of
/// the last hook event and the last time `liveness::reconcile` saw the lock held.
pub const STALE_SESSION_MS: u64 = 30 * 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolKind {
    Edit,
    Terminal,
    Read,
    Search,
    Web,
    Subagent,
    Plan,
    Question,
    Media,
    Mcp,
    Other,
}

impl ToolKind {
    pub fn label(self) -> &'static str {
        match self {
            ToolKind::Edit => "Editing code",
            ToolKind::Terminal => "Running a command",
            ToolKind::Read => "Reading files",
            ToolKind::Search => "Searching the codebase",
            ToolKind::Web => "Browsing the web",
            ToolKind::Subagent => "Delegating to a subagent",
            ToolKind::Plan => "Planning",
            ToolKind::Question => "Asking a question",
            ToolKind::Media => "Generating media",
            ToolKind::Mcp => "Using a tool",
            ToolKind::Other => "Working",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            ToolKind::Edit => "edit",
            ToolKind::Terminal => "terminal",
            ToolKind::Read => "read",
            ToolKind::Search => "search",
            ToolKind::Web => "web",
            ToolKind::Subagent => "subagent",
            ToolKind::Plan | ToolKind::Other | ToolKind::Media => "thinking",
            ToolKind::Question => "approval",
            ToolKind::Mcp => "mcp",
        }
    }
}

/// Maps Antigravity CLI tool names (and optional args) to an activity kind.
pub fn classify_tool(name: &str, args: Option<&Value>) -> ToolKind {
    if name == "invoke_subagent"
        && args
            .and_then(|a| a.get("TypeName").or_else(|| a.get("type_name")))
            .and_then(Value::as_str)
            == Some("image-generator")
    {
        return ToolKind::Media;
    }
    match name {
        "edit_file"
        | "write_file"
        | "replace_file_content"
        | "multi_replace_file_content"
        | "write_to_file" => ToolKind::Edit,
        "run_command" | "manage_task" | "send_command_input" | "command_status"
        | "read_terminal" => ToolKind::Terminal,
        "read_file" | "view_file" | "view_file_outline" | "view_code_item" => ToolKind::Read,
        "grep_search" | "find_by_name" | "list_dir" => ToolKind::Search,
        "search_web" | "read_url_content" => ToolKind::Web,
        "invoke_subagent" | "define_subagent" | "manage_subagents" | "send_message"
        | "run_workflow" | "swarm" => ToolKind::Subagent,
        "update_steps" | "schedule" | "task_boundary" => ToolKind::Plan,
        "ask_question" | "notify_user" => ToolKind::Question,
        "generate_image" => ToolKind::Media,
        n if n.starts_with("browser_") => ToolKind::Web,
        n if n.starts_with("mcp_") || n.contains("__") => ToolKind::Mcp,
        _ => ToolKind::Other,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Activity {
    Idle,
    Thinking,
    /// `file` / `command` are always recorded; presence decides (privacy) whether to show them.
    Tool {
        kind: ToolKind,
        name: String,
        file: Option<String>,
        command: Option<String>,
    },
    AwaitingApproval,
    Compacting,
    Error {
        kind: String,
        until_ms: u64,
    },
}

impl Activity {
    pub fn label(&self) -> String {
        match self {
            Activity::Idle => "Idle".into(),
            Activity::Thinking => "Thinking…".into(),
            Activity::Tool {
                kind: ToolKind::Mcp,
                ..
            } => match self.mcp_server() {
                Some(server) => format!("Using {server}"),
                None => ToolKind::Mcp.label().into(),
            },
            Activity::Tool { kind, .. } => kind.label().into(),
            Activity::AwaitingApproval => "Waiting for approval".into(),
            Activity::Compacting => "Compacting context".into(),
            Activity::Error { .. } => self.error_text().unwrap_or_default().into(),
        }
    }

    /// Key used by `[labels]` / `[display.states.<key>]` in the config.
    pub fn key(&self) -> &'static str {
        match self {
            Activity::Idle => "idle",
            Activity::Thinking => "thinking",
            Activity::AwaitingApproval => "approval",
            Activity::Compacting => "compacting",
            Activity::Error { .. } => "error",
            Activity::Tool { kind, .. } => match kind {
                ToolKind::Edit => "edit",
                ToolKind::Terminal => "terminal",
                ToolKind::Read => "read",
                ToolKind::Search => "search",
                ToolKind::Web => "web",
                ToolKind::Subagent => "subagent",
                ToolKind::Plan => "plan",
                ToolKind::Question => "question",
                ToolKind::Media => "media",
                ToolKind::Mcp => "mcp",
                ToolKind::Other => "other",
            },
        }
    }

    /// MCP server name for `server__tool` or `mcp_<server>_<tool>` calls.
    pub fn mcp_server(&self) -> Option<&str> {
        match self {
            Activity::Tool {
                kind: ToolKind::Mcp,
                name,
                ..
            } => {
                if let Some((s, _)) = name.split_once("__") {
                    Some(s.strip_prefix("mcp_").unwrap_or(s))
                } else if let Some(rest) = name.strip_prefix("mcp_") {
                    rest.split('_').next().filter(|s| !s.is_empty())
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Human text for an error class.
    pub fn error_text(&self) -> Option<&'static str> {
        match self {
            Activity::Error { kind, .. } => Some(match kind.as_str() {
                "rate_limit" => "Rate limited",
                "authentication_failed" => "Auth error",
                "server_error" => "Server error",
                "invalid_request" => "Request error",
                "max_token_budget" => "Hit the token budget",
                _ => "Ran into an error",
            }),
            _ => None,
        }
    }

    pub fn icon(&self) -> &'static str {
        match self {
            Activity::Idle => "idle",
            Activity::Thinking => "thinking",
            Activity::Tool { kind, .. } => kind.icon(),
            Activity::AwaitingApproval => "approval",
            Activity::Compacting => "compact",
            Activity::Error { .. } => "error",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub id: String,
    pub workspace: PathBuf,
    pub transcript_path: Option<PathBuf>,
    /// Unix seconds; when this session started (for Discord's elapsed timer).
    pub started_s: u64,
    pub turn_started_s: Option<u64>,
    pub activity: Activity,
    pub last_event_ms: u64,
    pub subagents: u32,
    pub edits: u32,
    pub commands: u32,
    pub branch: Option<String>,
    pub repo: Option<enrich::Repo>,
    pub title: Option<String>,
    pub transcript: enrich::TranscriptStats,
    /// Fallback model from hook payload `modelName` when transcript has not logged one yet.
    pub hook_model: Option<String>,
    pub hook_effort: Option<String>,
    /// Last time liveness saw this session's presence lock held.
    pub alive_ms: Option<u64>,
}

impl Session {
    fn new(id: &str, workspace: PathBuf, now_ms: u64) -> Self {
        Session {
            id: id.to_owned(),
            workspace,
            transcript_path: None,
            started_s: now_ms / 1000,
            turn_started_s: None,
            activity: Activity::Idle,
            last_event_ms: now_ms,
            subagents: 0,
            edits: 0,
            commands: 0,
            branch: None,
            repo: None,
            title: None,
            transcript: Default::default(),
            hook_model: None,
            hook_effort: None,
            alive_ms: None,
        }
    }

    pub fn project_name(&self) -> String {
        self.workspace
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.workspace.display().to_string())
    }

    pub fn model(&self) -> Option<&str> {
        self.transcript
            .model
            .as_deref()
            .or(self.hook_model.as_deref())
    }

    pub fn effort(&self) -> Option<&str> {
        self.transcript
            .effort
            .as_deref()
            .or(self.hook_effort.as_deref())
    }

    fn refresh(&mut self, agy_home: &Path) {
        if !self.workspace.as_os_str().is_empty() {
            self.branch = enrich::git_branch(&self.workspace);
            self.repo = enrich::git_origin(&self.workspace);
        }
        if let Some(t) = enrich::read_annotation_title(agy_home, &self.id) {
            self.title = Some(t);
        }
        if let Some(tp) = self.transcript_path.as_deref() {
            enrich::refresh_transcript(tp, &mut self.transcript);
        }
    }
}

#[derive(Debug)]
pub struct State {
    pub sessions: HashMap<String, Session>,
    agy_home: PathBuf,
}

fn str_field<'a>(ev: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| ev.get(*k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

fn workspace_from_event(ev: &Value) -> PathBuf {
    if let Some(first) = ev
        .get("workspacePaths")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        return PathBuf::from(first);
    }
    str_field(ev, &["cwd", "workspaceRoot"])
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn classify_error_reason(reason: Option<&str>, err: Option<&str>) -> String {
    if reason == Some("MAX_TOKEN_BUDGET_EXCEEDED") {
        return "max_token_budget".into();
    }
    if let Some(e) = err {
        let lower = e.to_ascii_lowercase();
        if lower.contains("rate") || lower.contains("quota") || lower.contains("429") {
            return "rate_limit".into();
        }
        if lower.contains("auth") || lower.contains("unauthenticated") || lower.contains("401") {
            return "authentication_failed".into();
        }
        if lower.contains("500") || lower.contains("503") || lower.contains("server") {
            return "server_error".into();
        }
        if lower.contains("invalid") || lower.contains("400") {
            return "invalid_request".into();
        }
    }
    "error".into()
}

impl State {
    pub fn new(agy_home: impl Into<PathBuf>) -> Self {
        State {
            sessions: HashMap::new(),
            agy_home: agy_home.into(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    #[cfg(test)]
    pub fn primary(&self) -> Option<&Session> {
        self.sessions.values().max_by_key(|s| s.last_event_ms)
    }

    /// Applies one hook event (the protojson camelCase JSON AGY sends on stdin).
    pub fn apply(&mut self, ev: &Value, now_ms: u64) {
        let Some(event) = str_field(ev, &["hookEventName", "hook_event_name"]).map(normalize_event)
        else {
            return;
        };
        let Some(id) =
            str_field(ev, &["conversationId", "sessionId", "session_id"]).map(str::to_owned)
        else {
            return;
        };

        let workspace = workspace_from_event(ev);
        let agy_home = self.agy_home.clone();
        let session = self.sessions.entry(id.clone()).or_insert_with(|| {
            let mut s = Session::new(&id, workspace.clone(), now_ms);
            s.refresh(&agy_home);
            s
        });
        session.last_event_ms = now_ms;
        if session.workspace.as_os_str().is_empty() && !workspace.as_os_str().is_empty() {
            session.workspace = workspace;
        }
        let hinted = str_field(ev, &["transcriptPath", "transcript_path"]);
        if session
            .transcript_path
            .as_deref()
            .is_none_or(|p| !p.is_file())
        {
            session.transcript_path = enrich::resolve_transcript_path(&agy_home, &id, hinted);
        }
        if let Some(raw_model) = str_field(ev, &["modelName", "model_name"])
            && let Some((model, effort)) = enrich::parse_model_and_effort(raw_model)
        {
            session.hook_model = Some(model);
            if effort.is_some() {
                session.hook_effort = effort;
            }
        }

        match event.as_str() {
            "SessionStart" => {
                session.started_s = now_ms / 1000;
                session.activity = Activity::Idle;
                session.subagents = 0;
            }
            "PreInvocation" => {
                let inv = ev.get("invocationNum").and_then(Value::as_u64).unwrap_or(0);
                if inv == 0 || session.turn_started_s.is_none() {
                    session.turn_started_s = Some(now_ms / 1000);
                }
                session.activity = Activity::Thinking;
            }
            "PreToolUse" => {
                let tool_call = ev.get("toolCall");
                let name = tool_call
                    .and_then(|tc| tc.get("name").and_then(Value::as_str))
                    .or_else(|| str_field(ev, &["toolName", "tool_name"]))
                    .unwrap_or("")
                    .to_owned();
                let args = tool_call
                    .and_then(|tc| tc.get("args"))
                    .or_else(|| ev.get("toolInput"))
                    .or_else(|| ev.get("tool_input"));
                let kind = classify_tool(&name, args);
                match kind {
                    ToolKind::Edit => session.edits += 1,
                    ToolKind::Terminal if name == "run_command" => session.commands += 1,
                    ToolKind::Subagent if name == "invoke_subagent" => session.subagents += 1,
                    _ => {}
                }
                let file = matches!(kind, ToolKind::Edit | ToolKind::Read)
                    .then(|| args.and_then(file_from_args))
                    .flatten();
                let command = args
                    .and_then(|a| {
                        ["CommandLine", "command", "Command"]
                            .iter()
                            .find_map(|k| a.get(*k).and_then(Value::as_str))
                            .map(unquote)
                    })
                    .and_then(command_program);
                session.activity = Activity::Tool {
                    kind,
                    name,
                    file,
                    command,
                };
            }
            "PostToolUse" => {
                let name = ev
                    .get("toolCall")
                    .and_then(|tc| tc.get("name").and_then(Value::as_str))
                    .or_else(|| str_field(ev, &["toolName", "tool_name"]))
                    .unwrap_or("");
                if name == "invoke_subagent" {
                    session.subagents = session.subagents.saturating_sub(1);
                }
                session.activity = Activity::Thinking;
            }
            "PostInvocation" => {}
            "Notification" => {
                match str_field(
                    ev,
                    &["notificationType", "notification_type", "type", "matcher"],
                ) {
                    Some("permission_prompt") => session.activity = Activity::AwaitingApproval,
                    Some("idle_prompt") => session.activity = Activity::Idle,
                    _ => {}
                }
            }
            "PreCompact" => {
                session.activity = Activity::Compacting;
            }
            "PostCompact" => {
                session.activity = Activity::Thinking;
            }
            "Stop" => {
                let reason = str_field(ev, &["terminationReason", "reason"]);
                let err = str_field(ev, &["error"]);
                if matches!(reason, Some("ERROR" | "MAX_TOKEN_BUDGET_EXCEEDED"))
                    || (reason.is_none() && err.is_some())
                {
                    session.activity = Activity::Error {
                        kind: classify_error_reason(reason, err),
                        until_ms: now_ms + ERROR_DISPLAY_MS,
                    };
                } else {
                    session.activity = Activity::Idle;
                }
                session.turn_started_s = None;
                session.subagents = 0;
            }
            _ => {}
        }
        session.refresh(&agy_home);
    }

    /// Time-based transitions: expire errors, drop unverified stale sessions.
    pub fn tick(&mut self, now_ms: u64) {
        for s in self.sessions.values_mut() {
            if let Activity::Error { until_ms, .. } = s.activity
                && now_ms >= until_ms
            {
                s.activity = Activity::Idle;
            }
        }
        self.sessions.retain(|_, s| {
            let last = s.alive_ms.unwrap_or(0).max(s.last_event_ms);
            now_ms.saturating_sub(last) < STALE_SESSION_MS
        });
    }
}

/// Basename of the file a tool targets.
fn file_from_args(args: &Value) -> Option<String> {
    [
        "Path",
        "TargetFile",
        "AbsolutePath",
        "file_path",
        "path",
        "target_file",
        "notebook_path",
    ]
    .iter()
    .find_map(|k| args.get(*k).and_then(Value::as_str))
    .map(unquote)
    .and_then(|p| Path::new(p).file_name())
    .map(|n| n.to_string_lossy().into_owned())
    .filter(|n| !n.is_empty())
}

/// Transcripts sometimes wrap values in extra quotes (`"\"/tmp/a.rs\""`).
/// Live hook payloads do not, but stripping keeps both shapes usable.
fn unquote(s: &str) -> &str {
    let s = s.trim();
    let bytes = s.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &s[1..s.len() - 1]
    } else {
        s
    }
}

/// The program a shell command runs, e.g. `cd x && FOO=1 sudo cargo test` -> `cargo`.
/// Never returns arguments: they can contain secrets.
pub fn command_program(cmd: &str) -> Option<String> {
    const WRAPPERS: &[&str] = &[
        "sudo", "env", "time", "nice", "nohup", "exec", "command", "doas",
    ];
    for segment in cmd.split(['&', ';', '|', '\n']) {
        let words = segment.split_whitespace().skip_while(|w| {
            w.contains('=') && !w.starts_with('=') || WRAPPERS.contains(w) || w.starts_with('(')
        });
        let Some(first) = words.into_iter().next() else {
            continue;
        };
        let prog = first
            .rsplit('/')
            .next()
            .unwrap_or(first)
            .trim_matches(|c| c == '"' || c == '\'' || c == '(' || c == ')');
        if prog.is_empty() || prog == "cd" || prog == "pushd" {
            continue;
        }
        return Some(prog.chars().take(32).collect());
    }
    None
}

fn normalize_event(s: &str) -> String {
    if s.contains('_') {
        s.split('_')
            .map(|w| {
                let mut c = w.chars();
                c.next()
                    .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                    .unwrap_or_default()
            })
            .collect()
    } else {
        s.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn state() -> State {
        State::new("/nonexistent-agy-home")
    }

    fn fixture(name: &str) -> Value {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/events")
            .join(name);
        serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
    }

    #[test]
    fn replays_agy_turn_lifecycle() {
        let mut st = state();
        let id = "a3b3d6bb-c2d1-4b4f-90c5-3b75a33a6a37";

        st.apply(
            &json!({
                "hookEventName": "SessionStart",
                "conversationId": id,
                "workspacePaths": ["/home/latte/Projects/agy-rpc"],
                "modelName": "gemini-4-neon-high",
                "cwd": "/home/latte/Projects/agy-rpc"
            }),
            1_000,
        );
        assert_eq!(st.primary().unwrap().project_name(), "agy-rpc");
        assert_eq!(st.primary().unwrap().activity, Activity::Idle);
        assert_eq!(st.primary().unwrap().model(), Some("gemini-4-neon"));
        assert_eq!(st.primary().unwrap().effort(), Some("high"));

        st.apply(
            &json!({
                "hookEventName": "PreInvocation",
                "conversationId": id,
                "invocationNum": 0,
                "cwd": "/home/latte/Projects/agy-rpc"
            }),
            2_000,
        );
        assert_eq!(st.primary().unwrap().activity, Activity::Thinking);
        assert_eq!(st.primary().unwrap().turn_started_s, Some(2));

        st.apply(
            &json!({
                "hookEventName": "PreToolUse",
                "conversationId": id,
                "toolCall": {
                    "id": "call_1",
                    "name": "edit_file",
                    "args": {"Path": "/home/latte/Projects/agy-rpc/src/main.rs"}
                }
            }),
            3_000,
        );
        assert_eq!(st.primary().unwrap().edits, 1);
        match &st.primary().unwrap().activity {
            Activity::Tool { kind, file, .. } => {
                assert_eq!(*kind, ToolKind::Edit);
                assert_eq!(file.as_deref(), Some("main.rs"));
            }
            other => panic!("unexpected {other:?}"),
        }

        st.apply(
            &json!({
                "hookEventName": "PostToolUse",
                "conversationId": id,
                "toolCall": {"id": "call_1", "name": "edit_file"}
            }),
            4_000,
        );
        assert_eq!(st.primary().unwrap().activity, Activity::Thinking);

        st.apply(
            &json!({
                "hookEventName": "PreToolUse",
                "conversationId": id,
                "toolCall": {
                    "id": "call_2",
                    "name": "run_command",
                    "args": {"CommandLine": "cd /tmp && FOO=1 cargo test --release"}
                }
            }),
            5_000,
        );
        assert_eq!(st.primary().unwrap().commands, 1);
        match &st.primary().unwrap().activity {
            Activity::Tool { kind, command, .. } => {
                assert_eq!(*kind, ToolKind::Terminal);
                assert_eq!(command.as_deref(), Some("cargo"));
            }
            other => panic!("unexpected {other:?}"),
        }

        st.apply(
            &json!({
                "hookEventName": "Stop",
                "conversationId": id,
                "terminationReason": "NO_TOOL_CALL"
            }),
            6_000,
        );
        assert_eq!(st.primary().unwrap().activity, Activity::Idle);
        assert_eq!(st.primary().unwrap().turn_started_s, None);
    }

    #[test]
    fn stop_error_expires_to_idle() {
        let mut st = state();
        st.apply(
            &json!({
                "hookEventName": "Stop",
                "conversationId": "s1",
                "terminationReason": "ERROR",
                "error": "HTTP 429 rate limit exceeded",
                "cwd": "/w/proj"
            }),
            1_000,
        );
        assert_eq!(st.primary().unwrap().activity.label(), "Rate limited");
        st.tick(1_000 + ERROR_DISPLAY_MS);
        assert_eq!(st.primary().unwrap().activity, Activity::Idle);
    }

    #[test]
    fn classifies_agy_tools_and_mcp() {
        assert_eq!(classify_tool("read_file", None), ToolKind::Read);
        assert_eq!(classify_tool("grep_search", None), ToolKind::Search);
        assert_eq!(classify_tool("browser_click", None), ToolKind::Web);
        assert_eq!(classify_tool("update_steps", None), ToolKind::Plan);
        assert_eq!(classify_tool("ask_question", None), ToolKind::Question);
        assert_eq!(classify_tool("invoke_subagent", None), ToolKind::Subagent);
        assert_eq!(
            classify_tool(
                "invoke_subagent",
                Some(&json!({"TypeName": "image-generator"}))
            ),
            ToolKind::Media
        );

        let mcp = Activity::Tool {
            kind: classify_tool("mcp_linear__save_issue", None),
            name: "mcp_linear__save_issue".into(),
            file: None,
            command: None,
        };
        assert_eq!(mcp.mcp_server(), Some("linear"));
        assert_eq!(mcp.label(), "Using linear");
    }

    #[test]
    fn command_program_strips_args_and_wrappers() {
        assert_eq!(
            command_program("cargo test --release"),
            Some("cargo".into())
        );
        assert_eq!(
            command_program("cd /repo && npm run build"),
            Some("npm".into())
        );
        assert_eq!(
            command_program("FOO=1 sudo /usr/bin/python3 secret.py"),
            Some("python3".into())
        );
        assert_eq!(
            command_program("curl -H 'Authorization: tok' x"),
            Some("curl".into())
        );
    }

    #[test]
    fn replays_captured_agy_session() {
        let p = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/events/session_sequence.jsonl");
        let events: Vec<Value> = std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        let names: Vec<&str> = events
            .iter()
            .map(|e| e["hookEventName"].as_str().unwrap())
            .collect();
        assert_eq!(
            names,
            [
                "SessionStart",
                "PreInvocation",
                "PreToolUse",
                "PreToolUse",
                "PostToolUse",
                "PostToolUse",
                "PreToolUse",
                "PostToolUse",
                "PostInvocation",
                "PreInvocation",
                "PostInvocation",
                "Stop"
            ]
        );

        let mut st = state();
        let id = "aa3699ea-babd-4dc9-bd61-81caa161d2e5";
        let mut seen = Vec::new();
        for (i, ev) in events.iter().enumerate() {
            st.apply(ev, 1_000 * (i as u64 + 1));
            seen.push(st.sessions.get(id).map(|s| s.activity.key().to_owned()));
        }
        assert_eq!(
            seen,
            [
                Some("idle".into()),
                Some("thinking".into()),
                Some("terminal".into()),
                Some("read".into()),
                Some("thinking".into()),
                Some("thinking".into()),
                Some("edit".into()),
                Some("thinking".into()),
                Some("thinking".into()),
                Some("thinking".into()),
                Some("thinking".into()),
                Some("idle".into()),
            ]
        );
        let s = st.sessions.get(id).unwrap();
        assert_eq!(s.project_name(), "agy-rpc");
        assert_eq!(s.commands, 1);
        assert_eq!(s.edits, 1);
        assert_eq!(s.model(), Some("gemini-4-hydrogen"));
        assert_eq!(s.effort(), Some("low"));
    }

    #[test]
    fn captured_tool_payloads_record_file_and_program() {
        let mut st = state();
        st.apply(&fixture("pre_tool_use_read.json"), 1_000);
        match &st.primary().unwrap().activity {
            Activity::Tool { kind, file, .. } => {
                assert_eq!(*kind, ToolKind::Read);
                assert_eq!(file.as_deref(), Some("README.md"));
            }
            a => panic!("{a:?}"),
        }
        st.apply(&fixture("pre_tool_use_terminal.json"), 2_000);
        match &st.primary().unwrap().activity {
            Activity::Tool { kind, command, .. } => {
                assert_eq!(*kind, ToolKind::Terminal);
                assert_eq!(command.as_deref(), Some("pwd"));
            }
            a => panic!("{a:?}"),
        }
        st.apply(&fixture("pre_tool_use_edit.json"), 3_000);
        match &st.primary().unwrap().activity {
            Activity::Tool { kind, file, .. } => {
                assert_eq!(*kind, ToolKind::Edit);
                assert_eq!(file.as_deref(), Some("scratch.txt"));
            }
            a => panic!("{a:?}"),
        }
    }

    #[test]
    fn quoted_transcript_style_args_are_unquoted() {
        let mut st = state();
        st.apply(
            &json!({
                "hookEventName": "PreToolUse",
                "conversationId": "q",
                "cwd": "/w/proj",
                "toolCall": {
                    "name": "read_file",
                    "args": {"Path": "\"/etc/os-release\""}
                }
            }),
            1_000,
        );
        match &st.primary().unwrap().activity {
            Activity::Tool { file, .. } => assert_eq!(file.as_deref(), Some("os-release")),
            a => panic!("{a:?}"),
        }
        st.apply(
            &json!({
                "hookEventName": "PreToolUse",
                "conversationId": "q",
                "toolCall": {
                    "name": "run_command",
                    "args": {"CommandLine": "\"pwd && date\""}
                }
            }),
            2_000,
        );
        match &st.primary().unwrap().activity {
            Activity::Tool { command, .. } => assert_eq!(command.as_deref(), Some("pwd")),
            a => panic!("{a:?}"),
        }
    }

    #[test]
    fn missing_transcript_path_falls_back_to_brain_logs() {
        let home = std::env::temp_dir().join(format!("agy-rpc-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let id = "aa3699ea-babd-4dc9-bd61-81caa161d2e5";
        let logs = home
            .join("brain")
            .join(id)
            .join(".system_generated")
            .join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        let fixture =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/transcript_full.jsonl");
        std::fs::copy(&fixture, logs.join("transcript_full.jsonl")).unwrap();

        let mut st = State::new(&home);
        st.apply(
            &json!({
                "hookEventName": "PreInvocation",
                "conversationId": id,
                "cwd": "/home/latte/Projects/agy-rpc",
                "invocationNum": 0
            }),
            1_000,
        );
        let s = st.primary().unwrap();
        assert_eq!(s.transcript.turns, 1);
        assert_eq!(s.transcript.total_tokens, 13662 + 235 + 2635 + 11406 + 99);
        assert_eq!(s.model(), Some("gemini-4-hydrogen"));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn stale_sessions_dropped() {
        let mut st = state();
        st.apply(
            &json!({"hookEventName": "SessionStart", "conversationId": "s", "cwd": "/p/proj"}),
            0,
        );
        st.tick(STALE_SESSION_MS + 1);
        assert!(st.is_empty());
    }
}

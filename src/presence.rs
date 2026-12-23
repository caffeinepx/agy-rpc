//! Turns daemon state + config into a Discord activity payload.
//!
//! Privacy is enforced here, in one place: variables the user hasn't enabled are
//! never computed, so no template can leak them.

use crate::config::{Compiled, IdleBehavior, StatusDisplay, TimestampMode};
use crate::daemon::state::{Activity, Session, State};
use crate::glob;
use serde_json::{Map, Value, json};
use std::collections::HashMap;

pub struct Context<'a> {
    pub agy_version: Option<&'a str>,
    pub now_ms: u64,
}

/// Truncates to Discord's limit (with an ellipsis) and pads 1-char strings (min length is 2).
pub fn clamp_len(s: &str, max: usize) -> String {
    let count = s.chars().count();
    let mut out: String = if count > max {
        s.chars().take(max - 1).collect::<String>() + "…"
    } else {
        s.to_owned()
    };
    while out.chars().count() < 2 {
        out.push('\u{200b}');
    }
    out
}

pub fn clamp(s: &str) -> String {
    clamp_len(s, 128)
}

pub fn human_count(n: u64) -> String {
    let f = n as f64;
    let (v, unit) = match n {
        0..1_000 => return n.to_string(),
        1_000..1_000_000 => (f / 1e3, "K"),
        1_000_000..1_000_000_000 => (f / 1e6, "M"),
        _ => (f / 1e9, "B"),
    };
    let s = format!("{v:.1}");
    format!("{}{unit}", s.strip_suffix(".0").unwrap_or(&s))
}

/// Sessions eligible for display, most recently active first.
pub fn visible_sessions<'a>(state: &'a State, cfg: &Compiled, now_ms: u64) -> Vec<&'a Session> {
    let timeout_ms = cfg.cfg.idle_timeout_minutes.saturating_mul(60_000);
    let mut v: Vec<&Session> = state
        .sessions
        .values()
        .filter(|s| {
            !(cfg.cfg.idle_behavior == IdleBehavior::Clear
                && timeout_ms > 0
                && s.activity == Activity::Idle
                && now_ms.saturating_sub(s.last_event_ms) >= timeout_ms)
        })
        .collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.last_event_ms));
    v
}

/// All template variables for `s`, already filtered by the privacy settings.
pub fn variables(
    s: &Session,
    visible: usize,
    cfg: &Compiled,
    ctx: &Context,
) -> HashMap<&'static str, String> {
    let p = &cfg.cfg.privacy;
    let hidden = glob::path_matches_any(&p.hidden_projects, &s.workspace);
    let mut v: HashMap<&'static str, String> = HashMap::new();
    fn put(v: &mut HashMap<&'static str, String>, k: &'static str, val: Option<String>) {
        if let Some(val) = val.filter(|x| !x.is_empty()) {
            v.insert(k, val);
        }
    }

    put(
        &mut v,
        "project",
        if hidden {
            Some(p.hidden_project_name.clone())
        } else if p.show_project {
            Some(s.project_name())
        } else {
            None
        },
    );
    let open = !hidden;
    put(
        &mut v,
        "branch",
        (open && p.show_branch).then(|| s.branch.clone()).flatten(),
    );
    put(
        &mut v,
        "model",
        p.show_model.then(|| s.model().map(str::to_owned)).flatten(),
    );
    put(
        &mut v,
        "effort",
        p.show_model
            .then(|| s.effort().map(str::to_owned))
            .flatten(),
    );
    let (file, command) = match &s.activity {
        Activity::Tool { file, command, .. } => (file.clone(), command.clone()),
        _ => (None, None),
    };
    put(
        &mut v,
        "file",
        (open && p.show_file_names).then_some(file).flatten(),
    );
    put(
        &mut v,
        "command",
        (open && p.show_commands).then_some(command).flatten(),
    );
    put(
        &mut v,
        "session_title",
        (open && p.show_session_title)
            .then(|| s.title.clone())
            .flatten(),
    );
    put(
        &mut v,
        "mcp_server",
        s.activity.mcp_server().map(str::to_owned),
    );
    put(&mut v, "error", s.activity.error_text().map(str::to_owned));
    if p.show_stats {
        put(
            &mut v,
            "tokens",
            (s.transcript.total_tokens > 0).then(|| human_count(s.transcript.total_tokens)),
        );
        put(
            &mut v,
            "turns",
            (s.transcript.turns > 0).then(|| s.transcript.turns.to_string()),
        );
        // `{cost}` is a known variable so grok-rpc templates load. Antigravity
        // does not record a per-session USD amount, so it stays empty and
        // optional sections such as `[ · {cost}]` hide themselves.
    }
    put(&mut v, "edits", Some(s.edits.to_string()));
    put(&mut v, "commands", Some(s.commands.to_string()));
    put(
        &mut v,
        "subagents",
        (s.subagents > 0).then(|| s.subagents.to_string()),
    );
    put(
        &mut v,
        "other_sessions",
        (visible > 1).then(|| (visible - 1).to_string()),
    );
    put(&mut v, "session_count", Some(visible.max(1).to_string()));
    let sessions_key = match visible {
        0 | 1 => None,
        2 => Some("sessions_2"),
        3 => Some("sessions_3"),
        _ => Some("sessions_many"),
    };
    let sessions = sessions_key
        .and_then(|k| cfg.labels.get(k))
        .map(|t| t.render(&|name| v.get(name).cloned()));
    put(&mut v, "sessions", sessions);
    put(&mut v, "agy_version", ctx.agy_version.map(str::to_owned));
    put(
        &mut v,
        "repo_url",
        open.then(|| s.repo.as_ref().map(|r| r.url.clone()))
            .flatten(),
    );
    put(
        &mut v,
        "repo_name",
        open.then(|| s.repo.as_ref().map(|r| r.name.clone()))
            .flatten(),
    );
    put(&mut v, "state_key", Some(s.activity.key().to_owned()));
    put(&mut v, "activity_icon", Some(s.activity.icon().to_owned()));

    let label = cfg
        .labels
        .get(s.activity.key())
        .map(|t| t.render(&|name| v.get(name).cloned()));
    put(
        &mut v,
        "activity",
        label.or_else(|| Some(s.activity.label())),
    );
    v
}

pub fn render(state: &State, cfg: &Compiled, ctx: &Context) -> Option<Value> {
    let sessions = visible_sessions(state, cfg, ctx.now_ms);
    let s = *sessions.first()?;
    let vars = variables(s, sessions.len(), cfg, ctx);
    let lookup = |name: &str| vars.get(name).cloned();
    let t = cfg.display_for(s.activity.key());

    let mut activity = Map::new();
    activity.insert("type".into(), json!(cfg.cfg.activity_type.code()));
    match cfg.cfg.status_display {
        StatusDisplay::Name => {}
        StatusDisplay::State => {
            activity.insert("status_display_type".into(), json!(1));
        }
        StatusDisplay::Details => {
            activity.insert("status_display_type".into(), json!(2));
        }
    }
    for (key, tpl) in [("details", &t.details), ("state", &t.state)] {
        let text = tpl.render(&lookup);
        if !text.is_empty() {
            activity.insert(key.into(), json!(clamp(&text)));
        }
    }

    let start = match cfg.cfg.timestamp {
        TimestampMode::Session => Some(s.started_s),
        TimestampMode::Turn => s.turn_started_s,
        TimestampMode::None => None,
    };
    if let Some(start) = start {
        activity.insert("timestamps".into(), json!({ "start": start }));
    }

    let mut assets = Map::new();
    for (key, tpl, max) in [
        ("large_image", &t.large_image, 256),
        ("large_text", &t.large_text, 128),
        ("small_image", &t.small_image, 256),
        ("small_text", &t.small_text, 128),
    ] {
        let text = tpl.render(&lookup);
        if !text.is_empty() {
            assets.insert(key.into(), json!(clamp_len(&text, max)));
        }
    }
    if !assets.is_empty() {
        activity.insert("assets".into(), Value::Object(assets));
    }

    let buttons: Vec<Value> = cfg
        .buttons
        .iter()
        .filter_map(|(label, url)| {
            let (label, url) = (label.render(&lookup), url.render(&lookup));
            let valid =
                !label.is_empty() && (url.starts_with("https://") || url.starts_with("http://"));
            valid.then(|| json!({ "label": clamp_len(&label, 32), "url": clamp_len(&url, 512) }))
        })
        .collect();
    if !buttons.is_empty() {
        activity.insert("buttons".into(), Value::Array(buttons));
    }

    Some(Value::Object(activity))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::enrich::Repo;

    fn ctx(now_ms: u64) -> Context<'static> {
        Context {
            agy_version: Some("1.6.1"),
            now_ms,
        }
    }

    fn edit_state() -> State {
        let mut st = State::new("/nonexistent");
        st.apply(
            &json!({
                "hookEventName": "PreToolUse",
                "conversationId": "a",
                "workspacePaths": ["/w/proj"],
                "toolCall": {"name": "edit_file", "args": {"Path": "/w/proj/secret.rs"}}
            }),
            1_000,
        );
        let s = st.sessions.get_mut("a").unwrap();
        s.branch = Some("main".into());
        s.transcript.model = Some("gemini-4-neon".into());
        s.transcript.effort = Some("high".into());
        s.title = Some("Fix the secret thing".into());
        s.repo = Some(Repo {
            url: "https://github.com/o/proj".into(),
            name: "o/proj".into(),
        });
        s.transcript.total_tokens = 1_288_793;
        s.transcript.turns = 4;
        st
    }

    fn cfg(toml: &str) -> Compiled {
        Compiled::from_toml(toml).unwrap()
    }

    #[test]
    fn defaults_show_project_and_activity_only() {
        let st = edit_state();
        let v = render(&st, &Compiled::defaults(), &ctx(2_000)).unwrap();
        assert_eq!(v["details"], "proj · main");
        assert_eq!(v["state"], "Editing code");
        assert_eq!(v["assets"]["large_image"], "agy");
        assert_eq!(
            v["assets"]["large_text"],
            "Antigravity 1.6.1 · gemini-4-neon"
        );
        assert_eq!(v["assets"]["small_image"], "edit");
        let text = v.to_string();
        for secret in ["secret.rs", "Fix the secret", "1.3M", "github.com"] {
            assert!(!text.contains(secret), "leaked {secret}: {text}");
        }
    }

    #[test]
    fn privacy_opt_ins() {
        let st = edit_state();
        let c = cfg(r#"
            [privacy]
            show_file_names = true
            show_stats = true
            show_session_title = true
            [display]
            details = "{session_title}"
            state = "{activity}[ · {tokens} tokens][ · {turns} turns]"
        "#);
        let v = render(&st, &c, &ctx(2_000)).unwrap();
        assert_eq!(v["details"], "Fix the secret thing");
        assert_eq!(v["state"], "Editing secret.rs · 1.3M tokens · 4 turns");
    }

    #[test]
    fn grok_style_cost_section_hides_when_empty() {
        let st = edit_state();
        let c = cfg(r#"
            preset = "unhinged"
            [privacy]
            show_file_names = true
            show_stats = true
            [display]
            details = "{activity}[ {file}]"
            state = "{project}[ ✦ {tokens} tokens][ · {cost}]"
        "#);
        let v = render(&st, &c, &ctx(2_000)).unwrap();
        assert_eq!(v["details"], "Butchering secret.rs");
        assert_eq!(v["state"], "proj ✦ 1.3M tokens");
        assert!(!v.to_string().contains('$'));
    }

    #[test]
    fn unhinged_preset_uses_file_and_command_when_enabled() {
        let st = edit_state();
        let c = cfg(r#"
            preset = "unhinged"
            [privacy]
            show_file_names = true
            show_commands = true
        "#);
        let v = render(&st, &c, &ctx(2_000)).unwrap();
        assert_eq!(v["state"], "Butchering secret.rs");

        let mut st = State::new("/nonexistent");
        st.apply(
            &json!({
                "hookEventName": "PreToolUse",
                "conversationId": "a",
                "workspacePaths": ["/w/proj"],
                "toolCall": {"name": "run_command", "args": {"CommandLine": "cargo test --offline"}}
            }),
            1_000,
        );
        let v = render(&st, &c, &ctx(2_000)).unwrap();
        assert_eq!(v["state"], "Running cargo");
    }

    #[test]
    fn hidden_projects_mask_everything_identifying() {
        let st = edit_state();
        let c = cfg(r#"
            [privacy]
            hidden_projects = ["/w"]
            show_file_names = true
            show_session_title = true
            [display]
            details = "{project}[ · {branch}][ · {session_title}]"
            [[buttons]]
            label = "Repo"
            url = "{repo_url}"
        "#);
        let v = render(&st, &c, &ctx(2_000)).unwrap();
        assert_eq!(v["details"], "a private project");
        assert_eq!(v["state"], "Editing code");
        assert!(v.get("buttons").is_none());
    }

    #[test]
    fn sessions_line_and_idle_timeout() {
        let mut st = edit_state();
        st.apply(
            &json!({
                "hookEventName": "Stop",
                "terminationReason": "NO_TOOL_CALL",
                "conversationId": "b",
                "cwd": "/w/other"
            }),
            500,
        );
        let v = render(&st, &Compiled::defaults(), &ctx(2_000)).unwrap();
        assert_eq!(v["state"], "Editing code · +1 more");

        let later = 500 + 15 * 60_000;
        let v = render(&st, &Compiled::defaults(), &ctx(later)).unwrap();
        assert_eq!(v["state"], "Editing code");

        let keep = cfg("idle_behavior = \"keep\"");
        assert_eq!(
            render(&st, &keep, &ctx(later)).unwrap()["state"],
            "Editing code · +1 more"
        );
    }
}

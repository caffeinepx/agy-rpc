//! `install` / `uninstall`: global Antigravity plugin (`~/.gemini/config/plugins/agy-rpc/`)
//! and optional systemd user unit.
//!
//! Installing as a self-contained plugin avoids editing the user's `~/.gemini/config/hooks.json`
//! and lets the user toggle it natively with `agy plugin disable/enable agy-rpc`.

use serde_json::json;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Flat AGY lifecycle events (array of handler objects directly).
pub const FLAT_EVENTS: &[&str] = &["SessionStart", "PreInvocation", "PostInvocation", "Stop"];
/// Matcher-grouped AGY tool events (`matcher` + `hooks` wrapper).
pub const TOOL_EVENTS: &[&str] = &["PreToolUse", "PostToolUse"];

pub fn plugin_dir(agy_config_home: &Path) -> PathBuf {
    agy_config_home.join("plugins").join("agy-rpc")
}

pub fn plugin_json() -> String {
    serde_json::to_string_pretty(&json!({
        "name": "agy-rpc",
        "version": env!("CARGO_PKG_VERSION"),
        "description": "Discord Rich Presence for Antigravity CLI"
    }))
    .unwrap()
        + "\n"
}

fn sh_quote(s: &str) -> String {
    if s.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | ':'))
    {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

pub fn hooks_json(exe: &str) -> String {
    let cmd = format!("{} hook", sh_quote(exe));
    let handler = json!({
        "type": "command",
        "command": cmd,
        "timeout": 2
    });
    let flat = json!([handler.clone()]);
    let grouped = json!([{
        "matcher": "*",
        "hooks": [handler]
    }]);

    let mut spec = serde_json::Map::new();
    for name in FLAT_EVENTS {
        spec.insert((*name).to_owned(), flat.clone());
    }
    for name in TOOL_EVENTS {
        spec.insert((*name).to_owned(), grouped.clone());
    }

    let mut root = serde_json::Map::new();
    root.insert("agy-rpc".into(), serde_json::Value::Object(spec));
    serde_json::to_string_pretty(&serde_json::Value::Object(root)).unwrap() + "\n"
}

/// Writes `<plugin_dir>/plugin.json` and `<plugin_dir>/hooks.json`.
/// Returns `Ok(false)` when both files already match (so `install --systemd` is idempotent).
pub fn write_plugin(dir: &Path, exe: &str, force: bool) -> Result<bool, String> {
    let manifest_path = dir.join("plugin.json");
    let hooks_path = dir.join("hooks.json");
    let manifest_text = plugin_json();
    let hooks_text = hooks_json(exe);

    let manifest_same = fs::read_to_string(&manifest_path).is_ok_and(|old| old == manifest_text);
    let hooks_same = fs::read_to_string(&hooks_path).is_ok_and(|old| old == hooks_text);
    if manifest_same && hooks_same {
        return Ok(false);
    }
    if (manifest_path.exists() || hooks_path.exists()) && !force {
        return Err(format!(
            "{} already exists (pass --force to overwrite)",
            dir.display()
        ));
    }

    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    fs::write(&manifest_path, manifest_text)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    fs::write(&hooks_path, hooks_text).map_err(|e| format!("{}: {e}", hooks_path.display()))?;
    Ok(true)
}

/// Removes the `agy-rpc` plugin files and directory (if empty).
pub fn remove_plugin(dir: &Path) -> Result<bool, String> {
    let mut removed = false;
    removed |= remove_path(&dir.join("hooks.json"))?;
    removed |= remove_path(&dir.join("plugin.json"))?;
    let _ = fs::remove_dir(dir);
    Ok(removed)
}

pub fn systemd_unit_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_else(|| "/tmp".into())).join(".config")
        });
    base.join("systemd/user/agy-rpc.service")
}

pub fn unit_text(exe: &str) -> String {
    let exe = systemd_quote(exe);
    format!(
        "\
[Unit]
Description=Antigravity CLI Discord Rich Presence
After=default.target

[Service]
Type=simple
ExecStart={exe} daemon --no-idle-exit
Restart=on-failure
RestartSec=3

[Install]
WantedBy=default.target
"
    )
}

pub fn write_unit(path: &Path, exe: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    fs::write(path, unit_text(exe)).map_err(|e| format!("{}: {e}", path.display()))
}

/// `Ok(false)` when the path was already absent.
pub fn remove_path(path: &Path) -> Result<bool, String> {
    match fs::remove_file(path) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn systemd_quote(exe: &str) -> String {
    if exe.contains([' ', '\t', '"', '\\']) {
        format!("\"{}\"", exe.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        exe.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn hooks_json_matches_agy_schema() {
        let v: Value = serde_json::from_str(&hooks_json("/usr/local/bin/agy-rpc")).unwrap();
        let spec = v["agy-rpc"].as_object().unwrap();

        for name in FLAT_EVENTS {
            let arr = spec[*name].as_array().unwrap();
            assert_eq!(arr.len(), 1);
            assert_eq!(arr[0]["type"], "command");
            assert_eq!(arr[0]["command"], "/usr/local/bin/agy-rpc hook");
            assert_eq!(arr[0]["timeout"], 2);
        }
        for name in TOOL_EVENTS {
            let group = &spec[*name][0];
            assert_eq!(group["matcher"], "*");
            let handler = &group["hooks"][0];
            assert_eq!(handler["type"], "command");
            assert_eq!(handler["command"], "/usr/local/bin/agy-rpc hook");
            assert_eq!(handler["timeout"], 2);
        }
    }

    #[test]
    fn quotes_spaces_in_hook_command_and_systemd_unit() {
        let h = hooks_json("/home/me/My Tools/agy-rpc");
        assert!(h.contains("'/home/me/My Tools/agy-rpc' hook"));
        let u = unit_text("/home/me/My Tools/agy-rpc");
        assert!(u.contains("ExecStart=\"/home/me/My Tools/agy-rpc\" daemon --no-idle-exit\n"));
    }

    #[test]
    fn write_and_remove_plugin_respects_force() {
        let dir = std::env::temp_dir().join(format!("agy-rpc-install-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let pdir = plugin_dir(&dir);

        assert!(write_plugin(&pdir, "/bin/agy-rpc", false).unwrap());
        assert!(
            !write_plugin(&pdir, "/bin/agy-rpc", false).unwrap(),
            "same plugin again is a no-op"
        );
        assert!(write_plugin(&pdir, "/bin/other", false).is_err());
        assert!(write_plugin(&pdir, "/bin/other", true).unwrap());
        assert!(
            fs::read_to_string(pdir.join("hooks.json"))
                .unwrap()
                .contains("/bin/other")
        );

        assert!(remove_plugin(&pdir).unwrap());
        assert!(!remove_plugin(&pdir).unwrap());
        let _ = fs::remove_dir_all(&dir);
    }
}

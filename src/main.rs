//! agy-rpc: Discord Rich Presence for Antigravity CLI.

mod config;
mod daemon;
mod discord;
mod glob;
mod hook;
mod install;
mod log;
mod paths;
mod presence;
mod template;

use std::io::{Read, Write};
use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");

const HELP: &str = "\
agy-rpc - Discord Rich Presence for Antigravity CLI

Usage: agy-rpc <command> [options]

Commands:
  hook                          Forward a hook event from stdin to the daemon (always exits 0)
  daemon [--no-idle-exit]       Run the presence daemon in the foreground
  start                         Start the daemon in the background if not running
  status                        Show daemon, Discord connection, sessions, and presence
  pause                         Hide Discord presence until resumed
  resume                        Show Discord presence again
  preview                       Print rendered presence for sample states
  preset [name]                 List activity packs or switch to one
  config path                   Print config file path
  config init [--force]         Write a documented default config file
  config check                  Validate the config and preview sample states
  install [--force] [--systemd] Install the global AGY plugin hook and default config
  uninstall [--systemd]         Remove the global AGY plugin hook

Options:
  -h, --help                    Print help
  -V, --version                 Print version
";

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(cmd) = args.next() else {
        eprint!("{HELP}");
        return ExitCode::FAILURE;
    };

    // Fast path: never let argv parsing fail a hook call.
    if cmd == "hook" {
        hook::run();
        return ExitCode::SUCCESS;
    }

    let rest: Vec<String> = args.collect();
    match cmd.as_str() {
        "-h" | "--help" | "help" => {
            print!("{HELP}");
            ExitCode::SUCCESS
        }
        "-V" | "--version" => {
            println!("agy-rpc {VERSION}");
            ExitCode::SUCCESS
        }
        "daemon" => {
            let mut no_idle_exit = false;
            for flag in &rest {
                match flag.as_str() {
                    "--no-idle-exit" => no_idle_exit = true,
                    "-h" | "--help" => {
                        println!("Usage: agy-rpc daemon [--no-idle-exit]");
                        return ExitCode::SUCCESS;
                    }
                    other => {
                        eprintln!("unknown option for daemon: {other}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            match daemon::run(!no_idle_exit) {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("agy-rpc daemon: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "start" => start_cmd(),
        "status" => status_cmd(),
        "pause" => set_pause(true),
        "resume" => set_pause(false),
        "preview" => preview_cmd(),
        "preset" => {
            if rest.first().is_some_and(|s| s == "-h" || s == "--help") {
                println!("Usage: agy-rpc preset [name]");
                return ExitCode::SUCCESS;
            }
            if rest.len() > 1 {
                eprintln!("Usage: agy-rpc preset [name]");
                return ExitCode::FAILURE;
            }
            preset_cmd(rest.into_iter().next())
        }
        "config" => config_dispatch(&rest),
        "install" => {
            let mut force = false;
            let mut systemd = false;
            for flag in &rest {
                match flag.as_str() {
                    "--force" => force = true,
                    "--systemd" => systemd = true,
                    "-h" | "--help" => {
                        println!("Usage: agy-rpc install [--force] [--systemd]");
                        return ExitCode::SUCCESS;
                    }
                    other => {
                        eprintln!("unknown option for install: {other}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            install_cmd(force, systemd)
        }
        "uninstall" => {
            let mut systemd = false;
            for flag in &rest {
                match flag.as_str() {
                    "--systemd" => systemd = true,
                    "-h" | "--help" => {
                        println!("Usage: agy-rpc uninstall [--systemd]");
                        return ExitCode::SUCCESS;
                    }
                    other => {
                        eprintln!("unknown option for uninstall: {other}");
                        return ExitCode::FAILURE;
                    }
                }
            }
            uninstall_cmd(systemd)
        }
        other => {
            eprintln!("unknown command: {other}\n\n{HELP}");
            ExitCode::FAILURE
        }
    }
}

fn start_cmd() -> ExitCode {
    if UnixStream::connect(paths::socket_path()).is_ok() {
        println!("daemon already running");
        return ExitCode::SUCCESS;
    }
    match hook::spawn_daemon() {
        Ok(()) => {
            println!("daemon started (log: {})", paths::log_path().display());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("failed to start daemon: {e}");
            ExitCode::FAILURE
        }
    }
}

fn config_dispatch(args: &[String]) -> ExitCode {
    let path = config::config_path();
    match args.first().map(String::as_str) {
        Some("path") => {
            println!("{}", path.display());
            ExitCode::SUCCESS
        }
        Some("init") => {
            let force = args.iter().skip(1).any(|a| a == "--force");
            if let Some(bad) = args.iter().skip(1).find(|a| a.as_str() != "--force") {
                eprintln!("unknown option for config init: {bad}");
                return ExitCode::FAILURE;
            }
            if path.exists() && !force {
                eprintln!(
                    "{} already exists (use --force to overwrite)",
                    path.display()
                );
                return ExitCode::FAILURE;
            }
            let res = path
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(&path, config::DEFAULT_TOML));
            match res {
                Ok(()) => {
                    println!("wrote {}", path.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("failed to write {}: {e}", path.display());
                    ExitCode::FAILURE
                }
            }
        }
        Some("check") => match config::load(&path) {
            Err(e) => {
                eprintln!("✗ {e}");
                ExitCode::FAILURE
            }
            Ok(cfg) => {
                if path.exists() {
                    println!("✓ {} is valid\n", path.display());
                } else {
                    println!("• {} not found; showing defaults\n", path.display());
                }
                preview(&cfg);
                ExitCode::SUCCESS
            }
        },
        _ => {
            eprintln!("Usage: agy-rpc config <path|init [--force]|check>");
            ExitCode::FAILURE
        }
    }
}

/// Renders the presence for a sample session in the current directory across several states.
fn preview(cfg: &config::Compiled) {
    use serde_json::json;
    let cwd = std::env::current_dir()
        .unwrap_or_default()
        .display()
        .to_string();
    let agy_home = paths::agy_home();
    let version = daemon::enrich::agy_version();
    let base = |name: &str| {
        json!({
            "hookEventName": name,
            "conversationId": "preview",
            "workspacePaths": [cwd],
            "cwd": cwd
        })
    };
    let mut edit = base("PreToolUse");
    edit["toolCall"] = json!({
        "name": "edit_file",
        "args": {"Path": format!("{cwd}/src/main.rs")}
    });
    let mut term = base("PreToolUse");
    term["toolCall"] = json!({
        "name": "run_command",
        "args": {"CommandLine": "cargo test --release"}
    });
    let mut read = base("PreToolUse");
    read["toolCall"] = json!({
        "name": "read_file",
        "args": {"Path": format!("{cwd}/README.md")}
    });
    let mut fail = base("Stop");
    fail["terminationReason"] = json!("ERROR");
    fail["error"] = json!("429 rate limit");
    let mut idle = base("Stop");
    idle["terminationReason"] = json!("NO_TOOL_CALL");

    let samples = [
        ("idle", idle),
        ("thinking", base("PreInvocation")),
        ("edit", edit),
        ("read", read),
        ("terminal", term),
        ("error", fail),
    ];

    println!("preset: {}", cfg.cfg.preset);
    let mut state = daemon::state::State::new(agy_home);
    let now = daemon::now_ms();
    for (key, ev) in samples {
        state.apply(&ev, now);
        if let Some(s) = state.sessions.get_mut("preview") {
            s.transcript
                .model
                .get_or_insert_with(|| "gemini-4-neon".into());
            s.transcript.effort.get_or_insert_with(|| "high".into());
            s.title
                .get_or_insert_with(|| "Sample conversation title".into());
            s.transcript.total_tokens = s.transcript.total_tokens.max(1_288_793);
            s.transcript.turns = s.transcript.turns.max(4);
        }
        let ctx = presence::Context {
            agy_version: version.as_deref(),
            now_ms: now,
        };
        println!("-- {key} --");
        match presence::render(&state, cfg, &ctx) {
            None => println!("  (presence cleared)"),
            Some(v) => {
                let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("");
                let a = |k: &str| v["assets"].get(k).and_then(|x| x.as_str()).unwrap_or("");
                println!("  details:     {}", g("details"));
                println!("  state:       {}", g("state"));
                println!("  large image: {}  ({})", a("large_image"), a("large_text"));
                println!("  small image: {}  ({})", a("small_image"), a("small_text"));
                if let Some(b) = v.get("buttons") {
                    println!("  buttons:     {b}");
                }
            }
        }
    }
}

fn preset_cmd(name: Option<String>) -> ExitCode {
    let path = config::config_path();
    let src = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let cfg: config::Config = match toml::from_str(&src) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("{}: {e}", path.display());
            return ExitCode::FAILURE;
        }
    };
    let Some(name) = name else {
        println!("active: {}", cfg.preset);
        let mut names: Vec<&String> = cfg.presets.keys().collect();
        names.sort();
        for n in names {
            println!("  {n}");
        }
        return ExitCode::SUCCESS;
    };
    if !cfg.presets.contains_key(&name) {
        eprintln!("unknown preset {name:?}");
        let mut names: Vec<&String> = cfg.presets.keys().collect();
        names.sort();
        eprintln!(
            "available: {}",
            names
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        );
        return ExitCode::FAILURE;
    }
    match config::set_preset_line(&src, &name) {
        Ok(out) => {
            if let Err(e) = std::fs::write(&path, out) {
                eprintln!("{}: {e}", path.display());
                return ExitCode::FAILURE;
            }
            println!("preset: {name}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn preview_cmd() -> ExitCode {
    match config::load(&config::config_path()) {
        Err(e) => {
            eprintln!("✗ {e}");
            ExitCode::FAILURE
        }
        Ok(cfg) => {
            preview(&cfg);
            ExitCode::SUCCESS
        }
    }
}

fn set_pause(on: bool) -> ExitCode {
    if let Err(e) = daemon::set_paused_flag(on) {
        eprintln!("failed to save pause state: {e}");
        return ExitCode::FAILURE;
    }
    let sock = paths::socket_path();
    let Ok(mut stream) = UnixStream::connect(&sock) else {
        println!(
            "daemon not running; presence will be {} when it starts",
            if on { "hidden" } else { "shown" }
        );
        return ExitCode::SUCCESS;
    };
    let word = if on { "PAUSE" } else { "RESUME" };
    let mut out = String::new();
    let ok = stream.write_all(word.as_bytes()).is_ok()
        && stream.shutdown(Shutdown::Write).is_ok()
        && stream.read_to_string(&mut out).is_ok();
    if ok {
        println!("presence {}", if on { "paused" } else { "resumed" });
        ExitCode::SUCCESS
    } else {
        eprintln!("daemon did not confirm; the saved flag applies the next time it starts");
        ExitCode::FAILURE
    }
}

fn install_cmd(force: bool, systemd: bool) -> ExitCode {
    let exe = match std::env::current_exe() {
        Ok(p) => p.display().to_string(),
        Err(e) => {
            eprintln!("cannot find this executable: {e}");
            return ExitCode::FAILURE;
        }
    };
    let pdir = install::plugin_dir(&paths::agy_config_home());
    match install::write_plugin(&pdir, &exe, force) {
        Ok(true) => println!("wrote plugin {}", pdir.display()),
        Ok(false) => println!("plugin already installed ({})", pdir.display()),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }

    let cfg = config::config_path();
    if !cfg.exists() {
        let wrote = cfg
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&cfg, config::DEFAULT_TOML));
        if let Err(e) = wrote {
            eprintln!("plugin installed, but config was not written: {e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {}", cfg.display());
    }

    if systemd {
        let unit = install::systemd_unit_path();
        if let Err(e) = install::write_unit(&unit, &exe) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        println!("wrote {}", unit.display());
        println!("enable it with:");
        println!("  systemctl --user daemon-reload");
        println!("  systemctl --user enable --now agy-rpc.service");
    }

    println!("open a new Antigravity session to load the hook.");
    ExitCode::SUCCESS
}

fn uninstall_cmd(systemd: bool) -> ExitCode {
    let pdir = install::plugin_dir(&paths::agy_config_home());
    match install::remove_plugin(&pdir) {
        Ok(true) => println!("removed plugin {}", pdir.display()),
        Ok(false) => println!("plugin not installed ({})", pdir.display()),
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    if systemd {
        let unit = install::systemd_unit_path();
        let wants = unit
            .parent()
            .map(|d| d.join("default.target.wants/agy-rpc.service"));
        if let Some(wants) = wants {
            match install::remove_path(&wants) {
                Ok(true) => println!("removed {}", wants.display()),
                Ok(false) => {}
                Err(e) => {
                    eprintln!("{e}");
                    return ExitCode::FAILURE;
                }
            }
        }
        match install::remove_path(&unit) {
            Ok(true) => {
                println!("removed {}", unit.display());
                println!("run: systemctl --user daemon-reload");
            }
            Ok(false) => println!("systemd unit not installed ({})", unit.display()),
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn status_cmd() -> ExitCode {
    let sock = paths::socket_path();
    let Ok(mut s) = UnixStream::connect(&sock) else {
        println!("daemon:   not running (socket {})", sock.display());
        return ExitCode::FAILURE;
    };
    let mut out = String::new();
    let ok = s.write_all(b"STATUS").is_ok()
        && s.shutdown(Shutdown::Write).is_ok()
        && s.read_to_string(&mut out).is_ok();
    print!("{out}");
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

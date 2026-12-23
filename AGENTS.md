# AGENTS.md - Working Guide for `agy-rpc`

Lean Rust binary that mirrors Antigravity CLI (`agy`) sessions to Discord Rich Presence on Linux.

## Hard Constraints

- **Update `docs/Development.md` when you finish a job.** Record meaningful changes, verified findings, gotchas, test results, and updated status there before wrapping up.
- **Keep `README.md` concise, human, and free of em dashes.**
- **Never edit AGY's internal state files** (`~/.gemini/antigravity-cli/**`). Read-only inspection (presence lock probing, annotation titles, transcript tailing) is fine. The only write outside this repo is `agy-rpc install` / `uninstall` (which the user runs) managing `~/.gemini/config/plugins/agy-rpc/` and `~/.config/agy-rpc/config.toml`.
- **Keep dependencies lean.** Do not add `clap`, `tokio`, or async runtimes. Current dependencies are `serde`, `serde_json`, and `toml` only. Keep `[profile.release]` on `lto = "thin"` and **never** set `panic = "abort"` (`hook` relies on `catch_unwind` to guarantee exit 0).
- **`agy-rpc hook` is on the critical path of every AGY tool call and model invocation.** It must finish in a few milliseconds, print **nothing** to stdout, and **always exit 0**.
- **Privacy default = project + branch + model + activity.** All template variables are filtered in `src/presence.rs` (`variables()`). File names, command program names, session titles, and token/turn stats stay opt-in. `{cost}` is accepted for grok-rpc template compatibility and stays empty. Full shell commands and user prompts are never sent.

## Architecture

```text
AGY hook (stdin JSON) -> agy-rpc hook -> Unix socket ($XDG_RUNTIME_DIR/agy-rpc.sock)
                      -> agy-rpc daemon -> Discord IPC (discord-ipc-N)
```

- **Hook installation**: Self-contained global plugin at `~/.gemini/config/plugins/agy-rpc/{plugin.json,hooks.json}` (`SessionStart`, `PreInvocation`, `PostInvocation`, `PreToolUse`, `PostToolUse`, `Stop`).
- **Liveness**: `src/daemon/liveness.rs` probes `~/.gemini/antigravity-cli/presence/<conversationId>.lock` every 15s using non-blocking `File::try_lock()` (Linux `flock(2)`). `WouldBlock` = alive; lock acquired (immediately unlocked) = exited; missing = 30s grace window.
- **Enrichment**: `src/daemon/enrich.rs` reads `.git/HEAD` & `.git/config` directly (no `git` subprocess), parses `title:"..."` from `annotations/<id>.pbtxt`, incrementally tails the hook `transcriptPath` (CLI: `brain/<id>/.system_generated/logs/transcript_full.jsonl`, with fallback to that folder) for `PLANNER_RESPONSE` (model, effort, tokens) and `USER_INPUT` (turns), and caches `agy --version` once at daemon startup.
- **Config**: TOML at `~/.config/agy-rpc/config.toml` (`AGY_RPC_CONFIG` override), hot-reloaded by mtime/size every 500ms. `DEFAULT_TOML` must always parse equal to `Config::default()` (enforced by unit test).

## Commands

- Fast dev build & tests: `cargo test --offline`
- Lint: `cargo clippy --offline -- -D warnings`
- Release build: `cargo build --release --offline`
- Foreground daemon with debug logs: `AGY_RPC_LOG=debug cargo run -- daemon`
- Smoke test hook forwarding: `AGY_RPC_SOCKET=/tmp/agy-rpc-dev.sock cargo run -- hook < tests/fixtures/events/pre_tool_use_edit.json`
- Preview rendered states: `cargo run -- preview`

## Platform Scope

Linux only for now. Do not add macOS or Windows code paths unless explicitly requested.

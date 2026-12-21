# Development Log & Status (`agy-rpc`)

This file tracks architecture decisions, verified Antigravity CLI internals, build/test status, and next steps. Agents working in this repo should update it after finishing tasks (see `AGENTS.md`).

## Current Status

- **Phase 0 (Research & Assets)**: Done.
  - Verified AGY CLI (`1.6.1`) hook contract (`SessionStart`, `PreInvocation`, `PreToolUse`, `PostToolUse`, `Stop`) and global plugin discovery (`~/.gemini/config/plugins/<name>/`).
  - Verified crash-proof session liveness via exclusive `FLOCK` held by `agy` on `~/.gemini/antigravity-cli/presence/<conversationId>.lock`.
  - Verified local enrichment sources:
    - `~/.gemini/antigravity-cli/annotations/<conversationId>.pbtxt` (`title:"..."`)
    - `transcript.jsonl` (`PLANNER_RESPONSE` with `model`, `input_tokens`, `cache_read_tokens`, `output_tokens`; `USER_INPUT` for turns)
  - Prepared Discord Rich Presence assets in `assets/`:
    - Main logos: `agy.png` (540x540), `gemini.png` (960x960)
    - 12 Solar state icons from `mudrhiod/discord-iconpacks/plus/solar`, normalized to 512x512 `#F4F4F2` transparent PNGs centered at 68% canvas: `idle`, `thinking`, `edit`, `terminal`, `read`, `search`, `web`, `subagent`, `approval`, `compact`, `error`, `mcp`.
- **Phase 1-3 (Core Implementation, Config/Presets, Install & Docs)**: Done and verified.
  - Lean Rust crate (`edition = "2024"`, 20 locked crates total: `serde` + `serde_json` + `toml` only, hand-rolled CLI parser without `clap`, `lto = "thin"`).
  - Discord Application Client ID: `1584466615251107934`.
  - Built-in presets: `default`, `unhinged`, `mommy`, `nsfw`.
  - CLI commands: `hook`, `daemon`, `start`, `status`, `pause`, `resume`, `preview`, `preset`, `config path|init|check`, `install`, `uninstall`.
  - Verified metrics:
    - Unit tests: 33 passed, 0 failed (`cargo test --offline`, 0.40s incremental compile).
    - Lint: `cargo clippy --offline -- -D warnings` clean (0 warnings).
    - Release build: 9.00s clean from scratch, 1.3 MB stripped binary (`target/release/agy-rpc`).
    - Hook latency (20 runs against live daemon): median `1.41 ms` (`0.82 ms` min, `2.05 ms` max), 0 stdout bytes.
    - Plugin validation: `agy plugin validate --strict` passes with 0 warnings (`hooks: 1`).
    - Live end-to-end verified: AGY loaded `~/.gemini/config/plugins/agy-rpc`, autospawned `agy-rpc daemon` on `PreInvocation`, connected to Discord at `/run/user/1000/discord-ipc-0` (`client_id 1584466615251107934`), and rendered live session state (`Antigravity 1.6.1 · gemini-4-neon`, `Running a command`, `terminal` icon).

## Verified Gotchas & Design Decisions

1. **Lean Rust vs compile time**: Dropping `clap` removes ~40 proc-macro crates, and using `lto = "thin"` instead of `lto = true` + `codegen-units = 1` keeps release builds fast while keeping the binary tiny and `<1 ms` hook startup.
2. **Never set `panic = "abort"`**: `src/hook.rs` catches panics via `std::panic::catch_unwind` so a broken hook never fails an AGY tool call.
3. **Hook stdout stays empty**: AGY `PreToolUse` treats `"decision": "allow"` as auto-approving a tool and `{}` can be problematic depending on hook mode. Printing nothing and exiting `0` keeps the hook strictly observational without affecting user permission prompts.
4. **No `SessionEnd` hook in AGY**: Solved cleanly by `File::try_lock()` probing `~/.gemini/antigravity-cli/presence/<conversationId>.lock` every 15s. Because Linux `flock(2)` works on `O_RDONLY` file descriptors and releases automatically on exit or `SIGKILL`, liveness is simpler and more reliable than PID polling.
5. **PascalCase tool args**: AGY tool calls pass PascalCase argument keys (`Path`, `CommandLine`, `TypeName`, etc.), unlike Grok's snake_case. `src/daemon/state.rs` checks both forms defensively.
6. **No `cost` or `permission_mode` variables**: AGY tracks plan/credit usage rather than per-turn USD ticks and does not emit `permissionMode` in hook payloads. Available stats are `{tokens}` and `{turns}` (gated behind `privacy.show_stats`).
7. **Token deduplication**: `src/template.rs` suppresses duplicate `{file}` and `{command}` tokens on the same rendered line so `{activity}[ {file}]` renders `Editing main.rs` rather than `Editing main.rs main.rs`.

## Next / Backlog

- Capture live AGY hook payloads into `tests/fixtures/events/` for regression tests.
- Monitor GitHub Actions `ci` and `release` workflows for `v0.1.0` (`x86_64-unknown-linux-musl` + `aarch64-unknown-linux-musl`).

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
- **Parity pass (AGY 1.6.3)**: Done and verified.
  - Root cause of the live mismatch: `~/.config/agy-rpc/config.toml` used grok-rpc's `{cost}` variable, which agy-rpc rejected. The daemon kept built-in defaults, so `preset = "unhinged"` never applied and the grok-style details/state templates never loaded.
  - `{cost}` is now a known stats variable. It stays empty because AGY does not write a per-session USD cost, so `[ · {cost}]` hides itself.
  - Live CLI hooks send `transcriptPath` as `~/.gemini/antigravity-cli/brain/<id>/.system_generated/logs/transcript_full.jsonl`. That file has the same `PLANNER_RESPONSE` token fields as `transcript.jsonl`. If the hint is missing, enrichment falls back to `transcript_full.jsonl` and then `transcript.jsonl`.
  - Live hook tool args are unquoted (`Path`, `CommandLine`). Transcripts still wrap some values in extra quotes, so file/command parsing strips those quotes.
  - Session stats refresh on every hook event. Plugin hooks now include `PostInvocation`.
  - Captured and redacted live payloads live in `tests/fixtures/events/`.
  - Verified metrics:
    - Unit tests: 43 passed, 0 failed (`cargo test --offline`).
    - Lint: `cargo clippy --offline -- -D warnings` clean.
    - Release build: 5.86s incremental, stripped binary installed to `~/.local/bin/agy-rpc`.
    - Hook latency (20 runs against live daemon): median `1.06 ms` (`0.82 ms` min, `1.34 ms` max), 0 stdout bytes, exit 0.
    - `agy-rpc config check` accepts the grok-style local config. Preview with `unhinged` rendered `Butchering main.rs`, `Staring at README.md like it owes me`, `Running cargo`, and `agy-rpc ✦ 1.3M tokens`. `{cost}` stayed hidden.
    - Live AGY turn: Discord payload showed `Staring at Cargo.toml like it owes me`, `Running sleep`, unhinged thinking/idle lines, and tokens climbing `13.7K` → `27.7K` → `41.7K`.

## Verified Gotchas & Design Decisions

1. **Lean Rust vs compile time**: Dropping `clap` removes ~40 proc-macro crates, and using `lto = "thin"` instead of `lto = true` + `codegen-units = 1` keeps release builds fast while keeping the binary tiny and `<1 ms` hook startup.
2. **Never set `panic = "abort"`**: `src/hook.rs` catches panics via `std::panic::catch_unwind` so a broken hook never fails an AGY tool call.
3. **Hook stdout stays empty**: AGY `PreToolUse` treats `"decision": "allow"` as auto-approving a tool and `{}` can be problematic depending on hook mode. Printing nothing and exiting `0` keeps the hook strictly observational without affecting user permission prompts.
4. **No `SessionEnd` hook in AGY**: Solved cleanly by `File::try_lock()` probing `~/.gemini/antigravity-cli/presence/<conversationId>.lock` every 15s. Because Linux `flock(2)` works on `O_RDONLY` file descriptors and releases automatically on exit or `SIGKILL`, liveness is simpler and more reliable than PID polling.
5. **PascalCase tool args**: AGY tool calls pass PascalCase argument keys (`Path`, `CommandLine`, `TypeName`, etc.), unlike Grok's snake_case. `src/daemon/state.rs` checks both forms defensively.
6. **`{cost}` is accepted but empty**: AGY tracks plan/credit usage rather than per-turn USD ticks and does not emit `permissionMode` in hook payloads. `{cost}` is a known variable so grok-rpc templates load. Available stats with a real value are `{tokens}` and `{turns}` (gated behind `privacy.show_stats`).
7. **Token deduplication**: `src/template.rs` suppresses duplicate `{file}` and `{command}` tokens on the same rendered line so `{activity}[ {file}]` renders `Editing main.rs` rather than `Editing main.rs main.rs`.

- **GitHub & Release (`v0.1.0`)**: Published to `https://github.com/caffeinepx/agy-rpc`.
  - Release `v0.1.0` built and published static musl binaries + SHA-256 checksums for `x86_64-unknown-linux-musl` (`1.35 MiB`) and `aarch64-unknown-linux-musl` (`1.19 MiB`).
  - `README.md` showcases `assets/preview.png`, one-line `install.sh`, release download, and Cargo install instructions.
- **GitHub & Release (`v0.1.1`)**: Parity and config-load fixes. See `CHANGELOG.md`.
  - Tag `v0.1.1` builds the same musl release assets as `v0.1.0`.

8. **Live hook payloads (AGY 1.6.3)**: camelCase protojson with `conversationId`, `workspacePaths`, `transcriptPath`, `modelName`, `lastUserInput`, and `toolCall.{id,name,args}`. `PostToolUse` also includes `result`. Fixtures redact `lastUserInput`, tool results, and file contents.

- **README config guide**: The README Configure section now says the config file has more than the two starter examples, lists the common switches, and points to `docs/config.md` as the full guide.

## Next / Backlog

- None for this parity pass.

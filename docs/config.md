# Configuring `agy-rpc`

This is the full configuration guide. The README only shows the common switches.

Config file: `~/.config/agy-rpc/config.toml`. Override the path with `AGY_RPC_CONFIG`.

- `agy-rpc config init` writes a fully commented default file.
- `agy-rpc config check` validates the file and previews the presence across sample states using the current directory.
- `agy-rpc config path` prints the active config path.

The running daemon reloads the file about 0.5 s after you save it. If a save has a syntax or validation error, the daemon keeps the last valid config and `agy-rpc status` shows the error.

## Top-level settings

| Key | Values | Default |
|---|---|---|
| `client_id` | Discord application ID (its name is what shows after "Playing") | `1584466615251107934` |
| `activity_type` | `playing` `listening` `watching` `competing` | `playing` |
| `status_display` | What the member list shows: `name` `state` `details` | `name` |
| `timestamp` | Elapsed timer: `session` `turn` `none` | `session` |
| `idle_timeout_minutes` | Minutes before an idle session times out (`0` = never) | `15` |
| `idle_behavior` | After the timeout: `clear` hides the session, `keep` keeps showing it | `clear` |
| `preset` | Active `[presets.<name>]` pack | `default` |

## Templates

- `{var}` inserts a variable.
- `{var|fallback}` uses the fallback text when the variable is empty.
- `[ ... ]` is an optional section. It is dropped if any `{var}` directly inside it is empty.
- `{file}` and `{command}` are skipped when that same token is already on the line, so `{activity}[ {file}]` stays `Editing main.rs` instead of repeating the name.
- `\{ \} \[ \] \\` are literal characters. Inside double-quoted TOML strings, double the backslash (`\\[`).

`[display]` holds `details`, `state`, `large_image`, `large_text`, `small_image`, and `small_text`. Any field that renders empty is omitted. Images can be asset keys uploaded to your Discord app (`agy`, `gemini`, or the Solar state icons in `assets/`) or `https://` URLs.

`[display.states.<state>]` overrides any display field for one state. `[presets.<name>]` defines a pack of `{activity}` lines and `{sessions}` lines (`sessions_2`, `sessions_3`, `sessions_many`). `[labels]` overrides individual lines on top of the active pack. Labels cannot reference `{activity}` or `{sessions}`.

States: `idle`, `thinking`, `approval`, `compacting`, `error`, `edit`, `terminal`, `read`, `search`, `web`, `subagent`, `plan`, `question`, `media`, `mcp`, `other`.

## Variables

| Variable | Value | Privacy switch |
|---|---|---|
| `project` | Workspace folder name (`hidden_project_name` for hidden projects) | `show_project` |
| `branch` | Git branch (read directly from `.git/HEAD`) | `show_branch` |
| `model`, `effort` | e.g. `gemini-4-neon`, `high` | `show_model` |
| `activity` | Rendered label for the current state | always on |
| `activity_icon`, `state_key` | e.g. `edit` | always on |
| `file` | Basename of the file being edited or read (no path) | `show_file_names` (off) |
| `command` | Program being run, e.g. `cargo` (arguments are never shown) | `show_commands` (off) |
| `mcp_server` | Server name for MCP tool calls | always on |
| `error` | Error summary (e.g. `Rate limited`, `Server error`) | always on |
| `session_title` | Antigravity conversation title from annotations | `show_session_title` (off) |
| `tokens`, `cost`, `turns` | Session totals from the conversation transcript (`1.3M`, `4`). `{cost}` is accepted so grok-rpc templates load, and stays empty because Antigravity does not record a per-session USD amount | `show_stats` (off) |
| `edits`, `commands` | Edit and command counts for this session | always on |
| `subagents` | Number of active subagents (empty when 0) | always on |
| `other_sessions`, `session_count` | Number of other open sessions (empty when 0), and total count | always on |
| `sessions` | Active pack's `sessions_2` / `sessions_3` / `sessions_many` line (empty with 1 session) | always on |
| `agy_version` | Installed `agy` version, e.g. `1.6.1` | always on |
| `repo_url`, `repo_name` | From git `origin` remote (`https://...` and `owner/name`) | hidden for hidden projects |

A workspace matching `privacy.hidden_projects` always hides `branch`, `file`, `command`, `session_title`, `repo_url`, and `repo_name` regardless of the toggles above. Plain paths hide that directory and everything below it; globs support `*`, `**`, and `?`.

## Buttons

Add up to 2 `[[buttons]]` with `label` and `url` (both are templates). A button whose URL does not render to an `http(s)://` URL is skipped. Discord only displays buttons to other users, not to yourself.

## Example

```toml
activity_type = "watching"

[display]
details = "{project}[ ({branch})]"
state = "{activity}[ · {tokens} tokens]"
large_image = "gemini"

[display.states.idle]
state = "AFK"
small_image = ""

[labels]
terminal = "Running {command|a command}"

[privacy]
show_commands = true
show_stats = true
hidden_projects = ["~/work"]

[[buttons]]
label = "View {repo_name}"
url = "{repo_url}"
```

## Commands

- `agy-rpc pause` / `agy-rpc resume`: hide or show presence while keeping session tracking active (persists across restarts).
- `agy-rpc preview`: print rendered presence for sample states.
- `agy-rpc preset` / `agy-rpc preset <name>`: list packs or switch the active one (hot-reloaded automatically).
- `agy-rpc install [--force] [--systemd]`: writes the global AGY plugin at `~/.gemini/config/plugins/agy-rpc/` and a default config if missing. With `--systemd`, also writes `~/.config/systemd/user/agy-rpc.service`.
- `agy-rpc uninstall [--systemd]`: removes the global AGY plugin (and unit with `--systemd`), leaving your config intact.

<div align="center">

<img src="assets/agy.png" width="112" alt="agy-rpc logo">

# agy-rpc

**Show what Antigravity CLI is doing on your Discord profile.**

<a href="https://github.com/caffeinepx/agy-rpc/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/caffeinepx/agy-rpc/ci.yml?branch=main&label=ci"></a>
<a href="https://github.com/caffeinepx/agy-rpc/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/caffeinepx/agy-rpc?label=release"></a>
<a href="LICENSE"><img alt="MIT license" src="https://img.shields.io/github/license/caffeinepx/agy-rpc"></a>
<img alt="Linux" src="https://img.shields.io/badge/platform-Linux-FCC624?logo=linux&logoColor=black">
<img alt="Rust" src="https://img.shields.io/badge/built%20with-Rust-dea584?logo=rust&logoColor=white">

<br><br>

<img src="assets/preview.png" width="440" alt="agy-rpc Discord Rich Presence preview">

</div>

Your project, git branch, active model, and what `agy` is currently doing (thinking, reading, editing, running a command, delegating to subagents) show up live on Discord. When `agy` exits, the presence clears itself automatically.

## Install

Needs Linux (`x86_64` or `aarch64`), Antigravity CLI (`agy`), and the Discord desktop app (native, Flatpak, Snap, or Vesktop).

```sh
curl -fsSL https://raw.githubusercontent.com/caffeinepx/agy-rpc/main/install.sh | sh
```

Then open a new `agy` session (or send a prompt in an existing one). That's it.

The script installs `agy-rpc` to `~/.local/bin` without sudo, registers the global Antigravity plugin hook, and asks whether to start at login with systemd. Pass `sh -s -- --systemd`, `--no-systemd`, `--version v0.1.1`, or `--uninstall` to skip the prompt or remove it.

You can also download a prebuilt binary from [Releases](https://github.com/caffeinepx/agy-rpc/releases) or build from source:

```sh
cargo install --git https://github.com/caffeinepx/agy-rpc
agy-rpc install
```

## Presets

Four text packs come built in: `default`, `unhinged`, `mommy`, and `nsfw`. The last three are 18+, and `default` stays active until you switch.

```sh
agy-rpc preset           # list packs
agy-rpc preset unhinged  # switch live (daemon hot-reloads)
```

## Configure

The default card is enough to get started. The config file has a lot more than that: card text, presets, privacy, idle timeout, Discord images, buttons, and hidden projects.

Edit `~/.config/agy-rpc/config.toml`. Changes apply automatically about half a second after you save.

```toml
[display]
details = "{project}[ · {branch}]"
state   = "{activity}[ · {sessions}]"

[privacy]
show_file_names = true   # "Editing main.rs" instead of "Editing code"
```

Common things people change:

- `preset` picks a text pack. `agy-rpc preset unhinged` switches it live.
- `[display]` sets the two Discord lines, the images, and per-state overrides.
- `[privacy]` turns on file names, command names, titles, and token stats.
- `idle_timeout_minutes` and `timestamp` control when a quiet session disappears and whether the elapsed timer runs.
- `[[buttons]]` adds up to two links. Only other people see them.

By default, only the project name, git branch, model, and activity type are shared. File names, command program names, token/turn stats, and conversation titles are opt-in. `{cost}` is accepted in templates and stays empty, because Antigravity does not record a per-session dollar amount. Full shell commands and prompts are never sent.

The full guide is **[docs/config.md](docs/config.md)**. It lists every setting, template variable, custom preset, and hidden-project rule. `agy-rpc config init` writes a commented default file, and `agy-rpc config check` validates yours and previews the result.

## Commands

```sh
agy-rpc status          # daemon state, sessions, and current Discord payload
agy-rpc pause / resume  # hide or restore presence without stopping tracking
agy-rpc preview         # render sample states with your current config
agy-rpc config check    # validate config.toml and preview output
```

Nothing showing up? Run `agy-rpc status` and check Discord's *Settings -> Activity Privacy -> Share your detected activities*. Daemon logs live at `~/.local/state/agy-rpc/daemon.log`.

## Credits & License

[MIT](LICENSE). Activity state icons come from the Solar icon pack in [discord-iconpacks](https://github.com/mudrhiod/discord-iconpacks). Not affiliated with Google or Discord.

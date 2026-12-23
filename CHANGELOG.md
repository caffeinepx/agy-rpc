# Changelog

## [0.1.1] - 2026-12-23

Fixes grok-rpc style configs and brings live Antigravity presence in line with the captured CLI hook payloads.

### Fixed

- Accept `{cost}` in templates so grok-rpc style configs load. `{cost}` stays empty because Antigravity does not record a per-session USD amount, and `[ · {cost}]` hides itself.
- Apply the selected preset and custom display templates again. An unknown `{cost}` variable previously made the daemon keep the built-in defaults, so packs such as `unhinged` never showed up.
- Read session tokens, turns, model, and effort from the live CLI transcript path (`transcript_full.jsonl`), with a fallback to the conversation brain logs.
- Refresh transcript stats on every hook event so token counts can update during a turn.
- Show file names and command program names from live hook args, including transcript values wrapped in extra quotes.

### Changed

- Install the `PostInvocation` hook so model and token updates are not stuck until the next `PreInvocation` or `Stop`.
- `agy-rpc preview` prints the active preset.

### Notes

- File names, command names, and stats stay opt-in. Full shell commands and prompts are never sent.
- After updating, run `agy-rpc install --force` so the plugin picks up `PostInvocation`.

## [0.1.0] - 2026-12-21

First release.

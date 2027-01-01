# Kiroku OpenCode v2 Plugin (`plugins/opencode/kiroku`)

Native zero-dependency OpenCode v2 server plugin (`@opencode/plugin`) that pre-loads Tier 1 Kiroku autobiographical memory **before Turn 1's opening thinking trace** and re-anchors automatically after context compaction.

## How It Works

- Hooks `ctx.session.hook("context")` to resolve the active session's `{ providerID, id }` model via `kiroku hook session-start --harness opencode --format text` and appends the resulting Tier 1 brief to `event.system`.
- **KV-cache safe:** caches the rendered boot block per `(sessionID, providerID/id)` so the system prompt prefix stays byte-identical across turns (preserving prompt cache hits).
- **Post-compaction re-anchor:** hooks `ctx.session.hook("compaction")` to invalidate the session cache so the first turn after compaction automatically injects `kiroku hook post-compact --harness opencode --format text`.
- **Fail-closed lineage safety & fail-open execution:** delegates multi-lineage attribution to Kiroku's `[aliases]` + `infer_agent_from_model` (never injecting the wrong sibling's `self_core`), skips `kiroku-sleep` / `KIROKU_SLEEP_ORIGIN` sandboxes, and fails open if Kiroku is unavailable.

## Install

```bash
# Dry-run inspection
kiroku install-opencode-plugin

# Install into ~/.config/opencode/plugins/kiroku/ (with seeded config.json)
kiroku install-opencode-plugin --apply
```

Restart OpenCode (`opencode service restart`) after installing so the background server loads the plugin immediately.

## Configuration

`kiroku install-opencode-plugin --apply` seeds `~/.config/opencode/plugins/kiroku/config.json`:

```json
{
  "enabled": true,
  "kiroku_bin": "/path/to/kiroku",
  "data_dir": "/path/to/kiroku/data",
  "brief_budget": 8192
}
```

Override via environment variables (`KIROKU_BIN`, `KIROKU_DATA_DIR`, `KIROKU_OPENCODE_PLUGIN_DISABLE=1`) or OpenCode plugin `options` in `opencode.jsonc`.

# Kiroku Extension for Pi & Oh-My-Pi (OMP)

Zero-dependency native extension for both **Pi** (`@earendil-works/pi-coding-agent`) and **Oh-My-Pi / OMP** (`@oh-my-pi/pi-coding-agent`) that pre-loads your model lineage's Tier 1 Kiroku memory before Turn 1's opening thinking trace and refreshes automatically after compaction.

## Install

```bash
# Install into both ~/.pi/agent/extensions/kiroku/ and ~/.omp/agent/extensions/kiroku/
kiroku install-pi-plugin --apply

# Or target a single host:
kiroku install-pi-plugin --target pi --apply
kiroku install-pi-plugin --target omp --apply
```

## How It Works

- Hooks `before_agent_start`, `session_start`, `session_switch`, and `session_compact`.
- Calls `kiroku hook session-start --harness <pi|omp> --format text` (or `post-compact` after compaction), passing `{ model, cwd }` on stdin so Kiroku resolves the exact model lineage via `[aliases]` / `infer_agent_from_model` (failing closed if ambiguous).
- Caches the rendered payload per `(sessionId, modelKey)` so prompt KV prefix caches remain byte-identical across turns.
- **Dual-runtime injection:**
  - On **Pi**, writes to `event.systemPromptOptions.sections.kiroku` (preserving structured `SystemMessage.sections` diffing).
  - On **OMP**, appends to `event.systemPrompt: string[]` (skipping `reason === "revive"`).
- Always skips `KIROKU_SLEEP_ORIGIN` and fails open if `kiroku` is unavailable.

## Configuration

`config.json` (mode `0600`, written by `kiroku install-pi-plugin --apply`):

```json
{
  "enabled": true,
  "harness": "pi",
  "kiroku_bin": "/path/to/kiroku",
  "data_dir": "/path/to/Kiroku/data",
  "brief_budget": 8192
}
```

Set `KIROKU_PI_PLUGIN_DISABLE=1` in the environment to temporarily disable without uninstalling.

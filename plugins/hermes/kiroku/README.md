# Kiroku (記録) MemoryProvider Plugin for Hermes Agent

Native zero-dependency `MemoryProvider` plugin that registers **Kiroku (記録)** directly inside Hermes Desktop's **Agents → \<profile\> → Memory & Context → Memory provider** dropdown (and `hermes memory setup`).

## Install (Recommended — One Command)

```bash
kiroku install-hermes-plugin --profile <name> --apply
# Or for the default profile:
kiroku install-hermes-plugin --profile default --apply
```

This installs the plugin into `<hermes_profile_dir>/plugins/kiroku/` and pre-seeds `<hermes_profile_dir>/kiroku/config.json` with your `data_dir`, `kiroku_bin`, `agent_id`, and auto-detected `brief_budget` without modifying `memory.provider` until you select **Kiroku (記録)** in Hermes Desktop (or set `memory.provider: kiroku` in `config.yaml`).

## Features
- **Zero extra Python dependencies** (100% Python stdlib).
- **Direct local Unix-socket client** (`DaemonEnvelope` over `AF_UNIX`, sub-10ms round-trips sharing Kiroku's warm ONNX + `int8`/`f32` RAM vector slab) with automatic daemon launch, mutually authenticated **Streamable HTTP (`KirokuHMAC-SHA256`)**, and stdio fallback.
- **Automatic Tier 1 boot injection** via `system_prompt_block()` + fast background per-turn hybrid FTS5+ONNX `prefetch()`.
- **All 11 Kiroku tools exposed natively** (`kiroku_boot`, `kiroku_search`, `kiroku_timeline`, `kiroku_read`, `kiroku_record`, `kiroku_fact_set`, `kiroku_core_update`, `kiroku_amend`, `kiroku_consolidate`, `kiroku_pending`, `kiroku_agents`) with per-profile `agent_id` isolation (strictly compliant with Hermes's `#140058` multi-profile multiplexing contract), **Rigor v5 filter/schema parity** (`epistemic_status`, `investigation_status`, `evidence_basis`, `evidence_ref`, `rival_refutation`, `reconsider_if`, `evidence_links`, plus `kiroku_pending` `rigor` / `queue_rigor_cue` / `acknowledge_rigor`), and automatic updates via `kiroku sync-harnesses --apply` (preserving locally edited plugin files and `kiroku/config.json`).

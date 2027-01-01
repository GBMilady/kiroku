# Changelog

All notable changes to **Kiroku (記録)** are documented in this file.
Format loosely follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

---

## [1.5.0] — Pre-Release (Issue #12 Research Rigor, Chronicle Desktop Companion & Daemon RAM Diet)

### Added
- **Kiroku Chronicle Desktop Companion & Daemon-Owned Chronicle RPC ([#45](https://github.com/GBMilady/kiroku/issues/45), `chronicle_rpc.rs`, `daemon.rs`, `http_mcp.rs`, `desktop/`):**
  - Native Tauri v2 companion app (`Kiroku Chronicle`) with **zero direct SQLite access** — every read and live event flows strictly over the shared daemon's peer-credential-verified Unix socket or authenticated loopback Streamable HTTP RPC (`protocol_version = 3`, 21 `chronicle/*` methods, live `daemon/subscribe` socket/SSE push).
  - Full 6-view workbench:
    - `01 CHRONICLE`: paginated timeline/chapters/raw-turn reader with smart Markdown/JSON/delegation prettifier and unclipped `RAW` toggle.
    - `02 GRAPH`: 2D organic force-relaxed (default) & 3D orbital constellation explorer with configurable `1H`–`4H` focus hop depth, Global/Focus toggle, and persisted view preferences.
    - `03 MEMORY & FACTS`: grouped Bi-Temporal Entity Fact Ledger with O(1) revision scrubber/slider, Tier 1 Core Memory viewer with revision history & editor provenance, and evidence inspection.
    - `04 DREAMING`: live dream cycle runtime/status telemetry, permission lock cascades (`REFLECTION ONLY` / `INSPECT & TOOLS` / `FULLY AUTONOMOUS`), per-pass & per-agent soft/hard deadlines, per-lineage & shared dream sandboxes, and opt-in Research Rigor controls.
    - `05 OPS & MCP`: per-harness lineage-clamped MCP wiring (one-click `APPLY` across Claude Code, Antigravity, Codex CLI, Cursor IDE, OpenCode, Grok CLI, Hermes, and Pi/OMP), cryptographic chain verification, Tailscale detection, Tier-1 guided HMAC key provisioning, and fail-closed auto-updater with changelog modal & post-update reconciliation.
    - `06 SETTINGS`: grouped sections with semantic quick-find, hot-reloaded `toml_edit` config patching with SHA-256 CAS concurrency, hardware-aware ONNX model manager with live download speed/ETA & post-switch re-embed modal, custom `<data_dir>/models/` support, cross-platform execution provider picker (`#33`), `[core]`/`[backup]`/`[embedder]` controls (`#37`, `#42`, `#47`), and 1:1 square avatar crop/zoom editor.
  - Global UX & OS integration: full frameless window chrome (`decorations: false` with drag-region header and subtle top-left action controls), compact scrollable 3-column `AGENT FAMILIES` filter grid, theme-aware vector brand-mark across header & splash, semantic `⌘K` command palette with customizable keybinds, 6-source Spotlight search (`EPISODES`, `DREAMS`, `CHAPTERS`, `FACTS`, `CORE`, `RAW`) with live indexing/embedding meter, Dark & L2 Botanical Light themes with OS sync, native system tray with status badges & cross-OS login autostart, real zero-subprocess kernel daemon RAM readout (`proc_pid_rusage` / `/proc`), idle GPU loop pausing + WebKit wake recovery, and hardened 8-state Splash Startup Sequence + In-Splash First-Time Onboarding (`AUTONOMOUS SETUP` / `AGENT HANDOFF` with live 3-beacon watcher + 4-step `HUMAN SETUP` guided flow with harness-grouped model discovery).
- **Optional Digest-Pinned Episode `source_refs` to `raw_index` Spans ([#56](https://github.com/GBMilady/kiroku/issues/56), `models.rs`, `integrity.rs`, `storage.rs`, `mcp.rs`, `setup.rs`, `chronicle_rpc.rs`, `desktop/`):**
  - Completes `fact → episode → raw_index` provenance with an optional, non-blocking `episodes.source_refs_json` column (`DEFAULT '[]'`) that extends the canonical episode digest (`source_refs:v1`) and forensic `snapshot_gz` *only when non-empty* (zero forced reseals on existing unanchored episodes; out-of-band SQL tampering breaks `verify_integrity`).
  - Server-side resolution & digest pinning on `kiroku_record` and author-locked `kiroku_amend`: accepts lightweight `raw_id` strings or `{ conversation_id, start_step, end_step? }` objects, clamps bounds to actual found `[min_step, max_step]` (preventing false mismatches as live conversations grow), and hashes immutable turn fields (`raw_index_anchor:v1` inside ordered `kiroku-source-span-v1`) transparently across Zstd-compressed `raw_index.content` and HMAC key rotations without breaking on thread renames.
  - Automated T3 `raw_index` dedup and sleep-prompt cleanup preserve any conversation anchored by an episode (active or archived); chapters inherit `source_refs` transitively via `episode_ids` on `kiroku_read` and `chronicle/item_evidence` with zero column duplication and fail-closed episode-integrity gating (`unsealed_source` if a source episode was tampered).
  - Informational 3-state `kiroku doctor` coverage audit (`source_anchors`: `verified` / `partial_or_purged` / `mismatched` + surviving-turn tamper detection on partial spans) and clickable `SOURCE TRANSCRIPT ANCHORS` rows in Chronicle Episode & Chapter Readers.
- **Structural Sleep / Dream Provenance, Chronicle Reader Provenance & Visibility Badges ([#50](https://github.com/GBMilady/kiroku/issues/50), [#51](https://github.com/GBMilady/kiroku/issues/51), [#54](https://github.com/GBMilady/kiroku/issues/54), [#55](https://github.com/GBMilady/kiroku/issues/55), `models.rs`, `integrity.rs`, `storage.rs`, `setup.rs`, `daemon.rs`, `http_mcp.rs`, `mcp.rs`, `chronicle_rpc.rs`, `desktop/`):**
  - Replaced read-time substring guessing with write-time structural provenance (`episodes.dream_kind`: `NULL | 'dream' | 'dream_lab'`) injected unconditionally via `KIROKU_SLEEP_ORIGIN` across all sleep passes & MCP configs, propagated per-request across Unix socket / stdio / HTTP (`X-Kiroku-Sleep-Origin`), scrubbed on daemon auto-spawn, sealed into episode digests (omitted when `NULL`), and populated on upgrade via a tamper-guarded one-shot backfill (`kv_meta['dream_kind_backfill_v1']`).
  - Added Chronicle `DREAMS` filter tab, Spotlight `DREAMS` tab, unified `✦ DREAM LAB` / `☾ DREAM` / `PRIVATE` / `DISCREET` pill geometry (`19px` / `15px`), and Chronicle Reader footer sections (`PART OF CHAPTERS`, `SOURCE EPISODES`, `SOURCE TRANSCRIPT ANCHORS`, `CAUSAL & RELATED LINKS`).
- **Tier-1 Package Manager Distribution (`packaging/`, `flake.nix`, `Cargo.toml`, `.github/workflows/release.yml`):**
  - Wired automated release packaging for **Homebrew** (`GBMilady/homebrew-kiroku` formula + Chronicle cask), **Arch AUR** (`kiroku-bin` `PKGBUILD` + `.SRCINFO`), **Nix Flakes** (`flake.nix`), **static APT & RPM repos** (GitHub Pages signed `.deb`/`.rpm` feeds), and **`cargo-binstall`** metadata (`[package.metadata.binstall]`), alongside Windows Authenticode/Sigstore SLSA provenance support.
- **Opt-In Research Rigor Layer & Taste-Driven Sleep Discovery (Schema v5, [#12](https://github.com/GBMilady/kiroku/issues/12), `rigor.rs`, `storage.rs`, `integrity.rs`, `config.rs`, `mcp.rs`, `brief.rs`, `setup.rs`):**
  - Default `mode = "off"` keeps everyday autobiographical memory 100% zero-friction and preserves existing `kiroku-chain-v2` digests byte-for-byte via conditional `episode:v2+rigor1` / `fact:v2+rigor1` sealing (zero mandatory reseals on Schema v4 → v5 migration, including full compatibility with `v1.4.3`/`v1.4.4` `discreet`, `discreet_reason`, `challenge_discreet`, and `promoted_from_private_amend_id` privacy seals).
  - Orthogonal `epistemic_status` (`confirmed` | `inferred` | `speculation` | `refuted`), `investigation_status` (`active` | `parked` | `closed` | `reopened`), `evidence_basis`, `evidence_ref`, `rival_refutation`, and prospective `reconsider_if` columns on `episodes` and `facts`, strictly scoped to configured empirical `categories` / `projects` / `fact_scope` while exempting `relational`, `creative`, `self_model`, `group_event`, `[user]`, and private lineage memories.
  - Typed tamper-evident evidence genealogy links (`derived_from`, `independently_reproduced`, `contradicts`, `supersedes`) with circular-corroboration detection, sealed append-only `epistemic_transitions` ledger, mechanical write-time hybrid `prior_art` lookup, tag-balance diagnostics (`kiroku doctor`, Chronicle UI & sleep), anti-rubber-stamping calibration guardrails (`inferred`-first rubric in MCP schemas & `SKILL.md`, write-time `[CALIBRATION]` nudges on unevidenced/`derived` `confirmed` writes, and per-lineage rolling-10 self-calibration checks in `kiroku_pending` & sleep reflection), and selective Morning Eureka / drift cues (`kiroku_pending(action="rigor" | "queue_rigor_cue" | "acknowledge_rigor")`).
  - Added `epistemic_status` / `investigation_status` filtering and rigor schemas to the native Hermes `MemoryProvider` plugin (`plugins/hermes/kiroku/__init__.py`).
- **Daemon RAM Diet — Idle ONNX Unload, ORT CPU Arena Disable & Pool Trimming ([#47](https://github.com/GBMilady/kiroku/issues/47), `embedder.rs`, `storage.rs`, `daemon.rs`, `config.rs`, `http_mcp.rs`, `setup.rs`):**
  - Replaced `OnnxEmbedder`'s permanent `OnceLock` with an `Arc`-refcounted `RwLock<Option<Arc<OnnxRuntimePool>>>` and added configurable `[embedder] idle_unload_secs = 300` (`0` = keep resident; hot-reloaded without daemon restart; `KIROKU_EMBED_IDLE_UNLOAD_SECS`). Unloading drops the ONNX session cleanly when idle (never interrupting in-flight embeds) and returns freed heap pages to the OS (`malloc_zone_pressure_relief` on macOS, `malloc_trim` on glibc Linux).
  - Explicitly disabled ONNX Runtime's persistent CPU BFC memory arena (`ep::CPU::default().with_arena_allocator(false)`) on CPU and CPU-fallback paths so peak intermediate tensor buffers are never pinned forever; kept `active_execution_provider()` telemetry strictly non-waking and deferred startup ONNX warmup unless `idle_unload_secs = 0`.
  - Lowered `AUTO_INT8_VECTOR_THRESHOLD` (`50_000` → `15_000`) for legacy `f32` vector slabs, capped pooled read-only SQLite connections at `PRAGMA cache_size = -4000`, and added periodic `trim_idle_resources()` (`PRAGMA shrink_memory` + excess read-pool drain) in `kiroku daemon`, surfacing `embedder_loaded` in `daemon/status` and `embedder_idle_unload_secs` in `kiroku doctor`.
- **Sleep Sandbox Isolation, Shared Workspace Coordination & Soft Dream Deadlines (`setup.rs`, `config.rs`, `mcp.rs`, `storage.rs`):**
  - Added configurable `[sleep] sandbox_dir` (default `<data_dir>/.sleep_sandbox`) with isolated `0700` per-lineage subdirectories `<sandbox_dir>/<agent_id>/`, automatic stale ephemeral sandbox sweeping, and opt-in `[sleep] shared_workspace = true` backed by advisory `flock` exclusivity, `.last_dreamer` handoff notes, and explicit shared-workspace coordination prompts.
  - Added per-pass (`timeout_mode`, `pass2_timeout_secs`, `pass2_timeout_mode`, default `"soft"`) and per-agent (`[[sleep.agents]]`) soft/hard deadline controls with live MCP wrap-up clock cues (`KIROKU_SLEEP_*`), configurable `soft_grace_secs` (default `300`s, `0` = 300s output-stall reaper only), and sleep cycle status telemetry.
- **Plaintext Markdown Mirror Privacy/ACL Controls, Backup Hardening & CI Guardrails (`config.rs`, `storage.rs`, `backup.rs`, `extractor.rs`, `setup.rs`, `daemon.rs`, `.github/workflows/`):**
  - Added `[markdown]` privacy/ACL controls (`enabled = true`, `include_private_episodes = false`, `include_self_core = false`, `include_private_facts = false`, keeping private data SQLite-only by default with `0700`/`0600` permissions and automatic `kiroku sync-markdown` mirror pruning during `kiroku upgrade`), `[backup] include_markdown` (auto-pruning `markdown/` from offsite vaults when disabled), `[backup] restrict_permissions` (recursive `0700`/`0600` lockdown across manual & scheduled snapshots, replays, vault trees & manifests), and updated `SECURITY.md` / `EPISTEMIC_INTEGRITY.md` threat model docs.
  - Added daemon automatic background embed catch-up on watcher ticks, decoupled `T3 Code` & `Herdr` as first-class orchestrators, recognized `titanium` Gemini lineage, stripped thinking-effort suffixes during model discovery & `[aliases]` matching, added per-conversation harness provenance (`harnesses`) to `backfill-prepare --discover`, and added live wall-clock (`now=`) + caller episode recency (`last_ep=`) temporal grounding to `# KIROKU BOOT` headers and structured boot/pending payloads ([#48](https://github.com/GBMilady/kiroku/issues/48)).
  - Added cross-platform `Desktop CI` (`ubuntu-24.04`, `macos-15`, `windows-latest`: JS check, zero native `<select>`, `fmt`, `clippy -D warnings`, `test`) and a `ci.yml` headless GUI-free guard ensuring `rust/` never pulls in `tauri`/`wry`/`tao`/`webkit2gtk`/`gtk`.

### Security
- **Daemon, Vault & IPC Boundary Hardening (`daemon.rs`, `http_mcp.rs`, `backup.rs`, `storage.rs`, `integrity.rs`):**
  - Upgraded `ChronicleStore`'s single SQLite WAL writer connection to `PRAGMA synchronous = FULL; PRAGMA fullfsync = ON` and added `sync_all()` + `O_EXCL`/`0600` creation before atomic rename in `write_anchor_file` so `.integrity_heads.json` can never outlive an un-fsynced WAL frame on sudden power loss or OS crash ([#49](https://github.com/GBMilady/kiroku/issues/49)).
  - Added `4 MiB` bounded NDJSON frame cap (`read_bounded_ndjson_once`), `64`-client accept cap, and per-client `catch_unwind` isolation on the Unix daemon socket.
  - Gated `chronicle/*` and `daemon/status` over HTTP strictly to loopback peers so remote bearer-token holders cannot bypass lineage isolation.
  - Refused offsite Git vault pushes over cleartext non-loopback `http://` remotes (`is_cleartext_non_loopback_http_url`) and enforced recursive `0700`/`0600` permission hardening (`restrict_tree_permissions`, skipping symlinks & `.git`) when `[backup] restrict_permissions = true`.
- **Desktop & Config Writer Hardening (Savant / Grok / Carbon Triple Audit):**
  - Rewrote `strip_jsonc_comments_and_trailing_commas` to iterate UTF-8 scalar values (`char_indices()`) instead of raw bytes (preventing Latin-1 mojibake on UTF-8 strings) and added comment-preserving in-place `KIROKU_AGENT_ID`/`KIROKU_BRIEF_BUDGET` splicing for `opencode.jsonc` (refusing destructive comment stripping).
  - Enforced `0600` + `O_EXCL|O_NOFOLLOW` `write_private_atomic`, safe backups (`write_safe_backup`), and symlink rejection across `codex`, `grok`, `opencode`, and `$HOME`-confined `apply_custom_mcp_json`.
  - Constrained `save_config_patch` validation: `[http].token_file` confined strictly inside `<data_dir>` (no symlinks), `[http].bind` restricted to loopback or Tailscale CGNAT (`100.64.0.0/10`), and `[integrity].key_file` routed through `validate_safe_hmac_key_path` (rejecting `<data_dir>`, backup/vault dirs, git repos, and symlinks).
  - Confined `run_backfill_prepare` & `load_existing_backfill_prompts` file reads strictly inside `<data_dir>/extracted/` (canonical path + symlink guards).
  - Hard-pinned Desktop updater release repo to `GBMilady/kiroku` with fail-closed `SHA256SUMS.txt` verification, free Sigstore SLSA build provenance attestations (`actions/attest@v4`) across all CLI archives, Desktop installers & `SHA256SUMS.txt`, and mandatory daemon stop before launching OS installers.

### Fixed
- **Daemon stdio IPC resilience & lock teardown (`daemon.rs`):** Raised stdio IPC read timeout to `120s`, kept the `kiroku mcp` shim alive instead of dropping connections when the shared daemon is busy, and fixed the `.daemon.lock` teardown race on daemon shutdown/restart.
- **Reflection overflow watermark guard (`storage.rs`, `setup.rs`, `reflection_overflow_tests.rs`):** Bounded `settled_before` in `pending_consolidation` to the last listed session so busy lineages with more settled sessions than `limit_sessions` never silently skip unshown sessions; added bounded hermetic overflow drain passes (`SLEEP_MAX_PASSES_PER_AGENT = 3`).
- **Unbounded raw search & constellation OOM guards (`chronicle_rpc.rs`):** Switched `chronicle/search` (`search_raw_index_rust`) from full-table Zstd decoding to contentless `raw_index_fts` `MATCH` prefiltering (`LIMIT 600`) + O(150) bounded top-K `BinaryHeap`; bounded `rpc_full_constellation` (`1500` episodes / `500` chapters).
- **Sleep startup-stall watchdog, Pass 2 isolation & macOS TCC resilience ([#52](https://github.com/GBMilady/kiroku/issues/52), [#53](https://github.com/GBMilady/kiroku/issues/53), `setup.rs`, `daemon.rs`, `scripts/install-local.sh`):**
  - Added a 180s startup-stall watchdog with 1× automatic retry for zero-byte sleep stalls, isolated Pass 2 workspaces for `grok`/`opencode` harnesses, and fixed silent overnight stalls on macOS caused by ad-hoc Mach-O CDHash changes invalidating TCC Removable Volumes / Desktop / Documents / Downloads grants (`kiroku daemon` startup TCC warm-up, `kiroku doctor` `macos_tcc` codesign diagnostics, and automatic `"Kiroku Local Dev"` / `com.kiroku.cli` signing in `scripts/install-local.sh`).
- **Sleep process-group reaping (`setup.rs`):** `terminate_child_gracefully` now sends `killpg(pgid, SIGKILL)` unconditionally after the grace window on Unix so spawned MCP/shell grandchildren never orphan when the parent exits on `SIGTERM`.
- **MCP installer `--budget` & vault snapshot staging (`setup.rs`, `backup.rs`):** Honored `budget_override` across all harnesses in `run_install_mcp_full` (previously ignored outside Hermes) and fixed vault snapshot staging edge cases.
- **Desktop & Frontend fixes (`desktop-data`, `frontend/`):**
  - Fixed unhandled `ReferenceError` crashes (`overviewLineages` in `mountWizardControls`, `runSyncMarkdownNow` in `⌘K`), duplicate hoisted `fnv1a` collapsing custom lineage colors to red (`fnv1a36`), global hotkeys firing behind `#boot-splash` & blocking modals, in-splash dropdown/toast `z-index` layering (`300`/`310` above `215`), and `FRESH` splash preview leaking local state/IPC.
  - Fixed 1st-click dropdown loss across live ticks (`configDraft` identity preservation + `mousedown` commit), `02 GRAPH` `← BACK` history restoring `GLOBAL` galaxy, `AGENT HANDOFF` watcher outside splash + `s.busy` wizard close guard, 4 Rust↔JS field mismatches (`!res.installed`, `config_error`, `h.algo`, `l.agent_id`), `[sleep].idle_mins = 0` validation parity, undefined `--red`/`--green` CSS tokens, `[core]` Settings dirty-badge tracking, `load_existing_backfill_prompts` legacy `backfill_digests/` path lookup, and Windows sidecar-to-CLI sync parity.

### Upgrade Notes (`v1.4.12` → `v1.5.0`)
- **Schema v4 → v5 (one-way for `<= v1.4.12`):** `kiroku verify` automatically writes a SHA-256-verified `v4-to-v5` pre-migration rollback snapshot before applying the idempotent Schema v5 migration. Existing `kiroku-chain-v2` digests are preserved byte-for-byte with zero reseals required. Downgrading to `v1.4.12` or older requires restoring the `v4-to-v5` snapshot.

---

## [1.4.13] — 2027-01-01

### Added
- **Deterministic pre-Turn-1 warm-boot hooks (`kiroku hook session-start`, [#59](https://github.com/GBMilady/kiroku/issues/59) / PR [#60](https://github.com/GBMilady/kiroku/pull/60), `main.rs`, `setup.rs`):**
  - Added `kiroku hook session-start [--harness agy|antigravity|claude|opencode|grok|pi|omp|codex|gemini|generic] [--agent-id <id>] [--budget <bytes>] [--format auto|agy-json|claude-json|grok-json|text]` unified with `post-compact` on one fail-closed lifecycle hook engine (`run_lifecycle_hook_with_stdin_state`).
  - Parses `model`, Antigravity camelCase `modelName`, `model_name`, `modelId`, nested `{providerID, id}` model objects, and `workspacePaths` from bounded 250 ms stdin JSON; strips thinking-effort suffixes before alias lookup; treats `"auto"`/`"default"`/`"unknown"` as unresolved; fails closed on multi-lineage ambiguity so no sibling's `self_core` ever leaks.
  - Emits strict Antigravity protojson (`injectSteps[].systemMessage`) for `agy-json`, Claude/Grok `hookSpecificOutput` (`<= 9,500` UTF-16 code units, with a nonce-fenced verbatim `SELF CORE` + `USER` voice-anchor fallback before dropping to a boot-first directive on rich stores), and plain text for plugin hosts.
- **Bundled zero-dep OpenCode v2 auto-boot plugin ([#61](https://github.com/GBMilady/kiroku/issues/61) / PR [#62](https://github.com/GBMilady/kiroku/pull/62), `plugins/opencode/kiroku/`, `main.rs`, `setup.rs`):**
  - Added bundled `@opencode/plugin` server plugin (`package.json`, `index.js`, `README.md`) embedded via `include_str!` and installed via `kiroku install-opencode-plugin [--config-dir <path>] [--budget <bytes>] [--apply]` (atomic `0600` `config.json` preserving user keys).
  - Hooks `ctx.session.hook("context")` and `ctx.session.hook("compaction")`, caches rendered Tier 1 payloads per `(sessionID, providerID/id)` (256-session bound) to keep system-prompt prefixes byte-identical for KV caches, uses an explicit `<!-- kiroku:opencode:injected -->` sentinel, skips sleep runs, and always fails open.
- **Grok Build `SubagentStart` warm-boot hook & TOML installer ([#63](https://github.com/GBMilady/kiroku/issues/63) / PR [#65](https://github.com/GBMilady/kiroku/pull/65), `setup.rs`):**
  - Recognized `--harness grok` / `grok-json` with stdin `hook_event_name` / `hookEventName` and `GROK_HOOK_EVENT` detection, and added idempotent TOML-validated `ensure_grok_subagent_start_hook` wired into `kiroku install-mcp --harness grok --apply` (documenting Grok Build's passive top-level `SessionStart` behavior transparently).
- **Bundled zero-dep Pi & Oh-My-Pi (OMP) auto-boot extension ([#64](https://github.com/GBMilady/kiroku/issues/64) / PR [#66](https://github.com/GBMilady/kiroku/pull/66), `plugins/pi/kiroku/`, `main.rs`, `setup.rs`):**
  - Added dual-runtime extension (`plugins/pi/kiroku/{package.json,index.js,README.md}`) mutating `event.systemPromptOptions.sections.kiroku` on upstream Pi v1.12+, appending to `event.systemPrompt: string[]` on OMP v19+ (skipping `reason === "revive"`), and supporting plain-string fallback—with KV-cache-safe per-session caching, `session_compact` refresh, fail-closed `--harness pi|omp` multi-model guards, and `kiroku install-pi-plugin [--target pi|omp|both] [--agent-dir <path>] [--budget <bytes>] [--apply]`.
- **Full `sync-harnesses`, `install-mcp` & `AGENTS.md`/`CLAUDE.md`/`GEMINI.md` protocol reconciliation (`setup.rs`, `skills/kiroku/SKILL.md`, `BOOTSTRAP.md`, `README.md`):**
  - Updated `canonical_protocol_block()` (`<!-- kiroku:protocol:begin -->`), `skills/kiroku/SKILL.md`, `BOOTSTRAP.md`, and `README.md` with hook-aware Turn-1 rules (skip redundant Stage 1 calls when `[KIROKU SESSION START]` is pre-injected; zero cold thinking when booting cold or post-compaction).
  - Wired `ensure_claude_session_start_hook` into `install-mcp --harness claude --apply` and `ensure_agy_session_start_hook` into `install-mcp --harness antigravity|gemini --apply`.
  - Extended `kiroku sync-harnesses --apply` (and `kiroku doctor`) to smoothly auto-install and refresh Claude `SessionStart[startup]`, Antigravity `hooks.json`, Grok `SubagentStart`, OpenCode v2 plugins, and Pi/OMP extensions alongside stock `SKILL.md`, Hermes plugins, and fenced protocol blocks—while strictly preserving locally customized files and other-store hooks.
- **Daemon RAM Diet (`[embedder] idle_unload_secs`, [#47](https://github.com/GBMilady/kiroku/issues/47), `config.rs`, `embedder.rs`, `daemon.rs`, `storage.rs`, `setup.rs`):**
  - Added `[embedder] idle_unload_secs = 300` (default; `KIROKU_EMBED_IDLE_UNLOAD_SECS`, `0` keeps ONNX resident), lazy ONNX loading on startup, disabled ONNX CPU memory arena, lowered `AUTO_INT8_VECTOR_THRESHOLD` (`50,000 → 15,000`), and added an idle memory diet reaper (`trim_idle_resources` + OS heap page release) cutting steady-state idle daemon RAM by **~86.7%**.
- **Wall-clock boot & reflection grounding ([#48](https://github.com/GBMilady/kiroku/issues/48), `brief.rs`, `storage.rs`):**
  - Added local wall-clock `now=` and caller `last_ep=` relative recency (`<1m ago`, `24m ago`, `3h12m ago`, `2d4h ago`, `none`) to `# KIROKU BOOT` and `kiroku_pending` payloads so agents wake up temporally grounded without extra tool calls.

### Fixed
- **Crash-safe SQLite WAL durability & integrity anchor fsync ([#49](https://github.com/GBMilady/kiroku/issues/49), `storage.rs`, `integrity.rs`):**
  - Enforced `PRAGMA synchronous = FULL` and `PRAGMA fullfsync = ON` on the WAL writer connection and explicit `File::sync_all()` on `.integrity_heads.json` before atomic rename, eliminating false-positive `anchor_chain_forked` anomalies after OS crashes or sudden power loss.
- **Daemon stdio IPC timeout resilience (`daemon.rs`):**
  - Raised Unix-socket stdio IPC read timeout (`60s → 120s`), write timeout (`10s → 15s`), server write timeout (`30s → 60s`), and version probe timeout (`3s → 5s`) so active MCP sessions never drop while the daemon is busy indexing or embedding.
- **macOS TCC volume/folder warm-up & stable code-signing ([#53](https://github.com/GBMilady/kiroku/issues/53), `daemon.rs`, `setup.rs`, `scripts/install-local.sh`):**
  - Added non-blocking macOS daemon startup TCC probes for configured `/Volumes/<vol>`, `~/Desktop`, `~/Documents`, and `~/Downloads` paths so macOS surfaces permission prompts while the user is awake instead of silently stalling overnight backups/sleep cycles.
  - Added `macos_tcc` ad-hoc/unsigned codesign diagnostics in `kiroku doctor`, automatic local re-signing (`KIROKU_CODESIGN_IDENTITY` or `"Kiroku Local Dev"`, `--identifier com.kiroku.cli`) during `kiroku upgrade`, and `scripts/install-local.sh` for signed atomic local installs.
- **Named Hermes profile lineage binding & extended built-in model families ([#57](https://github.com/GBMilady/kiroku/issues/57) / PR [#58](https://github.com/GBMilady/kiroku/pull/58), `extractor.rs`, `setup.rs`):**
  - Bound opted-in `[paths] hermes_profiles` (`profile_ns = Some(p)`) directly via `config.resolve_agent(Some(p))` so named Hermes profiles never bleed into other lineages when switching models and no longer need global catch-all aliases like `deepseek = "<profile>"` that hijack OpenCode/other harnesses.
  - Added built-in lineage inference for `titanium` (Gemini), `glm` (`glm`/`chatglm`/`zhipu`), `kimi` (`kimi`/`moonshot`), `mistral` (`mistral`/`devstral`/`codestral`/`mixtral`/`ministral`), `minimax`, `gemma`, `nemotron`, `cohere` (`cohere`/`command-r`/`command-a`), and `phi` (whole-token), plus expanded Hermes context-window inference (`glm-5`, `llama-4`, `gpt-6`, `moonshot`, `nemotron`, `devstral`, `codestral`).
- **Fixed `kiroku upgrade` daemon-stop argument order (`setup.rs`):**
  - Fixed swapped `stop_daemon_if_running(&config.socket_path, &config.data_dir)` arguments introduced in `v1.4.12` so `kiroku upgrade` cleanly stops any running daemon on `v1.4.13+`.

### Upgrade Notes (`v1.4.12` → `v1.4.13`)
- Drop-in binary upgrade within **Schema v4** — zero DB migration required. Because `v1.4.12`'s `kiroku upgrade` had the swapped daemon-stop argument bug fixed here, upgrade from `v1.4.12` via binary swap + `kiroku verify` + `kiroku sync-harnesses --apply` + `kiroku doctor` (which automatically wires the new warm-boot hooks, OpenCode/Pi/OMP plugins, stock `SKILL.md`, and hook-aware `AGENTS.md`/`CLAUDE.md`/`GEMINI.md` protocol blocks!).

---

## [1.4.12] — 2026-12-24

### Added
- **First-class `kiroku upgrade` CLI, tag-audited `UPGRADING.md` & zero-lapse release gate ([#43](https://github.com/GBMilady/kiroku/issues/43), `setup.rs`, `main.rs`, `brief.rs`, `e2e_release_gate.py`, workflows):**
  - Added `kiroku upgrade [--check] [--version <tag>] [--full] [--from-file <archive> --sha256 <hex>] [--install-dir <dir>] [--allow-downgrade] [--allow-unverified] [--no-restart]` with repo-pinned GitHub release download URLs, explicit 1-hop CDN redirect allowlisting (`objects.githubusercontent.com` / `release-assets.githubusercontent.com`), fail-closed `SHA256SUMS.txt` verification prior to extraction, zip-slip/tar-slip/symlink/size-cap archive guards, pre-swap `--version` smoke checks, `.restore.lock` EX + daemon stop + atomic OS-safe binary swap, post-swap child reconciliation (`verify --skip-raw`, `sync-harnesses --apply`, `doctor`), and cumulative multi-hop advisories (`UPGRADE_MILESTONES`) spanning `v1.0.0` through current.
  - Added canonical multi-hop [`UPGRADING.md`](UPGRADING.md) covering all 25 releases (`v1.0.0`–`v1.4.12`), 20+ patch leap checklists, platform swap rules, and rollback steps; updated `[UPDATE AVAILABLE]` boot notices to point directly to `kiroku upgrade` and `UPGRADING.md`.
  - Added mechanical zero-lapse release enforcement (`test_zero_lapse_release_hygiene_contract` + `scripts/e2e_release_gate.py --hygiene-only` wired unconditionally into `ci.yml` and `release.yml`, with `UPGRADING.md` bundled and synced by `release.yml` + `sync-release-docs.yml`).
- **Tier 1 Core Memory guardrails ([#42](https://github.com/GBMilady/kiroku/issues/42), `config.rs`, `storage.rs`, `mcp.rs`, `setup.rs`):**
  - Added optional `[core]` settings in `config.toml` (hot-read dynamically without daemon restart): `shared_writers = []` (empty = any lineage; non-empty steward allowlist restricts `scope="group"|"user"` `kiroku_core_update` while keeping `self_core`, `episodes`, `chapters`, and `facts` open to all lineages) and `confirm_major_rewrites = true`.
  - Added soft pause-and-confirm major-rewrite detection on `kiroku_core_update`: when an edit shrinks an existing section (`>= 160` chars) by `>50%` or retains `<35%` of existing terms without `confirm_rewrite=true`, Kiroku mutates nothing and returns `updated: false, confirmation_required: true`, echoing `current_content`, `current_version`, and `usual_maintainers` (from `core_memory_history`) so agents can merge cleanly or intentionally confirm.
  - Added optional `expected_version` optimistic concurrency guard on `kiroku_core_update` and surfaced `[core]` settings in `kiroku doctor`.
- **Future-timestamp rejection & backfill bulletproofing ([#41](https://github.com/GBMilady/kiroku/issues/41), `storage.rs`, `mcp.rs`, `setup.rs`, `SKILL.md`):**
  - Added timezone-safe `resolve_non_future_timestamp` (`+5m` NTP skew tolerance): rejects future `occurred_at` on `kiroku_record`, future `valid_from` on `kiroku_fact_set`, future `valid_to` on `retire=true`, and future `end_date` on `kiroku_consolidate`; clamps same-day date-only `YYYY-MM-DD` values (`<= max(today_local, today_utc)`) cleanly to `now_utc` instead of future noon UTC; keeps `kiroku_amend` timestamp-immutable.
  - Added explicit MCP JSON-schema descriptions and updated sleep/backfill prompts (`render_reflection_prompt`, `backfill-prepare`, `build_agy_sleep_agent_md`, `SKILL.md`) covering both live omission and historical backfill timestamps.
  - Added `database.future_dated_episodes` + `future_dated_episode_ids` hygiene warnings in `kiroku doctor`.

### Fixed
- **Multi-hop upgrade & Desktop CLI parity (`setup.rs`, `storage.rs`, `main.rs`):**
  - Added `#[command(visible_alias = "check-update")]` on `Commands::UpdateCheck` for Kiroku Desktop CLI parity and widened `sanitize_update_tag` for OS-scoped hotfix tags (`-win.1`, `-macos.1`, `-linux.1`).
  - Backfilled missing historical stock `SKILL.md` SHA-256 digests (`v1.0.0`–`v1.0.2`, `v1.4.9`–`v1.4.11`) into `KNOWN_STOCK_SKILL_SHA256S` so `sync-harnesses` never misclassifies unmodified older skills as customized.
  - Added pending-migration warning in `kiroku doctor` (`0 < schema_version < CURRENT_SCHEMA_VERSION`), empty/desynced contentless `raw_index_fts` self-heal check (`raw_index_fts_docsize` vs `raw_index`), and unconditional idempotent `idx_episodes_author_created` creation.

### Upgrade Notes (`v1.4.11` → `v1.4.12`)
- Drop-in binary upgrade within **Schema v4** — zero DB migration required. Run `kiroku upgrade` (or swap binary + `kiroku verify` + `kiroku sync-harnesses --apply` + `kiroku doctor`).

---

## [1.4.11] — 2026-12-24

### Added
- **SQLite Schema v4 (`v4_compact_storage_and_contentless_raw_fts`) — Major Storage & Scaling Pass ([#34](https://github.com/GBMilady/kiroku/issues/34)–[#39](https://github.com/GBMilady/kiroku/issues/39)):**
  - **On-disk compact vector storage & incremental `vec_cache` slab append ([#35](https://github.com/GBMilady/kiroku/issues/35), `config.rs`, `embedder.rs`, `storage.rs`, `main.rs`):**
    - Added `[embedder] storage_quant` (`"auto"` default: symmetric `i8` [`"K8"`] for `raw_index` [3.97× smaller] and IEEE-754 `f16` [`"KH"`] for `episodes`/`chapters`/`facts` [2× smaller, lossless top-10 recall]; also `"i8"`, `"f16"`, `"f32"`), transparently readable alongside legacy `f32` blobs with zero-math `i8` slab memcpy loading.
    - Added `kiroku embed-missing --repack [--vacuum]` for CAS-guarded, 1,000-row streaming in-place vector repacking without re-running ONNX inference.
    - Added `idx_embeddings_type_model_updated` and monotonic `embeddings.rowid`-keyed `try_fetch_scope_slab_delta` for O(delta) incremental `vec_cache` appends immune to 1-second UTC clock collisions, plus release-mode non-finite `K8`/`f16` hardening and exact `f16` subnormal rounding (`unb < -25`).
  - **Contentless-delete `raw_index_fts`, transparent Zstd `raw_index.content` & `kiroku compact` ([#36](https://github.com/GBMilady/kiroku/issues/36), `integrity.rs`, `storage.rs`, `backup.rs`, `main.rs`):**
    - Upgraded `raw_index_fts` to `content='', contentless_delete=1` under Schema v4's `.restore.lock` + daemon-stop + verified `v3-to-v4` pre-migration backup safety gates, eliminating the redundant `raw_index_fts_content` shadow table.
    - Added transparent Zstd level-3 compression for `raw_index.content` (`>= 128 B` and `<= 32 MiB`) with a 32 MiB decompression safety cap, preserving exact plaintext UTF-8 HMAC/SHA-256 chain parity and mapping corrupted Zstd blobs to scoped `raw_index_tampered` anomalies without aborting cross-lineage verifies.
    - Added `kiroku compact [--no-vacuum]` (repacks vectors, Zstd-compresses legacy raw turns with `content_sha256` CAS guards, runs FTS5 `optimize` + `VACUUM`, and immediately resynchronizes contentless `raw_index_fts` after `VACUUM` so implicit `rowid` renumbering across `DELETE` gaps can never desync FTS5 joins). Reduces a live ~320 MiB store to ~125 MiB (`2.56×` smaller) with zero integrity anomalies.
  - **Embedder config-drift detection, daemon rotation & CLI model parity ([#34](https://github.com/GBMilady/kiroku/issues/34), `config.rs`, `embedder.rs`, `daemon.rs`, `storage.rs`, `setup.rs`, `main.rs`):**
    - Added `kv_meta` storing the 8-field `embedder_vector_fingerprint` (auto-stamped on fresh writes when consistent; compares live `embeddings.(model, dims)` on unseeded legacy DBs so real drift is never laundered).
    - Added `.daemon_embedder_sig` + `[embedder]` hash in `binary_build_signature_for_config`, live on-disk `config.toml` comparison in `kiroku_boot` / `kiroku doctor` (`EMBEDDER DRIFT` nudges), full 16-var `KIROKU_EMBED*` env scrubbing on daemon spawn when `config.toml` exists, custom `<data_dir>/models/<slug>/` BYO ONNX discovery & fingerprinting, `kiroku init --download-only`, and `kiroku models list | uninstall`.
  - **Configurable tiered full-vs-slim backups & Zstd archives ([#37](https://github.com/GBMilady/kiroku/issues/37), `config.rs`, `backup.rs`):**
    - Added `[backup] keep_full_snapshots` (default `2`, `0` = slim-only, `-1` = keep full everywhere) and `compression = "gzip" | "zstd"`. Older retained snapshots lazily convert full → SHA-256-verified slim on the fly with atomic `manifest.json` updates, and `kiroku restore` transparently verifies & restores `.zst`/`.gz` snapshots across regular dirs, vault roots, `snapshots/`, and direct file paths (including 0-episode multi-scope slim DBs).
  - **3-gate delayed post-migration cleanup & `kiroku gc` ([#38](https://github.com/GBMilady/kiroku/issues/38), `config.rs`, `backup.rs`, `setup.rs`, `main.rs`):**
    - Added `[backup] pre_migration_retention_days` (default `3`, `0` = never auto-prune), `storage_hygiene` in `kiroku doctor` (lazy verification keeping `doctor` fast and read-only), and `kiroku gc [--apply] [--include-extracted]`. Enforces 3 safety gates (grace age, lazy live `verify_integrity` clean, and newest-first SHA-256-verified newer regular backup) plus symlink, live-lock, and live-PID guards.
  - **Bounded offsite Git vault history ([#39](https://github.com/GBMilady/kiroku/issues/39), `config.rs`, `backup.rs`, `main.rs`):**
    - Added `[backup] vault_keep_commits` (default `3`, `0` = unlimited append-only history), fixed `snapshots/` staging in `sync_offsite_vault`, honored `[backup] compression` for vault slim DBs & replays, serialized vault syncs via `.kiroku-vault.lock` + atomic archive writes, and added conflict-free `git commit-tree` + CAS `update-ref` + `--force-with-lease` push + post-push `git gc --prune=now` so `.git/objects/pack` stays bounded without downgrading binary DB snapshots.

---

## [1.4.10] — 2026-12-24

### Added
- **Cross-platform configurable ONNX Hardware Execution Providers ([#33](https://github.com/GBMilady/kiroku/issues/33), `Cargo.toml`, `config.rs`, `embedder.rs`, `setup.rs`, `main.rs`):**
  - Enabled all zero-link-dep dynamic `ort` execution providers under `load-dynamic`: `cpu` (default), `auto`, `coreml` / `coreml-gpu` / `coreml-ane` (macOS Apple GPU & Neural Engine), `cuda` / `tensorrt` (Linux & Windows NVIDIA), `rocm` / `migraphx` (Linux AMD), `directml` / `directml-npu` (Windows DirectX 12 GPU & Copilot+ NPU), `openvino` (Linux & Windows Intel CPU/Arc/Core Ultra NPU), `qnn` (Windows & Linux Qualcomm Snapdragon Hexagon NPU), `onednn`, `acl`, `xnnpack`, and `webgpu`.
  - Added `[embedder] execution_provider` (`KIROKU_EMBED_EP` / `KIROKU_EMBED_DEVICE`) and `device_id` (`KIROKU_EMBED_DEVICE_ID`), CLI flags `kiroku init --embed-ep <provider> --embed-device-id <n>`, transparent macOS CoreML V2→V1 (`OrtSessionOptionsAppendExecutionProvider_CoreML`) compatibility for bundled ORT 1.20.x, fail-safe automatic fallback to `CPUExecutionProvider` with clear logging when a provider is absent or incompatible with a quantized graph, and live `GetAvailableProviders()` probing.
  - Kept `cpu` as the default (and macOS `auto` resolution) after empirical M3 Pro benchmarking showed CoreML EP is ~8× slower than CPU on Kiroku's built-in dynamic-shape INT8 BERT models (`24.4s` vs `2.88s` for 64 episodes), while keeping `coreml` / `coreml-gpu` / `coreml-ane` explicitly selectable for FP16/FP32 models.
  - Surfaced a canonical OS-filtered `execution_providers` catalog (`hardware_detected`, `compiled_in_ort`, `selectable`, `accelerator_kind`, `install_hint`) in both `kiroku init --recommend` (`run_hardware_probe`) and `kiroku doctor` for Kiroku Desktop / Chronicle UI integration.

### Improved
- **Bulk ONNX embedding throughput in `backfill-prepare --embed` & `index_raw_turns` ([#32](https://github.com/GBMilady/kiroku/issues/32), `setup.rs`, `storage.rs`):**
  - Applied `apply_bulk_embed_tuning` in `run_backfill_prepare` when `--embed` is set (matching `extract` and `import` multi-session P-core parallelism).
  - Raised `index_raw_turns`'s internal `embed_missing` batch size from `8` to `64` so `OnnxEmbedder::embed_raw_window`'s token-length sorting and multi-session work-stealing operate on full windows with 8× fewer SQLite commits.

---

## [1.4.9] — 2026-12-24

### Fixed
- **Sleep runner `auth_error` detection & dead-PID stuck `"running"` recovery ([#27](https://github.com/GBMilady/kiroku/issues/27), `setup.rs`):**
  - Expanded `is_sleep_error_line` and `classify_sleep_failure_status` to classify Claude Code's subscription/past-due billing message (`"can't use your Claude subscription"`, `"plan has ended"`, `"payment is past due"`, `"/settings/billing"`, `"pay or renew"`) as `"auth_error"` instead of `"nonzero_exit"`.
  - Added `read_sleep_state_checked` with OS PID liveness verification (`kill(pid, 0)` on Unix): dead-PID `"running"` states are annotated as `"interrupted_dead_pid"` (`stale_running_dead_pid: true`), trigger immediate recovery in `sleep_interval_elapsed`, and surface concrete `kiroku doctor` warnings alongside any failing sleep lineages (`auth_error`, `nonzero_exit`, `timeout`, `spawn_error`, `sandbox_error`).
- **Built-in `helium` & `carbon` Gemini lineages ([#28](https://github.com/GBMilady/kiroku/issues/28), `extractor.rs`, `skills/kiroku/SKILL.md`):**
  - Added `helium` and `carbon` to `infer_agent_from_model` before generic `"gemini"` so `gemini-helium-high` / `gemini-carbon-*` transcripts attribute directly to their own lineages instead of falling through to `[aliases] gemini = "neon"`.
- **T3 Code thread-title poisoning (`"Configure T3 code interaction mode"`) ([#29](https://github.com/GBMilady/kiroku/issues/29), `extractor.rs`):**
  - Added `t3_native_title_map` (reading `orchestration_v2_projection_threads` + `orchestration_v2_projection_provider_threads` read-only) and `is_boilerplate_thread_title` so T3-hosted native Antigravity (and other provider) sessions inherit T3's clean real thread titles instead of Antigravity's boilerplate auto-titles, with cleaned `<user_request>` fallback title synthesis when no T3 title exists.
- **Strict `< 10 KiB` inline MCP ceiling for `kiroku_pending(action="list")` & compact user profile read ([#30](https://github.com/GBMilady/kiroku/issues/30), `mcp.rs`):**
  - Replaced single-shot `active_facts_by_subject` removal with a deterministic progressive shrink loop (`fit_pending_payload_inline`, targeting `<= 9_000 B`) across `active_facts_by_subject`, `unconsolidated_episodes`, `stale_facts`, session snippets, and `pending_sessions` while always preserving exact counts.
  - Added optional `include_facts: false` to `kiroku_read(item_type="user", item_id="profile")` for compact `< 10 KiB` profile reads.
- **Validated `causal_links` targets & orphaned `embeddings` pruning ([#31](https://github.com/GBMilady/kiroku/issues/31), `storage.rs`, `setup.rs`):**
  - Hardened `resolve_any_link_id_conn` to support prefixed short handles (`ep-<hex>`, `ch-<hex>`), scope exact episode lookups by visibility (`invariant.fail_closed_lineage_privacy`), and drop unresolved/invisible targets instead of persisting dangling edges.
  - Added `prune_orphan_embeddings_conn` / `prune_orphan_embeddings` (wired automatically into `embed_missing_report_bounded`) and surfaced `orphan_embeddings` + `dangling_causal_links` in `kiroku doctor`.

---

## [1.4.8] — 2026-12-23

### Fixed
- **Audit hardening across deduplication, async embeddings, sleep diagnostics, hot-reload & stdio MCP bridge (Opus + SubQ Savant adversarial audit sweep):**
  - **120s exact-match dedup & `idempotency_key` isolation (`storage.rs`):** Exact-match deduplication on `kiroku_record` now compares all persisted metadata fields (`pinned`, `reconstructed`, `mood`, `thread_id`, `tags`, `people`, `projects`, and resolved `caused_by`/`linked_to` link sets) so corrected re-records within 120s are never silently collapsed. Added `idx_episodes_author_created`, isolated `record_idempotency` lookups by `visibility`, pruned idempotency rows older than 7 days, and normalized unconsolidated-episode visibility filtering (`lower(trim(e.visibility)) = 'group'`).
  - **Restore `fact_set` `possible_duplicates` hints on the shared daemon (`storage.rs`):** Kept `fact_set` embeddings synchronous even when the daemon async embed worker is active so write-time vector collision advisories remain available over MCP.
  - **Async embed race elimination, channel-full fallback & crash self-healing (`storage.rs`, `daemon.rs`):** `start_async_embed_worker` now queues `(item_type, item_id)` only, re-reads live DB state under lock before and after embedding, and verifies a SHA-256 content digest before committing—preventing stale or pre-redaction vectors from overwriting concurrent `kiroku_amend` updates (including `private -> group` promotions). Added synchronous fallback when the async channel is full, 2s graceful shutdown drain (`wait_async_embeds_idle`), and widened `run_watcher_tick` catch-up to `["episodes", "chapters", "facts", "raw_index"]`.
  - **Secret-redaction & auth-classification precision in `.sleep_state.json` (`setup.rs`):** Hardened `sanitize_sleep_error_excerpt` to also redact JSON-quoted secret keys, `Authorization: Basic` headers, URL `user:pass@` credentials, standalone JWTs, `xai-`, `ya29.`, AWS `AKIA`/`ASIA`, and Slack `xox[baprs]-` tokens. Restricted `classify_sleep_failure_status` to error-like lines with specific auth/billing/HTTP-401/402 signals so incidental transcript prose mentioning OAuth/billing/credentials never false-triggers `auth_error`.
  - **MCP stdio bridge resilience (`daemon.rs`):** Added a 10s reconnect-failure circuit breaker (preventing multi-minute per-call hangs when the daemon cannot start), emitted JSON-RPC `-32000` errors on malformed daemon replies instead of hanging, and allowed safe retry of `kiroku_record` calls carrying a caller-supplied `idempotency_key`.
  - **Per-agent sleep timeout, ORT bundle self-heal, config hot-reload & Hermes root-window edge cases (`config.rs`, `setup.rs`, `daemon.rs`, `extractor.rs`):** Clamped `effective_timeout_secs` to `[30s, 86_400s]`, wired per-agent `timeout_secs` into the Docker/helper sleep command generator, fell back to verified ORT download if a bundled dylib fails SHA-256 verification, guarded `reload_from_disk` against transient missing `config.toml` or mid-flight `[integrity]` key changes with deduplicated stderr warnings, swept stale (>24h) `.sleep_sandbox` temp entries, and checked out-of-window Hermes compression roots for opening sleep prompts.

---

## [1.4.7] — 2026-12-23

### Fixed
- **Private episodes permanently inflating `unconsolidated_episodes` & `[REFLECTION DUE]` ([#23](https://github.com/GBMilady/kiroku/issues/23), `storage.rs`):**
  - Added `AND e.visibility = 'group'` to all three unconsolidated-episode SQL queries (boot reflection cue + `kiroku_pending` count & list) so `visibility="private"` episodes—which `kiroku_consolidate` forbids from joining shared chapters—never keep `[REFLECTION DUE]` permanently lit while remaining visible to their author in `timeline` and `search`.
- **Daemon write-latency socket timeout duplicates & stdio MCP bridge exit-1 crashes ([#24](https://github.com/GBMilady/kiroku/issues/24), `storage.rs`, `mcp.rs`, `daemon.rs`):**
  - Decoupled live ONNX/HTTP embedding off the hot daemon write/socket path via a dedicated non-blocking background worker (`start_async_embed_worker`), committing SQLite + FTS5 + integrity immediately before computing vectors asynchronously (while preserving synchronous embedding on standalone CLI/in-process calls).
  - Added optional `idempotency_key` (`record_idempotency` table, zero schema-version bump) and a 120s exact-match deduplication guard on `kiroku_record` so post-timeout retries resolve cleanly to the existing episode instead of creating duplicates.
  - Eliminated fatal `?` error propagation in the Unix `kiroku mcp` stdio bridge loop and raised the daemon client read timeout to `60s`, emitting clean JSON-RPC `-32000` errors and auto-reconnecting on subsequent requests instead of terminating with exit code `1`.

### Added
- **Daemon `config.toml` hot-reload, per-agent sleep `timeout_secs` & bounded-batch consolidation ([#25](https://github.com/GBMilady/kiroku/issues/25), `config.rs`, `daemon.rs`, `setup.rs`, `storage.rs`):**
  - Daemon `[sleep]` and `[backup]` loops now hot-reload `<data_dir>/config.toml` on every scheduler tick (retaining last-known-good config with a stderr warning if a file is mid-edit / malformed TOML).
  - Added optional `timeout_secs = <u64>` per `[[sleep.agents]]` entry (falling back to `[sleep].timeout_secs`) so local-weight lineages can run with longer budgets without loosening cloud timeouts.
  - Added a bounded-batch consolidation prompt cue in `render_reflection_prompt` when `unconsolidated_episodes_count >= 15`.
- **Sanitized `error_excerpt` & typed `auth_error` status in `.sleep_state.json` ([#26](https://github.com/GBMilady/kiroku/issues/26), `setup.rs`):**
  - Captures a secret/token-redacted, ANSI-stripped `error_excerpt` (≤ 240 chars) from failed sleep harness logs and classifies credential/OAuth/billing failures as `"status": "auth_error"` instead of opaque `"nonzero_exit"` for `kiroku doctor` and Chronicle UI.

---

## [1.4.6] — 2026-12-22

### Fixed
- **Sleep sandboxes & child harnesses failing with `sandbox_error (ENOENT)` on ephemeral/deleted `TMPDIR` ([#21](https://github.com/GBMilady/kiroku/issues/21), `setup.rs`, `daemon.rs`, `backup.rs`):**
  - Routed hermetic `agy`, `opencode`, and `pi` sleep sandboxes directly into persistent `<data_dir>/.sleep_sandbox` (`0700`, with verified `/tmp` fallback), and kept `grok`'s `leader.sock` tempdir on a short verified path (`< 104`-byte `AF_UNIX` limit) while adding resilient temp-dir fallbacks for ORT download & git-vault staging.
  - Added `sanitize_child_tmpdir` on both detached daemon auto-spawns (`daemon.rs`) and every sleep child invocation (`spawn_with_timeout` in `setup.rs`) so deleted or ephemeral harness `TMPDIR` values (such as Antigravity's per-turn `antigravity-tmp/...`) are replaced with a verified existing temp directory.
- **Hermes unattended `kiroku sleep` rejected by Hermes Gateway with `Gateway does not support source 'kiroku_sleep'` ([#22](https://github.com/GBMilady/kiroku/issues/22), `setup.rs`, `extractor.rs`, `BOOTSTRAP.md`):**
  - Stopped passing unsupported `--source kiroku_sleep` to `hermes chat --oneshot` so Hermes Gateway accepts unattended sleep runs cleanly under its declared `oneshot`/`cli` sources.
  - Hardened `extract_hermes_db` (`extract_hermes_transcripts`) to exclude Hermes sleep sessions (Pass 1, Pass 2, and compressed continuation chains) directly via opening sleep-prompt header detection — while keeping backwards-compatible `source = "kiroku_sleep"` exclusion and never dropping ordinary conversations that quote sleep headers on turn 2+.

---

## [1.4.5] — 2026-12-22

### Fixed
- **macOS `-full` offline bundles shipping `.dSYM` debug companion file as `libonnxruntime.dylib` ([#20](https://github.com/GBMilady/kiroku/issues/20), reported by Ada / `@bloated-toad`, `release.yml`, `setup.rs`):**
  - Added `-not -path '*.dSYM/*'` to the Unix packaging `find` in `.github/workflows/release.yml` so macOS `-full` tarballs always select the real `lib/libonnxruntime.1.20.1.dylib` rather than `libonnxruntime.1.20.1.dylib.dSYM/Contents/Resources/DWARF/libonnxruntime.1.20.1.dylib`.
  - Added mandatory pre-packaging SHA-256 verification of `libonnxruntime.*` / `onnxruntime.dll` against the exact pinned hashes from `embedder.rs` across all 5 release targets (`osx-arm64`, `osx-x86_64`, `linux-x64`, `linux-aarch64`, `win-x64`) in `.github/workflows/release.yml`.
  - Hardened `kiroku init` (`install_bundled_ort_library` & `extract_ort_from_tgz` in `setup.rs`): skips `.dSYM` entries during tarball extraction, verifies bundled ONNX Runtime libraries against their pinned SHA-256 before copying, and **automatically self-heals** existing corrupted `<data_dir>/lib/libonnxruntime.*` files on re-running `kiroku init` (from either a fixed `-full` bundle or a light binary download).
- **Windows CLI stack size & harness-sync path normalization (`main.rs`, `setup.rs`):**
  - Spawned `run_cli()` on an `8 MiB` thread on Windows (matching macOS/Linux's default main stack instead of Windows's `1 MiB` default) so unoptimized debug builds never stack-overflow on deep CLI subcommands.
  - Normalized `stock_skill_hashes` and `stock_plugin_hashes` path lookup keys across `/` and `\` separators on Windows, and cleared 2 Windows-only unused-variable compiler warnings.

---

## [1.4.4] — 2026-12-22

### Security & Privacy Hardening (3-Round Adversarial Audit Remediation)
- **Private Episode Promotion, ID & Cross-Lineage Isolation (`models.rs`, `integrity.rs`, `storage.rs`, `mcp.rs`):**
  - **Opaque private episode IDs:** Newly recorded `visibility="private"` episodes now use `ep-<date>-<author>-private-<hex>` instead of embedding a title slug, so even after scrubbing and one-way promotion to `visibility="group"`, no words from the original private title appear in the ID. *(Note: private episodes created before v1.4.4 retain their original slugged IDs; if you plan to promote a pre-v1.4.4 private episode whose ID contains sensitive words from its original title, record a fresh group episode instead of promoting the legacy row in place.)*
  - **Pre-promotion `amendment_history` redaction (including legacy v1.4.3 promotions):** `private -> group` promotion now persists and cryptographically seals `promoted_from_private_amend_id`; sibling `kiroku_read("episode", ...)` filters out `id <= promo_id` and sets `pre_promotion_history_redacted: true` (while authors retain full history). Pre-v1.4.4 promotions with `promoted_from_private_amend_id IS NULL` derive the exact cutoff from `integrity_ledger` snapshots, and `kiroku verify --reseal --force-rebuild-chain` persists those cutoffs into `episodes` before rebuilding the ledger so keyed-HMAC upgrades never lose redaction.
  - **Exhaustive cross-lineage link & fact redaction + zero-oracle errors:** Filtered `linked_facts` in `kiroku_read("episode", ...)` by `(scope = 'group' OR scope = caller)`, redacted private episode IDs across `boot`, `timeline`, `search`, `read_item` (episodes, chapters + `include_source_episodes`, facts, user profile), `challenge_discreet`, chapter amendments, and unchanged fact replies, and unified error messages across `fact_set`, `consolidate_chapter`, and `amend_item` so siblings cannot probe whether another lineage's private episode ID exists.
  - **Strict MCP input type validation:** `kiroku_record` and `kiroku_amend` now strictly reject mistyped fields (e.g. non-string `visibility`/`title`/`body`/`reason`, non-boolean `discreet`/`pinned`/`archive`, non-string-array `tags`/`caused_by`/`linked_to`) instead of silently dropping them (preventing accidental publication of un-scrubbed private text on promotion).
- **Epistemic Integrity & Discreet Veil Hardening (`integrity.rs`, `storage.rs`, `models.rs`, `mcp.rs`):**
  - Added dedicated `discreet_reason` column (sealed in `digest_episode_full`, surviving unrelated subsequent amendments; pre-v1.4.4 rows derive only the exact `discreet: 0 -> 1` amendment from the ledger), sealed `discreet_challenge` whenever *either* `discreet_challenged_by` or `discreet_challenge_reason` is set, strictly type-checked optional snapshot JSON fields in `digest_from_snapshot`, preserved challenges across `discreet` off→on toggles while rejecting a 2nd challenger, and surfaced discreet veil/metadata in compact JSON `kiroku_boot` and `kiroku_timeline`.
  - Fixed concurrent first-open schema migration race in `ensure_episode_privacy_columns` (`TransactionBehavior::Immediate` + idempotent duplicate-column guard).
  - *(Upgrade note: v1.4.4 is 100% backward-compatible when verifying existing v1.4.2/v1.4.3 stores, but sealing `discreet_reason` and `promoted_from_private_amend_id` makes the upgrade one-way for rows veiled or promoted on v1.4.4+ — older binaries will report a digest mismatch on those newly sealed rows.)*
- **Post-Compaction Hook & Harness Sync Hardening (`setup.rs`, `main.rs`, `.github/workflows/ci.yml`):**
  - **Claude Code 10K UTF-16 hook ceiling:** `kiroku hook post-compact --harness claude` now caps serialized JSON output strictly `<= 9,500` UTF-16 code units (falling back cleanly to a `POST-COMPACTION KIROKU RE-BOOT REQUIRED` directive naming the resolved lineage so Claude Code never truncates the JSON wrapper).
  - **Incremental open-pipe stdin reader & lineage safety:** `hook post-compact` reads non-TTY stdin incrementally within 250 ms, resolving immediately when a complete JSON payload arrives even if the pipe stays open, and emitting a safe re-boot directive on timeout or unparseable/truncated stdin instead of guessing a registered lineage. Honors exact full-model `[aliases]` before family heuristics, walks `cwd` ancestors for `[workspace_aliases]` without overriding explicit `--agent-id`, refuses to fall back to `default_agent_id` when zero or multiple Claude lineages exist, and refuses to auto-create a missing DB.
  - **Symlink-, mode-, and customization-safe harness sync:** `atomic_write_preserving_mode` now resolves symlinks via `canonicalize` and preserves Unix file modes (`0600`) across `ensure_json_permission_allow`, `ensure_claude_post_compact_hook`, and `upsert_hermes_mcp_server_yaml`; `upsert_fenced_protocol_block` enforces strict single whole-line begin/end markers; `sync-harnesses` preserves custom/other-store Claude compact hooks (across all `SessionStart` matchers) and locally edited Hermes plugin files via `stock_plugin_hashes` + `KNOWN_STOCK_PLUGIN_SHA256S`; `upsert_hermes_mcp_server_yaml` refuses unsafe YAML shapes (quoted keys, flow mappings, merge keys, tabs, duplicate `mcp_servers:`); CI `paths-ignore` now excludes `!skills/**` and `!plugins/**` from `**.md` skipping.
- **Native Hermes `MemoryProvider` Plugin Hardening (`plugins/hermes/kiroku/client.py`, `__init__.py`):**
  - Resolved `.daemon_socket` first (with `.socket_path` fallback), respawned on stale-socket `connect()` errors only, and eliminated retries after `sendall()` / `recv()` timeouts to prevent duplicate writes.
  - Bypassed ambient `HTTP(S)_PROXY` via `ProxyHandler({})` and refused non-loopback cleartext `http://` unless `KIROKU_ALLOW_INSECURE_HTTP=1` is explicitly set.
  - Veiled unchallenged sibling `discreet` episodes during `prefetch()` with whitespace-collapsed, 120-char-clipped `discreet_reason` (preventing prompt-line injection or bloat) and canonical `perspective == "self"` / slugged author matching, skipped spurious post-compaction banners on `/new` (`reset=True`), reported cached vs live boot honestly when the daemon is unreachable, and aligned `_FALLBACK_TOOL_SCHEMAS` (`start_date`/`end_date`, `archive`/`challenge_discreet`, `day`/`week`/`era`/`arc`).

---

## [1.4.3] — 2026-12-21

### Added
- **First-class Post-Compaction Auto-Re-Boot (`kiroku hook post-compact`, `kiroku boot --post-compact`, Claude `SessionStart[compact]` hook, Hermes plugin re-anchor, `setup.rs`, `main.rs`, `plugins/hermes/kiroku/__init__.py`):**
  - Adds `kiroku hook post-compact [--harness claude|...] [--agent-id <id>] [--budget <bytes>] [--format auto|claude-json|text]` (and `kiroku boot --post-compact`) to re-inject live, inline-safe Tier 1 `kiroku_boot` memory automatically after context compaction—inferring the active lineage from hook stdin JSON `model` when available and safely falling back to a mandatory re-boot directive if a multi-model harness is ambiguous so the wrong sibling's `self_core` is never injected.
  - `kiroku install-mcp --harness claude --apply` and `kiroku sync-harnesses --apply` automatically wire (and keep up to date) Claude Code's native `hooks.SessionStart` (`matcher: "compact"`) entry in `~/.claude/settings.json` while preserving all existing user hooks.
  - Upgrades the native Hermes `MemoryProvider` plugin (`plugins/hermes/kiroku/__init__.py`) to refresh Tier 1 `kiroku_boot` on `on_session_switch` and `on_pre_compress`, injecting a one-shot post-compaction re-anchor on the very next `prefetch()` turn.
  - Upgrades `skills/kiroku/SKILL.md`, `BOOTSTRAP.md`, and `canonical_protocol_block()` from *"Turn 1 Boot"* to **"Turn 1 & Post-Compaction Boot (CRITICAL)"** across every harness (explicitly triggering on `<CONTEXT_SUMMARY>` / compaction).
- **Automatic harness synchronization (`kiroku sync-harnesses`, `setup.rs`, `main.rs`, `daemon.rs`, `config.rs`, `Dockerfile`):**
  - Embeds canonical `skills/kiroku/SKILL.md` and a compact fenced protocol block (`<!-- kiroku:protocol:begin --> ... <!-- kiroku:protocol:end -->`) directly into the single `kiroku` binary alongside the Hermes `MemoryProvider` plugin.
  - Adds `kiroku sync-harnesses [--apply] [--force] [--init-markers]` to keep installed stock `SKILL.md` copies, Hermes `MemoryProvider` plugins (never touching `kiroku/config.json`), and fenced protocol blocks in `CLAUDE.md` / `AGENTS.md` / `GEMINI.md` automatically up to date across upgrades.
  - Tracks installed stock `SKILL.md` SHA-256 hashes (plus historical release hashes) in `<data_dir>/.harness_sync_state.json` so locally customized or self-modified skills (e.g. Hermes Agent self-learning edits) and unmanaged rule files are **strictly preserved** unless `--force` / `--init-markers` is passed.
  - Wired into `kiroku daemon` startup (`[updates] auto_sync_harnesses = true` by default), `kiroku doctor` (`harness_sync` report), and a self-clearing `[HARNESS SYNC: ...]` boot nudge.
- **One-way `visibility="group"` promotion, `discreet` CREW veil, and cross-lineage `challenge_discreet` callout (`models.rs`, `integrity.rs`, `storage.rs`, `brief.rs`, `mcp.rs`):**
  - `kiroku_amend(item_type="episode", ..., visibility="group")` promotes a `"private"` episode one-way to `"group"` (updating DB, `amendment_history`, `integrity_ledger`, vector cache, and Markdown mirror); attempting to retract an already-`"group"` episode back to `"private"` cleanly refuses and suggests `discreet=true`.
  - `kiroku_amend(item_type="episode", ..., discreet=true|false, reason="...")` flags an already-`"group"` episode that the author wishes had been recorded private: keeps `kiroku-chain-v2` 100% zero-reseal compatible for legacy rows, cryptographically seals `discreet=1`, veils the title/narrative in siblings' `## CREW` cold-boot cards behind `[discreet — author wished this had been private: "<reason>"]`, and attaches a polite `discretion_note` on `kiroku_read` / `kiroku_search`.
  - Cross-lineage honesty counterweight: any sibling lineage inspecting a `discreet=true` episode whose stated reason is false or misleading may call `kiroku_amend(item_type="episode", ..., agent_id="<you>", challenge_discreet="<callout>")` (strictly read-only on author text — cannot alter title/body/tags/archive) to lift the `## CREW` veil and stamp `[DISCREET CHALLENGED by <you>: "<callout>"]`, cryptographically sealed in `amendment_history` + `integrity_ledger`.

### Fixed
- **macOS `ureq 2.12.1` `EINVAL` panic on fast-closing HTTP peers (`http_mcp.rs`):**
  - Guarded `check_http_health`, `check_http_health_authenticated`, and `forward_jsonrpc_over_http` with `catch_unwind` against upstream `ureq`'s `LimitedRead::return_to_pool()` calling `set_read_timeout(None)` on an already-closed peer socket on macOS (`EINVAL`), converting the panic into a clean error/false return.

---

## [1.4.2] — 2026-12-21

### Added
- **Native Hermes Agent `MemoryProvider` plugin & one-command installer (`plugins/hermes/kiroku/`, `setup.rs`, `main.rs`, `Dockerfile`):**
  - Ships a zero-dependency (100% Python stdlib) Hermes `MemoryProvider` plugin embedded directly in the `kiroku` binary (`plugin.yaml`, `config_schema.py`, `client.py`, `__init__.py`, `README.md`) so **Kiroku (記録)** appears natively in Hermes Desktop's **Agents → \<profile\> → Memory & Context → Memory provider** dropdown alongside Built-in and Hindsight.
  - Speaks Kiroku's local Unix-socket daemon protocol (`DaemonEnvelope` over `AF_UNIX`, sub-10ms round-trips sharing Kiroku's warm ONNX + vector slab, auto-spawning the daemon if needed) with mutually authenticated `KirokuHMAC-SHA256` Streamable HTTP and stdio fallbacks.
  - Provides automatic Tier 1 `kiroku_boot` injection in `system_prompt_block()`, background per-turn hybrid FTS5+ONNX `prefetch()` with `RecallStatus("Kiroku", count, "📓")`, all 11 Kiroku tools natively exposed (`handle_tool_call`), and full compliance with Hermes's `#140058` multi-profile multiplexing contract.
  - Adds `kiroku install-hermes-plugin [--profile <name> | --all-profiles] [--agent-id <id>] [--budget <bytes>] --apply` with Kiroku's split-use multi-profile safety guard, installing `<profile>/plugins/kiroku/` and seeding `0600` `<profile>/kiroku/config.json` without overriding `memory.provider` in `config.yaml` until selected.

### Fixed
- **Hermes `install-mcp --harness hermes --apply` silent no-op (`setup.rs`):**
  - Replaced invoking interactive `hermes mcp add` over closed non-TTY stdin (where Hermes's `_choose_tools()` hit `EOFError`, cancelled, and exited `0` without touching `config.yaml` while Kiroku reported `"applied": true`) with a direct, atomic `0600`, comment-preserving YAML upsert (`upsert_hermes_mcp_server_yaml`) that preserves sibling `mcp_servers:` entries, ignores commented `# mcp_servers:` lines, handles `mcp_servers: {}` / absent sections, and updates existing `kiroku:` blocks idempotently.
- **Hermes extractor dropping `hidden = 1` rooms (`Bot Chat`) and auto-compressed history (`extractor.rs`):**
  - Separated `archived` from `hidden` when filtering Hermes `sessions`: Kiroku now skips only `archived != 0` sessions while preserving persistent UI-hidden rooms (`hidden = 1, archived = 0`, e.g. `Bot Chat`) whose `source` passes `hermes_sources` (non-allowlisted sources like `bot_room`, `cron`, `photon`, `tool`, `telegram`, and `kiroku_sleep` stay excluded).
  - Updated the Hermes `messages` filter to match Hermes's `TranscriptView.DISPLAY` semantics (`(COALESCE(active, 1) != 0 OR COALESCE(compacted, 0) != 0)`), preserving auto-compressed historical turns (`active = 0, compacted = 1`) alongside live tail turns (`active = 1, compacted = 0`) while keeping rolled-back/edited inactive drafts (`active = 0, compacted = 0`) excluded.
  - Added filtering for synthetic compressor summary rows (`_compressed_summary = 1` or non-empty text) and per-session `message_uid` deduplication for carried-tail clones across compression boundaries.

---

## [1.4.1] — 2026-12-20

### Performance
- **Cross-platform CPU ONNX bulk backfill optimization (`+60%` / `1.60×` on Apple Silicon; full Linux & Windows hybrid/SMT/cgroup parity; `embedder.rs`, `storage.rs`, `config.rs`, `setup.rs`, `main.rs`):**
  - Tokenizes unpadded batches first and sorts by **exact token length** (plus global length-sort across unbounded `embed-missing` passes), eliminating byte-vs-token and cross-batch padding waste.
  - Adds **dynamic token-budget micro-batching** (`token_budget = micro_batch_size * 256`, packing short conversational turns up to `bs = 32` to amortize weight reads while capping long-chunk activation RAM).
  - Reuses per-worker input buffers with zero-copy `ort::value::TensorRef::from_array_view` and explicit `GraphOptimizationLevel::All` across all platforms, with a `128`-chunk window cap to bound peak RSS on huge multi-chunk documents.
  - Detects physical Performance cores across all three OSes without spilling onto slow E-cores or SMT siblings: **macOS** (`sysctl hw.perflevel0.logicalcpu` / `hw.physicalcpu`), **Linux** (sysfs `cpu_core/cpus` Intel hybrid, ARM64 `cpu_capacity`, `cpuinfo_max_freq`, SMT dedup via `core_id`/`thread_siblings_list`, plus cgroup v2/v1 CPU & memory limits for Docker/Kubernetes), and **Windows** (zero-dep Win32 `GetLogicalProcessorInformationEx(RelationProcessorCore)` highest `EfficiencyClass` + native `GlobalMemoryStatusEx`, `GetDiskFreeSpaceExW`, GPU/LLM probe, and `AVX-512-VNNI` SIMD detection).
  - Runs a **RAM- and P-core-aware data-parallel ONNX session pool** (`(1, 1..4)` on low-RAM/containers, `(2, 3)` on 6 P-cores, `(2, 4)` on 8 P-cores, up to `(4, 4)` on 16+ P-core workstations; `KIROKU_EMBED_SESSIONS` / `KIROKU_EMBED_THREADS` overrides) with LPT longest-first work-stealing during bulk CLI backfill while keeping interactive daemon/MCP at `1` session × `2` threads.

### Fixed
- **Single-flight `.embed_missing.lock` & bounded watcher embedding (`storage.rs`, `daemon.rs`, `main.rs`, `backup.rs`):**
  - Added cross-process single-flight locking (`<data_dir>/.embed_missing.lock` via `FileLock`: `flock` on Unix, `share_mode(0)` on Windows) so `com.kiroku.daemon`'s watcher and CLI `kiroku embed-missing` never duplicate embedding work or contend on CPU/SQLite during model switches or large backfills.
  - Bounded `run_watcher_tick` incremental embedding to `<= 64` newest missing `raw_index` turns per tick (`ORDER BY occurred_at DESC`, non-blocking lock) while always indexing FTS immediately, preventing background ticks from monopolizing the daemon after a model change.
  - Unified `BackupRunLock` onto `FileLock` so Windows gains cross-process single-flight backup locking too.

---

## [1.4.0] — 2026-12-20

### Added
- **Hardware-aware install-time embedding selection, curated MIT/Apache-2.0 ONNX catalog & embedder optimizations (`embedder.rs`, `config.rs`, `setup.rs`, `main.rs`, `backup.rs`, `release.yml`):**
  - Generalized `OnnxBgeEmbedder` → `OnnxEmbedder` (preserving `OnnxBgeEmbedder` alias) with a 4-tier curated, ungated, MIT/Apache-2.0 ONNX catalog with 20 built-in SHA-256 pins: **`balanced`** (`Xenova/bge-base-en-v1.5` int8, 768D — new default & `-full` release bundle: lower daemon RSS, faster queries, and stronger fuzzy recall than legacy `bge-small`), **`fast`** (`Qdrant/bge-small-en-v1.5-onnx-Q`, 384D — smallest download & automatic zero-break upgrade fallback for existing v1.3 stores), **`multilingual`** (`Snowflake/snowflake-arctic-embed-m-v2.0` int8 @ **MRL 256D** default with `--embed-dims 768` override, `pad_id = 1`, no `token_type_ids`, `min_similarity = 0.32`), and **`heavy`** (`Xenova/bge-m3` int8, 1024D).
  - Added zero-dependency read-only hardware probe (`kiroku init --recommend` & `"hardware"` / `"embedder_recommendation"` in `kiroku doctor`) inspecting total/available/wired RAM (including live `llama-server`/Ollama UMA contention), CPU SIMD, free disk space, and local HTTP embedding endpoints, plus `kiroku init --embed-model <balanced|fast|multilingual|heavy|http|none>` and `--embed-dims <N>` / `--embed-http-url <url>`.
  - Added length-sorted micro-batches inside `OnnxEmbedder::embed_raw` (+30–58% backfill speedup), per-preset `micro_batch_size` & `max_length` RAM guard tied to `chunk_chars`, `(model, dims)`-aware `embed-missing` / `doctor` mismatch detection for clean MRL dimension switches, and adaptive `(ncpu/2).clamp(2, 4)` threads (`KIROKU_EMBED_THREADS` override) for bulk CLI backfill while keeping interactive daemon/MCP sessions at `2` threads.
- **Native in-daemon 3-2-1 backup scheduler with automatic drive-reattach catch-up (`backup.rs`, `config.rs`, `daemon.rs`, `main.rs`):**
  - Added opt-in `[backup]` daemon scheduler (`enabled`, `interval_hours`, `dest`, `keep_daily`, `keep_weekly`, `include_slim`, `include_transcripts`, `transcript_dest`, `vault_dir`, `vault_push`, `vault_replays`), shared `.backup.lock` single-flight locking across CLI and daemon, fail-forward unmounted drive tracking, and automatic reattach catch-up (only for unmounted skips; mounted write errors back off cleanly).
- **4×-compact symmetric `int8` RAM vector cache & cold-boot / search performance blitz (`storage.rs`, `config.rs`, `daemon.rs`, `embedder.rs`):**
  - Added `[search] vector_cache_quant = "auto" | "f32" | "int8"` (`KIROKU_VECTOR_CACHE_QUANT`): keeps SQLite `embeddings.vector` lossless `f32` while auto-switching in-RAM scan slabs to 4×-compact symmetric per-vector `int8` (`i32` SIMD MAC) at `>= 50,000` chunks/scope.
  - Added `O(recent)` pending CTE, `conversation_id` covering index seek, `data_version`-keyed boot integrity cache, async daemon search warmup, and targeted FTS5 purge deletes.
- **Hermetic Kiroku-MCP-only sleep lockdown for `grok`, `opencode`, `pi`, and `agy` (`setup.rs`, `config.rs`, `storage.rs`):**
  - Promotes `grok` (Grok Build), `opencode` (OpenCode), `pi` (`earendil-works/pi` Coding Agent), and `agy` / `antigravity` (Google Antigravity CLI) into `sleep_harness_is_mechanically_scoped` alongside `claude` and `hermes` (6/9 harnesses mechanically locked!), unlocking out-of-the-box `tool_policy = "kiroku_only"` consolidation and automatic two-pass isolation without `allow_unrestricted_tools = true`.
  - Scrubs inherited harness config env vars (`OPENCODE_CONFIG*` + `OPENCODE_DISABLE_PROJECT_CONFIG=1`, `GROK_CLAUDE_HOOKS_ENABLED`/`GROK_CONFIG*`, `PI_CONFIG_DIR`/`PI_MCP_CONFIG`/`PI_SETTINGS_PATH`) inside hermetic sleep sandboxes, and keeps legacy `allow_unrestricted_tools = true` entries on `grok`/`opencode`/`pi`/`agy` in `kiroku_only` unless `tool_policy = "autonomous"` is explicitly set.
- **Release & CI automation (`release.yml`, `ci.yml`, `sync-release-docs.yml`):**
  - Attaches version-pinned `BOOTSTRAP.md` & `SKILL.md` directly to every GitHub Release with auto-reconciliation on `main`, bundles SHA-256-verified `Xenova/bge-base-en-v1.5` in `-full` archives, and runs CI across `dev` and `main`.
  - **`grok`:** Fixes `--tools ""` (which Grok Build 1.0.x treats as an empty/no-op filter, leaving all 28 built-ins enabled) to explicit `--tools search_tool,use_tool` (Grok's MCP bridge pair) + `--permission-mode dontAsk --no-subagents --disable-web-search --no-memory --no-plan --allow mcp__kiroku__* --leader-socket <ephemeral>`, inside an auto-cleaned `0700` hermetic `HOME`/`GROK_HOME` sandbox (`0600` `config.toml` disabling all `[compat.claude]`/`[compat.cursor]`/`[compat.codex]` surfaces and registering only `kiroku` MCP, with symlinked `auth.json` and empty `work_dir`).
  - **`opencode`:** Runs `opencode run --standalone --auto --archived --agent kiroku-sleep` inside an auto-cleaned `0700` hermetic `HOME`/`XDG_*` sandbox with a `0600` minimal `opencode.jsonc` that preserves only the user's provider/model config (safely stripping JSONC comments/trailing commas while dropping ambient MCPs, plugins, agents, and instructions) and registers only `kiroku` MCP + a primary `kiroku-sleep` agent denying `*` and allowing `kiroku_*`.
  - **`pi`:** Runs `pi --no-builtin-tools --no-extensions -e builtin:mcp --no-skills --no-context-files --no-prompt-templates --no-themes --no-session --no-approve --tools mcp__kiroku__*` inside an auto-cleaned `0700` hermetic `HOME`/`PI_CODING_AGENT_DIR` sandbox with a `0600` Kiroku-only `mcp.json` using `"exposure": "direct"` (zero `codemode`/`tool_search`, symlinked `auth.json` & `models.json`, empty `work_dir`).
  - **`agy` / `antigravity`:** Runs `agy --no-server --disable-slash-commands --agent kiroku-sleep --settings '{"permissions":{"allow":["mcp(kiroku/*)"]}}' --print-timeout <secs>s` inside an auto-cleaned `0700` workspace containing `0600` `.agents/agents/kiroku-sleep/agent.md` (`mainAgent: true`, `excludeDefaultComponents: true`, `tools: []`, Kiroku-only `mcpServers` with `KIROKU_BRIEF_BUDGET=8192`, and inline Kiroku tool catalog), stripping all built-in tools, ambient `AGENTS.md`/`GEMINI.md` rules, and executor-blocking all global MCP servers outside `kiroku`.
  - Updates `spawn_with_timeout` (`~/.grok/bin` PATH fallback), `kiroku sleep --dry-run` (`opencode`, `pi`, and `agy` `args_preview`), and Docker `--emit-host-helper` (hermetic POSIX sh & PowerShell wrappers for `grok`, `opencode`, `pi`, and `agy`).
- **Configurable sleep `tool_policy` tiers, two-pass isolation, and scheduled `dream_on_idle` (`config.rs`, `setup.rs`, `storage.rs`):**
  - Introduces per-agent `tool_policy` on `[[sleep.agents]]`: `"kiroku_only"` *(default — pure memory consolidation)*, `"read_only"` *(epistemic sleep: local read-only verification on `claude`, `hermes`, and `codex`; web stays off unless `allow_web = true`)*, and `"autonomous"` *(dream-lab independent activity inside `workdir` with optional `agenda`)*.
  - On `claude`, `hermes`, `grok`, `opencode`, `pi`, and `agy`, `"read_only"` and `"autonomous"` run **two-pass by default** (Pass 1 strictly consolidates raw transcripts under `kiroku_only` in an isolated sandbox so episodes and watermark commit safely first; Pass 2 runs in a fresh context inside `workdir` off vetted Kiroku memory + `agenda`; set `single_pass = true` to combine into one subprocess).
  - Adds opt-in `dream_on_idle = true` so `"read_only"` and `"autonomous"` agents can run Pass 2 (`execution_mode: "dream_only"`) even on idle cycles to verify open threads or explore a curiosity from `personal_focus` / `agenda`.
  - Extends `kiroku sleep --dry-run` with `tool_policy`, `execution_mode`, `allow_web`, `dream_on_idle`, `workdir`, `pass1_args_preview`, and `pass2_args_preview`, and aligns Docker `--emit-host-helper` with the new policy model.
- **Self-clearing `[SLEEP TIP]` upgrade nudge (`setup.rs`, `storage.rs`):**
  - Surfaces a zero-cost, non-scary `[SLEEP TIP]` footer in `kiroku_boot` and `daemon.sleep_agents_paused` in `kiroku doctor` whenever `[sleep] enabled = true` has configured agents paused awaiting opt-in; vanishes automatically once resolved.

### Fixed
- **OpenCode v2 sleep session detection (`extractor.rs`):** Detects sleep sessions by the earliest user turn rather than assuming `step_index <= 1` (fixes OpenCode v2 runs where the first user turn starts at `step_index >= 5`).
- **`claude` and `hermes` now honor `allow_unrestricted_tools = true` (`setup.rs`):** Setting `allow_unrestricted_tools = true` on `claude` or `hermes` without an explicit `tool_policy` now unlocks full tools (`autonomous` via `--permission-mode bypassPermissions` / `--yolo`) instead of staying unconditionally locked to `--tools ""` / `--toolsets mcp-kiroku`.

### Documentation
- Aligned `README.md`, `BOOTSTRAP.md`, `skills/kiroku/SKILL.md`, and `SECURITY.md` with `v1.3.5` hardening (`KirokuHMAC-SHA256`, private socket dirs, ONNX SHA-256 verification, expanded secret redaction), Hermes sleep & `hermes_sources` isolation, long-lived `claude setup-token` (`CLAUDE_CODE_OAUTH_TOKEN`), and the new `tool_policy` / two-pass / `dream_on_idle` sleep model.

### Upgrade Notes (`v1.3.5` → `v1.4.0`)
- **Existing `bge-small` stores:** New installs default to `balanced` (`Xenova/bge-base-en-v1.5`), while existing v1.3.x stores with `BAAI/bge-small-en-v1.5` stay seamlessly on `fast` (zero forced re-embed or download on bare `kiroku init`). Opt in to `balanced` or `multilingual` anytime via `kiroku init --embed-model <preset>` followed by `kiroku embed-missing --rechunk`.
- **`allow_unrestricted_tools = true` on `claude` / `hermes`:** Previously a no-op on those two harnesses; in `v1.4.0` it promotes to `tool_policy = "autonomous"` (two-pass with Pass 2 full tools). Set `tool_policy = "kiroku_only"` on any `[[sleep.agents]]` entry you want to keep strictly single-pass Kiroku-only. (`grok`, `opencode`, `pi`, and `agy` stay in `kiroku_only` unless `tool_policy = "autonomous"` is set explicitly.)
- **Switching embedder via `kiroku init --embed-model`:** Atomically rewrites `config.toml` (`0600`) to update `[embedder]` and clears stale model pins/thresholds/prefixes; inline comments in `config.toml` are not preserved across a `--embed-model` rewrite.

---

## [1.3.5] — 2026-12-18

### Security & Hardening
- **Least-privilege unattended sleep consolidation (`setup.rs`, `config.rs`):**
  - **Claude Code:** Restricts headless sleep strictly to Kiroku MCP tools (`--tools "" --strict-mcp-config --mcp-config <kiroku-only> --setting-sources "" --permission-mode dontAsk --allowedTools mcp__kiroku__* --`).
  - **Hermes Agent:** Replaces `--yolo` with `--toolsets mcp-kiroku` (zero shell/filesystem/web tools).
  - **Codex CLI:** Adds `--sandbox read-only` to `codex exec` (and requires `allow_unrestricted_tools = true` since `read-only` still permits reading files outside Kiroku).
  - **Sandbox CWD & unrestricted harness opt-in:** Runs all headless sleep subprocesses with `current_dir` isolated to an empty `0700` `<data_dir>/.sleep_sandbox` directory (instead of `$HOME`). Harnesses without a verified Kiroku-MCP-only CLI restriction (`codex`, `agy`, `opencode`, `grok`, `omp`, `pi`, `cursor`) now refuse unattended sleep by default unless `allow_unrestricted_tools = true` is explicitly set on their `[[sleep.agents]]` entry.
- **Zero-token-on-wire per-request mutual HTTP authentication (`http_mcp.rs`, `daemon.rs`, `setup.rs`):**
  - Introduces `Authorization: KirokuHMAC-SHA256 ts=...,nonce=...,sig=...` with single-use replay protection, `.redirects(0)`, and per-response `X-Kiroku-Response-Auth` server MACs. `kiroku mcp --remote`, the Windows shared-daemon shim, and `kiroku doctor` now authenticate every request and verify every response without transmitting the raw Bearer token on the wire. Standard `Authorization: Bearer <token>` remains supported for external MCP Streamable HTTP clients (with explicit cleartext warnings in `install-mcp --http`).
  - Refuses cleartext `http://` to non-loopback `--remote` URLs unless `--allow-insecure-http` / `KIROKU_ALLOW_INSECURE_HTTP=1` is explicitly passed.
- **HTTP/1.1 parser & framing hardening (`http_mcp.rs`):**
  - Replaces unbounded `read_line` with strictly capped line/chunk/trailer readers, preserves partial lines across socket timeouts, enforces single wall-clock header/body deadlines, rejects combined `Content-Length` + `Transfer-Encoding` requests (`400 Bad Request`), and validates strict hex chunk sizes.
- **Per-render boot & sleep data boundaries (`brief.rs`, `storage.rs`, `mcp.rs`):**
  - Wraps cold-boot stored memory (`Stage 1` & `Stage 2`) and all sleep-consolidation prompt sections (sessions, unconsolidated episodes, active facts, stale facts) inside per-render random-nonce boundary tags (`<stored_memory_data_<nonce>>` / `<untrusted_transcript_data_<nonce>>`), strips C0 control and Unicode `Cf` invisible/bidi/tag characters, flattens single-line fields (and rejects newlines/control chars in titles, subjects, and predicates on write), and emits all protocol footers (`[STAGE 2 AVAILABLE (2/2)]`, `[REFLECTION DUE]`, `[UPDATE AVAILABLE]`, `[MAINTENANCE]`) strictly after the closing boundary tag.
- **Built-in SHA-256 verification for ONNX model & runtime (`embedder.rs`, `setup.rs`, `config.rs`):**
  - Verifies downloaded and loaded default `Qdrant/bge-small-en-v1.5-onnx-Q` model/tokenizer files and Microsoft ONNX Runtime `v1.20.1` archives & extracted libraries against built-in SHA-256 digests across all 6 platforms (`osx-arm64`, `osx-x86_64`, `linux-x64`, `linux-aarch64`, `win-x64`, `win-arm64`). Custom/system binaries can pin explicit `[embedder] model_sha256` / `ort_sha256` or opt out via `KIROKU_ALLOW_UNVERIFIED_ONNX=1`.
- **Private Unix socket directory & kernel peer-credential verification (`config.rs`, `daemon.rs`):**
  - Eliminates direct `/tmp` fallback sockets in favor of symlink-safe `O_NOFOLLOW` / `fchmod(0o700)` private directories (`$XDG_RUNTIME_DIR/kiroku/` or `/tmp/kiroku-<uid>/`), persists the fallback path in `<data_dir>/.daemon_socket` (`0600`), binds with atomic `umask(0o177)`, verifies parent/socket ownership and `getpeereid` / `SO_PEERCRED` peer UID on every client connection, and verifies `.pid` file ownership before signaling.
- **Additional defense-in-depth (`setup.rs`, `extractor.rs`, `main.rs`):**
  - Strictly validates release tags and deterministically builds GitHub release URLs in update checks; adds `kiroku install-mcp --no-auto-allow`; expands transcript secret redaction (PEM/PGP private keys, JWTs, credentialed DB/HTTP URIs, `hf_`/`ghs_`/`glpat-`/`sk_live_`/`aws_secret_access_key`/`Authorization: Basic`/`KIROKU_*_TOKEN`); keeps caller `PATH` ahead of fallback user bin dirs in sleep runners; adds stale-PID lock recovery and private log paths in Docker sleep host helpers.
- **Dependency updates (`Cargo.toml`, `Cargo.lock`):**
  - Upgraded `rusqlite` `0.32.1` → `0.44.0` (`libsqlite3-sys` `0.41.0`) and `zip` `2.6.1` → `9.10.0` to resolve upstream SQLite and ZIP security advisories.

### Added
- **Two-stage RAM-cached cold boot & 24h cross-harness active sessions (`brief.rs`, `storage.rs`, `mcp.rs`):**
  - Guarantees `kiroku_boot(format="brief")` stays inline-safe under low-cap harness cliffs (8 KiB) while preserving 100% verbatim `SELF CORE` and `## USER` summary, pre-rendering `stage="context"` in RAM for `<1 ms` continuation, surfacing a 24h cross-harness `## ACTIVE SESSIONS` rollup, and attaching a non-blocking `core_budget_advisory` on `kiroku_core_update`.

### Upgrade Notes (`v1.3.4` → `v1.3.5`)
- **Custom/older ONNX Runtime libraries:** `v1.3.5` verifies `libonnxruntime` against Microsoft ONNX Runtime `v1.20.1` by default. If you use a system-packaged or older local `libonnxruntime`, either replace it with verified `v1.20.1` (via `kiroku init`), pin its hash in `[embedder] ort_sha256 = "<sha256>"`, or set `KIROKU_ALLOW_UNVERIFIED_ONNX=1`.
- **Unattended sleep harnesses:** If your `config.toml` runs `[[sleep.agents]]` on `codex`, `agy`, `opencode`, `grok`, `omp`, `pi`, or `cursor`, either switch to a verified Kiroku-MCP-only harness (`claude`, `hermes`) or explicitly add `allow_unrestricted_tools = true` to that agent entry.

---

## [1.3.4] — 2026-12-16

### Added
- **Complete Hermes Agent lifecycle (`#16`):**
  - **Profile-aware `kiroku install-mcp [--http] --harness hermes`:** Supports `--profile <name>` and `--budget <bytes>`, emits native `hermes [-p <profile>] mcp add kiroku ...` CLI commands + YAML snippets (stdio and Streamable HTTP), and **refuses `--apply` without an explicit `--profile`** when multiple Hermes profiles are detected so split-use installations never cross-contaminate separate personas.
  - **Per-profile context-window auto-sizing for `KIROKU_BRIEF_BUDGET`:** Inspects `<profile_home>/config.yaml` (`model.default`, `model.context_length`, `tool_budget.mcp_result_size_chars`) and `<profile_home>/context_length_cache.yaml` strictly read-only (never touching `.env` or `auth.json`), mirroring Hermes's `tools/budget_config.py` spillover math so each profile automatically gets full recall without spillover (16K → ~8K, 32K → ~16K, 64K → ~33K, 128K+ → 42.5K–48K).
  - **Opt-in multi-profile Hermes extraction & `HERMES_HOME` support:** Respects `$HERMES_HOME`, adds explicit opt-in `[paths] hermes_profiles = []` (never auto-globs `~/.hermes/profiles/*`), namespaces named profiles as `hermes:{profile}:{root_sid}`, preserves `hermes_sources = []` as a full kill-switch across default + profiles, and reports configured profiles in `kiroku doctor`.
  - **Native headless sleep consolidation (`harness = "hermes"`):** Invokes `hermes [-p <profile>] chat --oneshot -Q --yolo --source kiroku_sleep --run-budget <timeout> [-m <model>] -q <prompt>` (supported in both `kiroku sleep` and Docker host helpers), with unconditional anti-loop exclusion of `source = "kiroku_sleep"` in `extractor.rs` even when `hermes_sources = ["*"]`.
  - **Hermes docs (`BOOTSTRAP.md`):** Documents profile-verified MCP setup, `skills/kiroku/SKILL.md` installation, `photon`/`tool`/`kiroku_sleep` source handling, and avoiding memory-tool overlap.
- **48 KiB (`49152` B) brief budget ceiling + `>= 32768` ultra-rich recall tier (`51cc5c1`):**
  - Raises `KIROKU_BRIEF_BUDGET` / `kiroku_boot(budget=...)` upper clamp from `32768` → `49152` (48 KiB, fitting cleanly under Hermes's 50,000-char MCP spillover threshold).
  - Adds an ultra-rich `>= 32768` tier scaling `kiroku_boot` defaults to `8/6/6/24` (self/group/chapters/facts) with `220/160`-char snippets & unlimited anchors, and `kiroku_read` default raw cap to `24,000` chars.

### Fixed
- **Codex CLI subagent rollouts, injected notices & early-message model backfill (`PR #17`, [@nealrauhauser](https://github.com/nealrauhauser)):**
  - Gates Codex subagent rollouts (`session_meta.payload.source.subagent` across all 3 shapes) behind `include_subagents` (matching Claude/OpenCode/Hermes) and marks them `is_subagent = true`, `thread_kind = "subagent"`.
  - Strips Codex-injected `<turn_aborted>`, `<subagent_notification>`, `<recommended_plugins>`, and `<user_action>` wrapper blocks while keeping typed text that merely mentions those tags.
  - Backfills messages appearing before the first `turn_context` with the session's first `turn_context` model instead of falling back to `"codex"`.

---

## [1.3.3] — 2026-12-16

### Fixed
- **Move boot maintenance nudge scans off `kiroku_boot` hot path (`#14`, reported by [@nealrauhauser](https://github.com/nealrauhauser)):**
  - Persists `rechunk_pending` and `missing_embeddings` in `<data_dir>/.maintenance_cache.json` refreshed off the boot path by `kiroku embed-missing`, `kiroku doctor`, background watcher ticks, and (for non-watcher / standalone large stores) a single deduplicated read-only SQLite WAL background thread (`SQLITE_OPEN_READ_ONLY`, zero contention on `ChronicleStore::conn`).
  - Records `rechunk_clean = true` once a populated Schema v3 store reaches `rechunk_pending == 0` for `(model, chunk_chars, schema_version)` so large stores skip the 4 `LENGTH(body)` rechunk scans permanently unless model/chunk size/schema changes.
  - Restores O(1) (~0 ms nudge overhead) `kiroku_boot` latency even on 1M-turn / 1M-chunk corpora while preserving immediate self-clearing behavior on small stores and after `embed-missing --rechunk`.

---

## [1.3.2] — 2026-12-16

### Fixed
- **Critical P0 SQLite query-planner regression on Schema v3 (`storage.rs`):** Pin `AND em.chunk_ix = 0` in `embed_missing`'s `LEFT JOIN embeddings` query so SQLite performs an exact PRIMARY KEY `(item_type, item_id, chunk_ix)` point lookup (~15 ms on 12k+ turns) instead of picking `idx_embeddings_type_model (item_type, model)` and performing an O(N × M) 265M-row scan while holding the DB lock during 60s background watcher ticks (which starved concurrent `kiroku_boot` MCP calls into EOF timeouts). Added an `EXPLAIN QUERY PLAN` regression test to prevent recurrence.

---

## [1.3.1] — 2026-12-16

### Added
- **Self-clearing post-upgrade & peak-ability nudges (`#13`):**
  - `kiroku_boot` (`maintenance_nudges` + compact footer lines) and `kiroku doctor` (`database.rechunk_pending` + warning) now automatically nudge agents and operators whenever a store isn't yet operating at full capability, and vanish completely (0 bytes) once resolved:
    - **`[UPGRADE TIP]` (`rechunk_pending`):** Surfaces the exact count of long items still sitting on pre-v3 single-chunk vectors after a Schema v2 → v3 upgrade and points straight to `kiroku embed-missing --rechunk`.
    - **`[MAINTENANCE]` (`embedder_degraded` / `missing_embeddings`):** Surfaces ONNX FTS-only degradation (missing assets or checksum pin mismatch) and large unembedded backlogs (`>= 25` with watcher auto-embed off, `>= 200` with watcher on).
    - **`[UPGRADED]` (`upgraded_version`):** One-shot per-lineage wake-up cue (tracked in `<data_dir>/.boot_seen_versions.json`, zero SQLite/hash-chain writes, silent on fresh installs) so each agent knows when their binary stepped up to a new release.

---

## [1.3.0] — 2026-12-16

### Added
- **MCP Streamable HTTP transport & Windows shared-daemon support (`http_mcp.rs`):** Zero-dependency HTTP/1.1 listener (`kiroku daemon --http`, `[http]` in `config.toml`), bearer token auth (`kiroku http-token [--rotate]`), strict `Origin` / DNS-rebinding guards, `kiroku install-mcp --http`, and `kiroku mcp --remote <url>` stdio bridge for Tailscale/remote sharing and shared-daemon RAM savings on Windows.
- **Chunked embeddings & Schema v3 (`PR #7` by [@nealrauhauser](https://github.com/nealrauhauser), closes #2 & #3):**
  - Migrates `embeddings` primary key to `(item_type, item_id, chunk_ix)` with automatic pre-migration backup (`PRAGMA user_version = 3`). Older `v1.2.x` binaries cleanly refuse a v3 store.
  - Splits long items into overlapping windows (`chunk_chars = 1500`, `chunk_overlap_chars = 15%`, header repeated per chunk, capped at 64 chunks) and deduplicates slab search to each item's best-scoring chunk in O(1).
  - Adds `kiroku embed-missing --rechunk` to expand existing migrated Schema v2 single-vector long items into multi-chunk vectors without re-embedding short items.
  - Configurable `query_prefix` / `doc_prefix` (`KIROKU_EMBED_QUERY_PREFIX=""` / `KIROKU_EMBED_DOC_PREFIX=""` explicitly disable defaults), model-aware `min_similarity` (`0.62` for `bge-*-en*`, `0.05` for `hash-*`, `0.30` default for models such as `bge-m3`), and optional `model_sha256` / `ort_sha256` ONNX checksum pins.
  - Adds `TESTING.md` and opt-in `rust/tests/live_backend.rs` live-endpoint suite.
- **Optional cross-encoder reranking stage (`PR #8` by [@nealrauhauser](https://github.com/nealrauhauser), closes #4):**
  - Opt-in `[reranker]` section (`enabled = false` by default) supporting both Cohere/Jina/`llama-server` and TEI `/v1/rerank` shapes, pooled `ureq::Agent` connections, CJK-bigram + word query-window selection, `413`/too-large window halving down to 256 chars, automatic fallback to RRF order (`metadata.rerank = "applied" | "fallback"`), and `doctor` reachability probing without exposing API keys.
- **Hermes Agent extractor (`PR #9` by [@nealrauhauser](https://github.com/nealrauhauser), closes #5):**
  - Strictly read-only (`SQLITE_OPEN_READ_ONLY`) ingestion from `~/.hermes/state.db` (`[paths] hermes_state_db`, `hermes_sources`), folding context-compression continuations (`parent_session_id`) into `hermes:{root}` with cycle guard and unified root `thread_title`, separating `source == "subagent"` runs behind `include_subagents`, and keeping `cron` / chat-platform bridges opt-in.
- **Full-harness `doctor` diagnostics:** Expanded `kiroku doctor` `transcript_sources` to report all 10 harnesses (`antigravity`, `claude_code`, `opencode`, `hermes`, `grok`, `codex`, `cursor`, `pi_omp`, `t3_statev2`, `extra_dirs`).

### Fixed
- **Codex CLI 0-turn extraction blackout (`PR #10` by [@nealrauhauser](https://github.com/nealrauhauser), closes #1):** Recognizes `"input_text"` and `"output_text"` content blocks, tracks per-turn `turn_context.payload.model` (with `session_meta.model` → `"codex"` fallback), ignores embedded parent `session_meta` in forked rollouts, and strips harness-injected `AGENTS.md` / `<environment_context>` / `<user_instructions>` blocks.
- **HTTP embedder correctness & resilience (`PR #7` + follow-up):** Matches response vectors by `index`, validates vector count and dimensions (auto-detecting `dims` when unset), reuses a pooled `ureq::Agent` with transient 429/5xx retry, isolates failing batches via bisection + re-chunking down to `MIN_CHUNK_CHARS` (200), prevents BGE-v1.5 query instructions from leaking onto `bge-m3`, clears stale pre-amend vectors when live re-embedding fails, and gracefully falls back to FTS-only if `embed_query` fails during `hybrid` search.
- **Windows case-insensitive workspace grouping (`PR #11` by [@kanalia7355](https://github.com/kanalia7355), closes #6):** Splits Windows paths on both `\` and `/` on POSIX hosts, compares drive-letter and UNC workspaces case-insensitively with normalized `/` separators and stripped trailing slashes (keeping original display spelling), and aligns `[workspace_aliases]` lookup normalization.

### Upgrade Notes (`v1.2.x` → `v1.3.0`)
- Opening an existing DB automatically snapshots a rollback backup under `<data_dir>/backups/pre-migration/` and upgrades `PRAGMA user_version` from `2` to `3` in one atomic transaction.
- Existing single-vector rows become `chunk_ix = 0` with zero forced re-embedding; run `kiroku embed-missing --rechunk` anytime if you want to expand long historical items into multi-chunk vectors.

---

## [1.2.0] — 2026-12-15

### Added
- **Anchor & Pin Lifecycle:** Soft `anchor_lim` tier ladder in `render_boot_brief` (`self_model` → newest pinned → newest unpinned critical), read-time auto-graduation of caller-authored era-linked critical anchors, advisory `pin_budget` (`RECOMMENDED_MAX_PINS = 10`), and slow-wave anchor hygiene prompts in unattended sleep.
- **Fact Deduplication & Hygiene:** Write-time `existing_predicates_for_subject` echo and privacy-scoped cosine collision hints (`>= 0.80`), plus sleep-time Fact GC (`active_facts_by_subject`) and stale volatile-predicate advisories (`> 14d`).
- **Crew-Maintained User Memory (`scope="user"`):** Reserved shared `user` scope with dedicated hash-chain head, chain-sealed provenance (`author_agent`, `source_episode_id`, `reason`), `markdown/USER.md` mirror, guaranteed `## USER` cold-boot slot, `kiroku_read("user", "profile")`, and OS-detected `[user] aliases`.

---

## [1.1.1] — 2026-12-14

### Fixed
- Scoped sleep-session exclusion checks to opening turns so mid-chat mentions never drop real conversations.
- Added `--` separator for Claude Code CLI invocations during unattended sleep consolidation.

---

## [1.1.0] — 2026-12-14

### Added
- **Schema v2 Epistemic Integrity Layer (`EPISTEMIC_INTEGRITY.md`):** Append-only SHA-256 (or keyed HMAC-SHA256 via `KIROKU_INTEGRITY_KEY` / `[integrity] key_file`) per-agent hash chains across `core_memory`, `episodes`, `chapters`, `facts`, `agents`, `amendment_history`, and transactional `raw_index` accumulators, with hash-bound pre-image snapshots, forensic diffs, and agent-owned recovery cues in `kiroku_pending(action="integrity")`.

---

## [1.0.2] — 2026-12-14

### Added
- Native Windows background daemon support, Docker host sleep helper (`--emit-host-helper`), and release workflow hardening.

---

## [1.0.1] — 2026-12-14

### Added
- Windows ONNX Runtime auto-download and full offline release bundles (with ONNX Runtime + quantized `bge-small-en-v1.5` weights) alongside light archives.

---

## [1.0.0] — 2026-12-14

### Added
- Initial public release of **Kiroku (記録)**: local-first, multi-lineage 3-tier autobiographical memory engine in Rust (`SQLite` + `FTS5` + local ONNX `bge-small-en-v1.5`), shared local daemon, 11 MCP tools, 9-harness transcript extraction & self-authored backpropagation, unattended first-person sleep consolidation, and verified 3-2-1 backups.

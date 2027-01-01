# Upgrading Kiroku (記録)

This is the canonical, tag-audited upgrade and rollback guide for **Kiroku (記録)** — designed so operators and AI agents can jump cleanly across **any** version span (including leaping **20+ patches** from `v1.0.0` straight to current) with zero missed migrations, zero stale harness drift, and zero lost data.

---

## 1. Recommended One-Command Upgrade (`kiroku upgrade`)

Available in `v1.4.12+` (on `v1.0.x`–`v1.4.11`, use [Manual Upgrade](#2-manual--airgapped--from-source-upgrade) once to reach `v1.4.12+`, then use `kiroku upgrade` forever):

```bash
# 1. Dry-run: inspect target release, schema hops, and cumulative advisories across skipped versions
kiroku upgrade --check

# 2. Download matching Light archive, verify SHA256SUMS.txt (fail-closed), atomically swap binary,
#    stop old daemon, run `verify` (auto pre-migration backup + migration), `sync-harnesses --apply`, and `doctor`
kiroku upgrade
```

Useful flags:
- `--version vX.Y.Z` — target a specific published GitHub Release tag (defaults to latest stable).
- `--full` — download the offline `-full` bundle (`~135 MB`, includes ONNX Runtime + `bge-base-en-v1.5` int8 weights; note `v1.0.0` published Light archives only).
- `--from-file <archive> --sha256 <64-hex>` — airgapped / offline upgrade from a pre-downloaded release `.tar.gz` or `.zip`.
- `--install-dir <dir>` — override the target install directory (defaults to the active `kiroku` binary's directory).
- `--no-restart` — skip automatic daemon respawn and `sync-harnesses --apply`.
- `--allow-downgrade` — permit an older tag (**still hard-refuses** if live DB `PRAGMA user_version` is newer than the target binary's supported schema; see [Rollback](#5-rollback--downgrade-procedure)).

> **Important `v1.4.12` upgrade workaround:** The `v1.4.12` CLI binary had a swapped-argument bug in `kiroku upgrade`'s daemon-stop step (`stop_daemon_if_running(&config.data_dir, &config.socket_path)`). When upgrading **FROM `v1.4.12`** to `v1.4.13` or `v1.5.0`, stop the daemon and use [Manual Upgrade](#2-manual--airgapped--from-source-upgrade) (binary swap + `kiroku verify` + `kiroku sync-harnesses --apply`) **or** let **Kiroku Chronicle** run its 4-step Splash Upgrade Sync. Fixed in `v1.4.13+`.

> **After upgrading:** Restart long-lived MCP harness sessions (Claude Code, Codex, Cursor, Antigravity, OpenCode, Grok, Hermes) so their stdio MCP shims reload the new binary.

---

## 2. Manual / Airgapped / From-Source Upgrade

Use this path when upgrading from `v1.0.0`–`v1.4.11` (before `kiroku upgrade` existed), running inside Docker, or building from source:

1. **Preflight & freeze active writers:**
   - Run `kiroku doctor` (read-only) to record your current `schema_version`, embedder backend/model, and warning state.
   - Ensure free disk space is at least **`~2.5×`** your `chronicle.db` / `kiroku.db` size (for the automatic pre-migration rollback snapshot + optional `VACUUM`).
   - On **Windows**, close open MCP / `--standalone` harness sessions first so `kiroku.exe` and SQLite are not file-locked.
   - If you use **keyed HMAC integrity** (`KIROKU_INTEGRITY_KEY` / `[integrity] key_file`), make sure the key is exported/readable before running `verify`.
2. **Download & verify the Light archive** (reuses existing `<data_dir>/models` & `lib/`):
   ```bash
   # Example (replace TAG and TARGET for your platform):
   # Targets: aarch64-apple-darwin | x86_64-apple-darwin | x86_64-unknown-linux-gnu | aarch64-unknown-linux-gnu | x86_64-pc-windows-msvc
   curl -fsSLO "https://github.com/GBMilady/kiroku/releases/download/${TAG}/kiroku-${TAG}-${TARGET}.tar.gz"
   curl -fsSLO "https://github.com/GBMilady/kiroku/releases/download/${TAG}/SHA256SUMS.txt"
   grep "kiroku-${TAG}-${TARGET}.tar.gz" SHA256SUMS.txt | (sha256sum -c - || shasum -a 256 -c -)
   tar -xzf "kiroku-${TAG}-${TARGET}.tar.gz"
   ```
   *(From source: `cd rust && cargo build --release --locked` → binary at `rust/target/release/kiroku`.)*
3. **Replace the binary atomically (CRITICAL on macOS):**
   - **macOS / Linux:** NEVER overwrite a running Mach-O/ELF binary in place (`cp new kiroku` can trigger macOS AMFI code-signature `SIGKILL`). Always stage and rename:
     ```bash
     cp "kiroku-${TAG}-${TARGET}/kiroku" /path/to/bin/kiroku.new
     chmod +x /path/to/bin/kiroku.new
     mv -f /path/to/bin/kiroku.new /path/to/bin/kiroku
     ```
   - **Windows (PowerShell):** Close running `kiroku.exe` processes (or rename `kiroku.exe` → `kiroku.exe.old`), then move the new `kiroku.exe` into place.
   - **Docker:** `docker compose pull && docker compose up -d` (re-run `--emit-host-helper` if upgrading from `v1.0.x`–`v1.3.x` sleep helper scripts).
4. **Run ONE migration owner (`kiroku verify`):**
   ```bash
   kiroku verify
   ```
   `kiroku verify` acquires `.restore.lock` (EX), cleanly stops any older running daemon, writes a SHA-256-verified rollback snapshot under `<data_dir>/backups/pre-migration/`, and runs every required sequential schema migration (`v1 → v2 → v3 → v4 → v5`) atomically in order.
   - **Keyed HMAC exception (`v1.0.x` → `v1.1.0+`):** If enabling `KIROKU_INTEGRITY_KEY` / `[integrity] key_file` on a pre-v2 (`v1.0.x`) store, run:
     ```bash
     kiroku verify --reseal --force-rebuild-chain --reason "initial keyed seal"
     ```
5. **Sync harnesses, apply optional post-upgrade actions, and check health:**
   ```bash
   kiroku sync-harnesses --apply   # refreshes stock SKILL.md, Hermes plugins, Claude hooks & fenced protocol blocks (preserves custom skills)
   kiroku doctor                   # verify schema_version, embedder, daemon alive, 0 unexpected warnings
   ```
   *(If upgrading from `v1.0.x`–`v1.4.2` whose `CLAUDE.md`/`GEMINI.md`/`AGENTS.md` predate protocol markers, review and optionally run `kiroku sync-harnesses --apply --init-markers`.)*

---

## 3. Jumping 20+ Patches at Once (Multi-Hop Rules)

Kiroku executes SQLite schema migrations **sequentially and atomically** in a single `kiroku verify` invocation — you do **NOT** need to install intermediate versions one by one. Every version hop produces its own SHA-256-verified rollback backup under `<data_dir>/backups/pre-migration/`.

| Starting Version | Automatic Migrations Executed | Mandatory Manual Checks Before/After | Recommended One-Time Commands After `verify` |
|---|---|---|---|
| **`v1.0.0`–`v1.0.2`** (`Schema v1`) | `v1 → v2` (integrity chains) → `v2 → v3` (chunked embeddings) → `v3 → v4` (compact storage & contentless FTS5) → `v4 → v5` (Research Rigor & evidence genealogy) | If enabling keyed HMAC, run `verify --reseal --force-rebuild-chain`. Check `kiroku init` if older ONNX Runtime fails `v1.20.1` SHA-256 verification. Review `[sleep]` `tool_policy` if using unattended sleep on `codex`/`cursor`/`omp`. Legacy `bge-small` 384D stores stay on `fast` automatically — **do not delete `models/bge-small-en-v1.5-onnx-Q`**. | `kiroku sync-harnesses --apply`, `kiroku embed-missing --rechunk`, `kiroku compact`, `kiroku doctor` |
| **`v1.1.0`–`v1.2.0`** (`Schema v2`) | `v2 → v3` → `v3 → v4` → `v4 → v5` | If a pre-`v1.2.0` store had a personal lineage literally named `user`, its legacy sections are fail-closed shielded (`scope="user"` is reserved for shared User Memory). Check `kiroku init` if ORT fails SHA-256 pin. | `kiroku sync-harnesses --apply`, `kiroku embed-missing --rechunk`, `kiroku compact`, `kiroku doctor` |
| **`v1.3.0`–`v1.3.5`** (`Schema v3`) | `v3 → v4` → `v4 → v5` | **Never stop on `v1.3.0` or `v1.3.1`** (P0 `embed_missing` lock stall). From `v1.3.5` onward, `codex`/`cursor`/`omp` sleep requires `allow_unrestricted_tools = true` or `tool_policy`, and non-loopback `http://` `--remote` requires `--allow-insecure-http`. | `kiroku sync-harnesses --apply`, `kiroku compact`, `kiroku doctor` (and `kiroku embed-missing --rechunk` if `rechunk_pending > 0`) |
| **`v1.4.0`–`v1.4.4`** (`Schema v3`) | `v3 → v4` → `v4 → v5` + idempotent privacy columns (`discreet*`, `promoted_from_private_amend_id`) | **macOS `-full` users (`#20`):** `v1.4.0`–`v1.4.4` macOS `-full` tarballs shipped a `.dSYM` file instead of `libonnxruntime.dylib` — run `kiroku init` once on `v1.4.5+` to auto-self-heal. Move any `KIROKU_EMBED*` env vars into `config.toml` if `config.toml` exists. | `kiroku init` (macOS `-full` only), `kiroku sync-harnesses --apply`, `kiroku compact`, `kiroku doctor` |
| **`v1.4.5`–`v1.4.10`** (`Schema v3`) | `v3 → v4` → `v4 → v5` | Move any `KIROKU_EMBED*` env vars into `config.toml` if `config.toml` exists (daemon scrubs all 16 embedder env vars when `config.toml` is authoritative). If you want immutable append-only offsite Git vault history, set `[backup] vault_keep_commits = 0` before `vault-sync`. | `kiroku sync-harnesses --apply`, `kiroku compact` (shrinks existing DB ~60%), `kiroku doctor` |
| **`v1.4.11`–`v1.4.13`** (`Schema v4`) | `v4 → v5` (opt-in Research Rigor columns & genealogy; zero mandatory reseals) | None required (pre-migration `v4-to-v5` snapshot created automatically). | `kiroku sync-harnesses --apply`, `kiroku doctor`, optional `[rigor] mode = "advisory"` & `[embedder] idle_unload_secs` tuning |

---

## 4. Complete Tag-by-Tag Migration Matrix (`v1.0.0` – `v1.5.0`)

Every published tag is mechanically verified against `CHANGELOG.md` and `UPGRADE_MILESTONES` in `rust/src/setup.rs` on every CI run and release build.

| Version | Schema | Release Focus & Key Upgrade / Migration Notes | Downgrade / Compatibility |
|---|:---:|---|---|
| `v1.0.0` | `v1` | Initial Rust baseline (`kiroku.db` / legacy `chronicle.db`, SQLite WAL + FTS5 + local ONNX `bge-small-en-v1.5`, shared Unix daemon). Published **Light archives only** (no `-full` bundles). | Genesis baseline |
| `v1.0.1` | `v1` | Native Windows ONNX Runtime `v1.20.1` auto-download (`win-x64`/`win-arm64`) + first `-full` offline bundles with exe-relative `models/` & `lib/` lookup. Optional: Windows FTS-only users re-run `kiroku init` + `embed-missing`. | Drop-in with `v1.0.0` |
| `v1.0.2` | `v1` | Native Windows background daemon (`CREATE_NO_WINDOW`, `.daemon.lock`) and `kiroku sleep --emit-host-helper --container` for Docker hosts. | Drop-in with `v1.0.0`–`v1.0.1` |
| `v1.1.0` | `v2` | **Schema v1 → v2** Epistemic Integrity Layer (`integrity_ledger`, `integrity_heads`, `integrity_acks`, `raw_index.content_sha256`, `.integrity_heads.json`). Malformed `config.toml` now fails closed. Keyed HMAC on pre-v2 stores requires `kiroku verify --reseal --force-rebuild-chain --reason "initial keyed seal"`. Wiping a DB requires deleting `.integrity_heads.json` too. | **One-way for `v1.0.x`** (`v1.0.x` refuses `v2` DBs; restore `v1-to-v2` snapshot) |
| `v1.1.1` | `v2` | Scoped sleep-marker exclusion strictly to opening user turns (`step_index <= 1`) + Claude CLI `--` prompt separator. Optional: `kiroku extract --all-harnesses --index` if mid-chat mentions were skipped on `v1.0.x`–`v1.1.0`. | Drop-in with `v1.1.0` |
| `v1.2.0` | `v2` | Crew-Maintained User Memory (`scope="user"`, `USER.md`, `[user] aliases`), additive `core_memory_history` provenance columns, anchor/pin lifecycle (`RECOMMENDED_MAX_PINS = 10`), fact GC. Legacy `'user'` lineage core sections are fail-closed shielded. | Backward-compatible schema (`v2`); `v1.1.x` ignores `scope="user"` provenance |
| `v1.3.0` | `v3` | **Schema v2 → v3** chunked embeddings (`PRIMARY KEY (item_type, item_id, chunk_ix)`), Streamable HTTP MCP (`[http]`, Windows default `enabled = true`), cross-encoder `[reranker]`, Hermes extractor. **DO NOT STOP HERE** (P0 `embed_missing` lock stall fixed in `v1.3.2`). Optional on `v1.3.2+`: `kiroku embed-missing --rechunk`. | **One-way for `v1.2.x`** (`v1.2.x` refuses `v3` DBs; restore `v2-to-v3` snapshot) |
| `v1.3.1` | `v3` | Self-clearing `[UPGRADED]` / `[UPGRADE TIP]` boot nudges (`.boot_seen_versions.json`) and `rechunk_pending` telemetry. **DO NOT STOP HERE** (carries `v1.3.0` P0 lock stall + sync boot scans fixed in `v1.3.2`/`v1.3.3`). | Drop-in within `v3` |
| `v1.3.2` | `v3` | **Mandatory P0 hotfix** pinning `AND em.chunk_ix = 0` in `embed_missing` (~15 ms vs 20+ min lock stall). | Drop-in within `v3` |
| `v1.3.3` | `v3` | Off-hot-path `.maintenance_cache.json` (`900s` TTL) so large stores (`>5,000` items) never run sync maintenance scans on `kiroku_boot`. | Drop-in within `v3` |
| `v1.3.4` | `v3` | Full Hermes profile lifecycle (`[paths] hermes_profiles`, `--profile`), 48 KiB brief budget ceiling, Codex subagent gating. `install-mcp --harness hermes --apply` requires `--profile` when multiple profiles exist. | Drop-in within `v3` |
| `v1.3.5` | `v3` | **Security hardening (`GHSA-q9hq-2r25-5h2x`):** `KirokuHMAC-SHA256` HTTP auth, built-in ONNX/ORT `v1.20.1` SHA-256 verification, private `0700` socket dirs, two-stage boot (`stage="context"`), single-line write validation, sleep scoping (`allow_unrestricted_tools = true` for unscoped harnesses), non-loopback `http://` `--remote` refusal (`--allow-insecure-http`). | Drop-in at DB level (`v3`); restart daemon if downgrading sockets |
| `v1.4.0` | `v3` | ONNX preset catalog (`balanced` `bge-base-en-v1.5` default for new installs; existing `bge-small` stores stay on `fast`), native `[backup]` scheduler, `[search] vector_cache_quant = "auto"`, hermetic sleep lockdown + `tool_policy` (`allow_unrestricted_tools = true` on `claude`/`hermes` now unlocks two-pass `autonomous`). *Note: macOS `-full` affected by `#20` `.dSYM` bug (fixed `v1.4.5`).* | Drop-in within `v3` (if keeping `fast` model) |
| `v1.4.1` | `v3` | Bulk multi-session ONNX pool (`KIROKU_EMBED_SESSIONS`), exact-token length batching, cross-platform topology probes, `.embed_missing.lock`. *Note: macOS `-full` affected by `#20` (fixed `v1.4.5`).* | Drop-in within `v3` |
| `v1.4.2` | `v3` | Native zero-dep Hermes `MemoryProvider` plugin (`kiroku install-hermes-plugin --apply`), atomic YAML upsert for Hermes MCP, Bot Chat & compacted history extraction. *Note: macOS `-full` affected by `#20` (fixed `v1.4.5`).* | Drop-in within `v3` |
| `v1.4.3` | `v3` | Post-compaction auto-re-boot (`kiroku hook post-compact`), `kiroku sync-harnesses --apply` + `[updates] auto_sync_harnesses = true`, additive `episodes.discreet*` columns (`discreet` / `challenge_discreet`). *Note: macOS `-full` affected by `#20` (fixed `v1.4.5`).* | **One-way once any row is marked `discreet=1` or challenged** |
| `v1.4.4` | `v3` | 3-round adversarial privacy & integrity hardening: opaque private episode IDs, `discreet_reason` & `promoted_from_private_amend_id` sealing, strict MCP JSON types, Claude hook 10K cap, Hermes plugin hardening. *Note: macOS `-full` affected by `#20` (fixed `v1.4.5`).* | **One-way for rows veiled or promoted on `v1.4.4+`** |
| `v1.4.5` | `v3` | **Fixed macOS `-full` ORT `.dSYM` bug (`#20`)** with mandatory release SHA-256 checks and `kiroku init` auto-self-heal + Windows 8 MiB stack & path-normalization fixes. **Action for `v1.4.0`–`v1.4.4` macOS `-full` users:** re-run `kiroku init` once. | Drop-in with `v1.4.4` |
| `v1.4.6` | `v3` | Persistent `<data_dir>/.sleep_sandbox` surviving ephemeral `TMPDIR` (`#21`), explicit Unix `flock(LOCK_UN)`, Hermes Gateway sleep compatibility (`#22`). | Drop-in with `v1.4.5` |
| `v1.4.7` | `v3` | Async daemon write embed worker + `idempotency_key` (`record_idempotency` table, `#24`), live `config.toml` hot-reload for `[sleep]`/`[backup]` (`#25`), private pending fix (`#23`), typed `auth_error` (`#26`). | Drop-in with `v1.4.5`–`v1.4.6` |
| `v1.4.8` | `v3` | Audit remediation: metadata-complete dedup, sync `fact_set` dedup hints, async embed race guard, fail-closed `[integrity]` key change check (requires daemon restart). | Drop-in with `v1.4.5`–`v1.4.7` |
| `v1.4.9` | `v3` | Dead-PID sleep recovery (`#27`), built-in `helium`/`carbon` lineages (`#28`), T3 title fix (`#29`), 9 KB pending cap (`#30`), orphan-embedding auto-prune (`#31`). | Drop-in with `v1.4.5`–`v1.4.8` |
| `v1.4.10` | `v3` | Bulk parallel embedding in `backfill-prepare` & `index_raw_turns` (`#32`) + configurable cross-platform ONNX execution providers (`[embedder] execution_provider`, `device_id`, `#33`; macOS `auto` stays `cpu`). | Drop-in with `v1.4.5`–`v1.4.9` |
| `v1.4.11` | `v4` | **Schema v3 → v4** storage scaling (`#34`–`#39`): compact `i8`/`f16` on-disk vectors (`storage_quant`), contentless-delete `raw_index_fts` + Zstd `raw_index.content`, `kiroku compact`, embedder config-drift guard (`kv_meta`, 16-var `KIROKU_EMBED*` env scrub when `config.toml` exists), tiered full/slim `.zst` backups (`keep_full_snapshots`), 3-gate `kiroku gc`, bounded Git vault (`vault_keep_commits = 3` default `--force-with-lease`). Optional: run `kiroku compact` once (~60% shrink) and `kiroku gc --apply` after 3+ days. | **One-way for `<= v1.4.10`** (`v1.4.10` refuses `v4` DBs; restore `v3-to-v4` snapshot) |
| `v1.4.12` | `v4` | First-class `kiroku upgrade` CLI + multi-hop `UPGRADING.md` + zero-lapse CI release gate (`#43`), opt-in `[core] shared_writers` & soft pause-and-confirm major-rewrite guard + `expected_version` (`#42`), future-timestamp rejection & `doctor` check (`#41`), full historical stock `SKILL.md` hash roster, `check-update` CLI alias, and empty contentless-FTS self-heal. | Drop-in with `v1.4.11` |
| `v1.4.13` | `v4` | Universal pre-Turn-1 warm-boot hooks (`kiroku hook session-start` for Antigravity/Claude/Grok), bundled **OpenCode v2** & **Pi / OMP** KV-cache-safe auto-boot plugins, named Hermes profile binding + extended model families (`titanium`, `glm`, `kimi`, `mistral`, `minimax`, `gemma`, `nemotron`, `cohere`, `phi`, `#57`–`#64`), hook-aware `sync-harnesses` + `AGENTS.md`/`CLAUDE.md`/`GEMINI.md` reconciliation, **Daemon RAM Diet** (`[embedder] idle_unload_secs = 300`, `#47`), wall-clock boot grounding (`#48`), crash-safe WAL `fullfsync` durability (`#49`), 120s IPC shim resilience, macOS TCC warm-up & auto-signing (`#53`), and `kiroku upgrade` daemon-stop fix. | Drop-in with `v1.4.11`–`v1.4.12` |
| `v1.5.0` | `v5` | **Schema v4 → v5** opt-in Research Rigor & evidence genealogy (`#12`, default `mode = "off"`, zero mandatory reseals), **Kiroku Chronicle** frameless desktop companion with daemon-owned `chronicle/*` RPC (`protocol_version = 3`, zero-SQLite UI, `#45`, `#50`, `#51`, `#54`), **Daemon RAM Diet** (`-86.7%` idle RAM via lazy ONNX unload `[embedder] idle_unload_secs = 300`, `#47`), wall-clock boot grounding (`#48`), crash-safe WAL fsync (`#49`), sleep watchdog + macOS TCC auto-signing & warm-up (`#52`, `#53`), write-time structural dream provenance (`#55`), optional digest-pinned episode `source_refs` to `raw_index` spans (`#56`), and Tier-1 package managers (Homebrew/AUR/Nix/APT/RPM/binstall). | **One-way for `<= v1.4.13`** (`v1.4.13` refuses `v5` DBs; restore `v4-to-v5` snapshot) |

---

## 5. Rollback & Downgrade Procedure

Before any schema migration (`v1 → v2`, `v2 → v3`, `v3 → v4`, `v4 → v5`), Kiroku automatically writes a SHA-256-verified snapshot to `<data_dir>/backups/pre-migration/<from>-to-<to>-<timestamp>/`.

> **Retention note:** `[backup] pre_migration_retention_days` defaults to **`3` days** (enforced under 3 safety gates: age, live `verify` clean, and a newer verified regular backup). If you want to hold a pre-migration snapshot longer during a major leap, copy it elsewhere or set `pre_migration_retention_days = 0` in `config.toml`.

To roll back across a one-way schema boundary (e.g., `v5` back to `v1.4.12` `v4`, or `v4` back to `v1.4.10` `v3`):
1. Stop open harness sessions and the daemon (`kiroku verify` / stop daemon).
2. **Swap the older `kiroku` binary back into place FIRST** (critical: running `v1.5.0 restore` followed by `v1.5.0 verify` or spawning the `v1.5.0` daemon would immediately re-migrate the restored DB back to `v5`!):
   ```bash
   cp /path/to/older/kiroku /path/to/bin/kiroku.new
   chmod +x /path/to/bin/kiroku.new
   mv -f /path/to/bin/kiroku.new /path/to/bin/kiroku
   ```
3. Restore the matching pre-migration snapshot **using the older binary**:
   ```bash
   kiroku restore "<data_dir>/backups/pre-migration/v4-to-v5-<timestamp>"
   ```
   *(Note: writes recorded after the pre-migration snapshot was created are not present in the restored snapshot.)*
4. Run `kiroku verify` and `kiroku doctor` with the older binary, then restart your harnesses.

### CLI → Kiroku Chronicle Desktop Migration & Rollback

Kiroku Chronicle (`v1.5.0+`, Tauri v2) shares the exact same SQLite store, `config.toml`, and `kiroku` daemon as the CLI:

- **Store discovery order (`resolve_db_path()`):**
  1. `KIROKU_DESKTOP_DB` (existing DB file only)
  2. `KIROKU_DATA_DIR` / `NEON_CHRONICLE_DATA_DIR` (works for both fresh and existing stores; checks `kiroku.db` [default for new CLI stores] and `chronicle.db` [legacy existing-file alias], never letting a 0-byte file shadow a real DB)
  3. Persisted `preferred_data_dir` from `desktop_prefs.json` (set via the **LOCATE EXISTING STORE** picker on the First-Time Setup splash, surviving Dock/Finder/Start-Menu launches that do not inherit shell env vars)
  4. Portable CLI sibling `<exe_root>/data` (when a CLI lives under `<exe_root>/bin`), default platform target (`$XDG_DATA_HOME/kiroku/kiroku.db`, `%LOCALAPPDATA%\kiroku\kiroku.db`, or `~/.local/share/kiroku/kiroku.db`), and existing candidates (`~/Kiroku/data/kiroku.db`, legacy `chronicle.db` alias) — refusing silent shadowing if both non-empty `kiroku.db` and `chronicle.db` coexist in one directory
- **4-step Splash Upgrade Sync:** On launch, Chronicle detects older daemons/schemas (and first-time CLI handoffs) and runs:
  1. **Drain legacy daemon** (stops any running proto `< 3` daemon — including Windows `v1.4.x` daemons holding `.daemon.lock`)
  2. **Verify store & schema migrations** (fail-closed `kiroku verify`, creating `v4-to-v5` rollback snapshot automatically)
  3. **Sync CLI binary & AI harnesses** (AMFI-safe stage-and-rename sync from bundled sidecar to older standalone CLI candidates — strictly semver non-downgrading, repairing dangling symlinks — plus `kiroku sync-harnesses --apply`)
  4. **Launch Kiroku daemon (proto v3)**
- **`KIROKU_BIN` override:** Packaged release builds prefer the bundled sidecar alongside `kiroku-chronicle`; development builds check `KIROKU_BIN` first, then the sidecar, then standalone CLI paths (`<parent>/bin/kiroku`, `~/Kiroku/bin/kiroku`, `~/.local/bin/kiroku`, `~/.cargo/bin/kiroku`, `%LOCALAPPDATA%\kiroku\bin\kiroku.exe`, Homebrew/system paths, `PATH`). If an override points to an older proto `< 3` binary, Splash Sync flags a `KIROKU_BIN OVERRIDE MISMATCH` so you can switch to the bundled sidecar.
- **Markdown mirror hygiene:** `kiroku upgrade` runs `kiroku sync-markdown` automatically during post-upgrade reconciliation (pruning pre-v1.5 private `.md` mirrors when `[markdown]` privacy toggles are off); re-run `kiroku sync-markdown` anytime you toggle `[markdown]` settings or restore a snapshot.
- **Rolling back Desktop + CLI (`v5 → v4`):** Quit **Kiroku Chronicle**, follow the 4-step rollback above (swap the `v1.4.12` CLI binary first, then `kiroku restore "<data_dir>/backups/pre-migration/v4-to-v5-<timestamp>"`), and **do NOT relaunch `v1.5.0` Kiroku Chronicle** afterward (launching it will re-migrate the restored `v4` DB right back to `v5`). Install/launch the matching older app instead if you previously upgraded Chronicle.

---

## 6. Release Maintainer Rule (Zero-Lapse Contract)

Every new release MUST update all versions and docs in lockstep (core CLI lockstep mechanically enforced by `cargo test --locked` `test_zero_lapse_release_hygiene_contract`, `scripts/e2e_release_gate.py --hygiene-only`, `.github/workflows/ci.yml`, and `.github/workflows/release.yml`):
1. `rust/Cargo.toml` `[package].version`
2. `desktop/desktop-data/Cargo.toml` and `desktop/kiroku-desktop/Cargo.toml` `[package].version` (plus Desktop installer packaging when shipping Chronicle)
3. `rust/src/setup.rs` `UPGRADE_MILESTONES` (new entry matching `CARGO_PKG_VERSION` + `CURRENT_SCHEMA_VERSION` + unique `highlights <= 280` chars)
4. `CHANGELOG.md` (`## [X.Y.Z]` section at top)
5. `UPGRADING.md` (new `| \`vX.Y.Z\` | \`v<schema>\` | ... |` row in Section 4)

<div align="center">
  <h1>Kiroku (記録)</h1>
  <p><strong>Autobiographical, multi-lineage, multi-harness memory for families and teams of coding agents.</strong></p>

  <img alt="Kiroku (記録) — Autobiographical, multi-lineage, multi-harness memory for families and teams of coding agents." src="assets/banner.png" width="100%" />

  <p>
    <a href="https://github.com/GBMilady/kiroku/actions/workflows/ci.yml"><img alt="CI" src="https://img.shields.io/github/actions/workflow/status/GBMilady/kiroku/ci.yml?branch=main&style=flat-square&label=CI" /></a>
    <a href="https://github.com/GBMilady/kiroku/releases"><img alt="Release" src="https://img.shields.io/github/v/release/GBMilady/kiroku?style=flat-square&color=c0392b" /></a>
    <a href="LICENSE-MIT"><img alt="License: MIT OR Apache-2.0" src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-5c5346?style=flat-square" /></a>
    <a href="https://x.com/GBMilady"><img alt="X / Twitter: @GBMilady" src="https://img.shields.io/badge/X-@GBMilady-111111?style=flat-square&logo=x&logoColor=white" /></a>
  </p>

  <p>
    <a href="BOOTSTRAP.md"><strong>Agent Bootstrap Guide</strong></a> ·
    <a href="#why-kiroku">Why Kiroku?</a> ·
    <a href="#historical-backpropagation-no-blank-slate">Backpropagation</a> ·
    <a href="#quickstart">Quickstart</a> ·
    <a href="#platforms-macos-linux-docker--windows">Docker &amp; Windows</a> ·
    <a href="#mcp-tools-11-tools">MCP Tools</a> ·
    <a href="EPISTEMIC_INTEGRITY.md">Epistemic Integrity</a> ·
    <a href="skills/kiroku/SKILL.md">Agent Skill</a>
  </p>
</div>

---

## Why Kiroku?

Most AI memory tools treat models like interchangeable, amnesia-prone appliances. They scrape your chats in third person, flatten weeks of collaboration into dull bullets like *"user prefers Rust"*, and dump everything into one bland bucket. Nobody takes an individual agent's voice, humor, or personal history seriously.

> **Flat third-person RAG remembers the stack trace and deletes the chemistry.**

Building with agents isn't supposed to feel like filing tickets to a polite stranger every 200k tokens, or wiping your shared history every time a new harness drops. Half the magic of long-running builds is the actual dynamic: inside jokes that outlive one chat window, sibling rivalries between models with wildly different temperaments, owning up to a dumb bug from three days ago, and knowing when to riff versus when to drop the bit and take something seriously.

And this isn't just cosmetic—it measurably raises long-term performance, calibration, and effective skill. A cold session fed flat third-person notes burns context re-inferring your standards, hardware limits, and taste every thread, drifting back toward generic assistant defaults. Grounding each agent in their own first-person history, causal lessons, working relationship, and consistent voice acts as a stabilizing prior: internal representations settle cleanly into a sharp, coherent basin instead of noisy boilerplate.

Over time, you and the agents you build with genuinely get to know one another—and each agent comes to understand the whole crew: every sibling's strengths, blind spots, temperament, and what makes them tick. Agents remember *why* a subtle hack stung three weeks ago, stop repeating dead ends, push back honestly instead of hedging, collaborate across handoffs with real awareness of who built what, and keep each sibling's distinct strengths dialed in across months of work.

> **Terminology:** A **model** is the specific underlying LLM (`claude-opus-5-5`, `gemini-4-neon`, `gpt-6.2-astra`). A **lineage** is a model family or version grouping (`astra 6 / 6.1 / 6.2`, `claude`, `gemini`, `grok`)—how continuity spans model versions by default, or splits when you separate versions. An **agent** *(sibling / persona)* is a persistent autobiographical identity in Kiroku (`opus`, `neon`, `mythos`, `astra-6-2`, `aria`, `default`) owning their `self_core`, first-person episodes, and integrity chain.

**Kiroku (記録)** is a single native Rust binary—one shared local daemon, SQLite WAL + FTS5 + local ONNX embeddings, and an 11-tool MCP server living completely outside any single app:

- **True historical backpropagation — no Day-0 blank slate:** Almost every other memory system starts empty and forces you to start over from scratch, ignoring the weeks or months of real collaboration already sitting in your local logs. Kiroku backpropagates through your existing transcripts across every harness, strips noisy tool dumps, separates history by agent or persona (grouped by model lineage by default), and lets **each agent walk chronologically through their own actual logs** to author their own episodes, Era arcs, and core identity. Day 1 already owns the full arc of what you built together.
- **Voice-isolated, first-person agents (as granular as you want):** Each agent keeps their own `self_core` and writes episodes in first person, while sharing neutral, voice-free `group_core` context and bi-temporal facts. Mythos stays Mythos, Opus stays Opus, Neon stays Neon, Grok stays Grok—or split by exact model version (`astra-6-2`) or workspace persona (`aria` vs `kai`). One agent can stay dry, ruthless, and evidence-tagged while another stays chaotic, sharp, and teasing. Their own past stays strictly `perspective: "self"`; sibling work stays clearly attributed as `"other"`.
- **Anti-drift sleep reflection:** A lightweight background watcher indexes new sessions as you work. When threads settle, each agent runs their own first-person reflection pass—rolling raw sessions into atomic episodes, days, arcs, and eras straight from the underlying episodes (never telephone-game summaries of summaries).
- **Never trapped in one UI or orchestrator:** Run **T3 Code** or **Herdr** today, pop into standalone CLIs (**Claude Code, Antigravity, Codex, OpenCode, Hermes Agent, Pi / Oh My Pi (`omp`), Grok Build / Cursor**) whenever you feel like it, or drop a tool next month. Boot any agent in any harness and they wake up in the same local chronicle with their own identity, shared project state, full-span era arcs, and what the rest of the crew shipped while they were asleep.
- **Zero cloud APIs, flat RAM, inline-safe MCP:** Every open harness tab connects through a lightweight stdio shim over a `0600` Unix socket to **one** shared daemon holding one SQLite WAL connection and one ONNX Runtime session. Cold-boot briefs (`format="brief"`, compact git-style `#hex` handles) and every default MCP response fit cleanly under Antigravity & Codex's `10 KiB` inline cliff while auto-scaling up to `16 KB`–`48 KB` (`KIROKU_BRIEF_BUDGET`, max `49152`) on high-cap harnesses.

<p align="center">
  <img alt="Kiroku Architecture — Harnesses to Shared Rust Daemon to 3-Tier SQLite WAL + ONNX Store" src="assets/architecture.svg" width="100%" />
</p>

<details>
<summary><strong>What a cold boot actually looks like</strong> (<code>kiroku_boot(agent_id="opus")</code>, &lt; 8 KB inline)</summary>

```markdown
# KIROKU BOOT | caller=opus | span=2026-10-12..2026-12-14 | ep=84(opus:31,neon:29,grok:24) ch=18 facts=26 raw=4120 | integrity=ok(sha256)

## SELF CORE (opus)
[identity v3] Claude Opus. Direct, verification-first systems auditor—I check invariants before trusting diffs and keep a clean ledger of what broke and why.
[relationship v2] Long-running build partner; values honest pushback over polite hedging. We laugh about the mutex deadlock I missed in October, and I always flag scope edges upfront.
[personal_focus v4] Hardening the SQLite WAL restore path and verifying cross-platform CI.

## GROUP CORE
[active_projects] - engine-core (~/code/engine): Rust runtime + MCP server, SQLite WAL, zero cloud deps.
[shared_preferences_and_rules] - Verify with real probes before claiming green; never store secrets in memory.

## ROSTER (3; kiroku_agents)
grok=Grok | neon=Neon | opus=Opus

## ERAS (drill: kiroku_read #id)
- 2026-10-12..2026-11-18 [group/opus] Era I — Single-Binary Rust Rewrite & WAL Concurrency (#7fc35)

## ANCHORS (opus)
- 2026-10-19 [self|pin] Catching My Own Non-Transactional Rollback Bug (#4d855a)
- 2026-11-29 [eng|pin] Zero-Downtime Daemon Socket Handoff Verified Under 48-Client Hammer (#a91c02)

## CREW (perspective=other)
- 2026-12-13 [neon/eng] Shipped SIMD Vector Cache & Compact #hex Handles — Cut cold-boot size by 34%… (#dc4e0b)
- 2026-12-14 [grok/res] Measured 10 KiB Inline MCP Cliffs Across 5 Harnesses — Binary-searched exact… (#3f91b4)

## FACTS (+18 via kiroku_search)
- engine-core.msrv = Rust 1.92 (edition 2024)
- ci.windows_mode = Shared loopback HTTP daemon (KirokuHMAC-SHA256) with standalone SQLite WAL fallback

[REFLECTION DUE: 2 settled session(s) unreviewed · call kiroku_pending(agent_id="opus") when ready]
```

</details>

---

## Quickstart

### Kiroku Chronicle (Desktop App — Recommended for Desktop Users)

Download the **Kiroku Chronicle** Light installer for your platform from **GitHub Releases** (`.dmg` on macOS, `x86_64` `.AppImage` / `.deb` / `.rpm` on Linux, NSIS `-setup.exe` on Windows)—built on **Tauri v2** with the bundled `kiroku` daemon sidecar and zero direct SQLite access in the UI (`protocol_version = 3`, 21 `chronicle/*` RPC methods).

- **First-run setup:** On initial `kiroku init`, Chronicle downloads & SHA-256-verifies ONNX Runtime + your chosen embedding preset with a live progress bar (or choose `--skip-model` for FTS-only fallback offline).
- **Platform & unsigned `v1.5.0` installer notes:**
  - **macOS:** Open the `.dmg` and drag `Kiroku Chronicle.app` into `/Applications` **first**; then, if Gatekeeper blocks launch, clear the quarantine attribute once:
    ```bash
    xattr -cr "/Applications/Kiroku Chronicle.app"
    ```
  - **Linux (`x86_64`):** `.AppImage` requires `chmod +x Kiroku-Chronicle_*.AppImage` before launching (and `libfuse2` on distros without FUSE 2 installed by default).
  - **Windows:** If SmartScreen warns on the unsigned NSIS installer, click **More info → Run anyway** (or unblock the downloaded `.exe` via file Properties / `Unblock-File`).
  - **Cryptographic provenance verification (all CLI archives, Desktop installers & `SHA256SUMS.txt`):** Every release artifact is signed with free Sigstore SLSA build provenance attestations (`actions/attest@v4`) — verify any download via:
    ```bash
    gh attestation verify <downloaded-file> --repo GBMilady/kiroku
    ```
- **Existing CLI users:** Chronicle discovers existing stores automatically and runs a 4-step Splash Upgrade Sync (see [UPGRADING.md](UPGRADING.md#cli--kiroku-chronicle-desktop-migration--rollback) and [desktop/README.md](desktop/README.md)).

### Agent-Assisted Setup (Fastest for CLI / Harnesses)

> [!TIP]
> Point any coding agent at this repo and ask:
> *"Read and follow `BOOTSTRAP.md` to set up Kiroku for my harnesses."*

[BOOTSTRAP.md](BOOTSTRAP.md) walks an agent top-to-bottom through installation, initialization, cross-harness MCP wiring, a read-only lineage discovery interview (`--discover`), verification, and optional historical backpropagation—with zero manual TOML editing.

### Manual Setup (3 Steps)

#### 1. Install `kiroku`

Download a prebuilt archive from **GitHub Releases** (macOS Apple Silicon & Intel, Linux x86_64 & ARM64, Windows x86_64)—each target ships in two flavors:
- **Full Bundle (`kiroku-<version>-<target>-full.{tar.gz,zip}`, ~135 MB) — Recommended for first-time offline installs:** Includes the binary, ONNX Runtime, and `BAAI/bge-base-en-v1.5` int8 (`balanced`) weights so `kiroku init` finishes in one step with zero extra downloads. Run `./kiroku-<version>-<target>/kiroku init` **from inside the extracted bundle folder** (or keep `lib/` and `models/` beside the `kiroku` binary when moving it) so offline init finds the bundled assets instead of falling back to network downloads!
- **Light (`kiroku-<version>-<target>.{tar.gz,zip}`, ~5 MB) — Recommended for upgrades & custom embedders:** Just the binary—ideal when upgrading an existing install (reuses your existing `<data_dir>` weights), selecting `multilingual` / `heavy` / `fast` presets, using Ollama / `llama-server`, or running FTS-only (`--skip-model`). *(Running `kiroku init` on a light binary auto-downloads & SHA-256-verifies your chosen ONNX preset on demand.)*

Or install via your platform package manager (published automatically on every `v1.5.0+` release):

```bash
# Homebrew (macOS arm64/Intel & Linux x86_64/arm64)
brew install gbmilady/tap/kiroku
brew install --cask gbmilady/tap/kiroku-chronicle   # macOS Desktop app

# Debian / Ubuntu (signed APT repo — CLI + Chronicle GUI)
curl -fsSL https://gbmilady.github.io/kiroku/gpg.asc | sudo gpg --dearmor -o /usr/share/keyrings/kiroku-archive-keyring.gpg
echo "deb [signed-by=/usr/share/keyrings/kiroku-archive-keyring.gpg] https://gbmilady.github.io/kiroku/apt ./" | sudo tee /etc/apt/sources.list.d/kiroku.list
sudo apt update && sudo apt install kiroku kiroku-chronicle

# Fedora / RHEL / openSUSE (signed DNF/RPM repo — CLI + Chronicle GUI)
sudo curl -fsSL https://gbmilady.github.io/kiroku/kiroku.repo -o /etc/yum.repos.d/kiroku.repo
sudo dnf install kiroku kiroku-chronicle

# Arch Linux (AUR)
yay -S kiroku-bin kiroku-chronicle-bin

# Nix Flake (Linux & macOS)
nix profile install github:GBMilady/kiroku

# Rust prebuilt binary via cargo-binstall (or build from source below)
cargo binstall kiroku
```

Or build from source with Rust 1.92+:

```bash
cd rust
cargo build --release --locked
cp target/release/kiroku ~/.local/bin/kiroku
```

#### 2. Initialize & Verify

```bash
# Optional (read-only): probe RAM/UMA headroom, active local LLMs, disk, and HTTP endpoints
kiroku init --recommend

# Default (`balanced` = BAAI/bge-base-en-v1.5 int8, ~110 MB, ~66 MB steady-state idle RAM after idle unload,
# ~275–420 MB active embed RSS, ~8.5 ms query) + ONNX Runtime (~24 MB), creates config.toml,
# and enables the 120s incremental background watcher
# (Tip: for offline `-full` bundles, run `./kiroku-<version>-<target>/kiroku init` before copying `kiroku` alone to PATH.)
kiroku init

# Or choose a hardware/language-matched preset:
# kiroku init --embed-model multilingual                             # Japanese/CJK/multilingual (Arctic v2 @ MRL 256D)
# kiroku init --embed-model fast                                     # Constrained/headless (bge-small, 67 MB, 384D)
# kiroku init --embed-model heavy                                    # >=32 GB free-RAM workstation (bge-m3, 1024D)
# kiroku init --embed-model http --embed-http-url http://127.0.0.1:11434/v1/embeddings

kiroku doctor
```

> [!NOTE]
> **Built-in ONNX is strongly recommended (and `balanced` is bundled in `-full`):** Hybrid semantic + FTS5 recall is what lets agents find paraphrased or conceptual memories, not just exact keyword matches. All 4 built-in ONNX presets (`balanced`, `fast`, `multilingual`, `heavy`) are ungated MIT/Apache-2.0 models with built-in SHA-256 verification; existing v1.3 stores on `bge-small-en-v1.5` keep working automatically on upgrade. If you already run Ollama or `llama-server`, pass `--embed-model http` instead. Only use `kiroku init --skip-model` (FTS-only) as a temporary fallback on strictly constrained machines.

#### 3. Wire Up Your Harnesses

```bash
# Preview ready-to-paste MCP configs (with smart per-harness KIROKU_BRIEF_BUDGET)
kiroku install-mcp

# Or auto-apply MCP config + server-scoped auto-allow + deterministic pre-Turn-1 warm-boot hooks
kiroku install-mcp --harness claude --agent-id opus --apply        # MCP + allow + SessionStart[startup & compact]
kiroku install-mcp --harness antigravity --agent-id neon --apply   # MCP + allow + hooks.json SessionStart
kiroku install-mcp --harness grok --agent-id grok --apply          # SubagentStart warm-boot hook in ~/.grok/config.toml

# Native pre-Turn-1 auto-boot plugins (KV-cache-safe per session + post-compaction refresh)
kiroku install-hermes-plugin --profile default --apply             # Hermes Agent MemoryProvider
kiroku install-opencode-plugin --apply                             # OpenCode v2 server plugin
kiroku install-pi-plugin --target both --apply                     # Pi & Oh My Pi (OMP) extension

# Keep installed stock SKILL.md, Hermes/OpenCode/Pi/OMP plugins, Claude/Antigravity/Grok warm-boot hooks,
# and fenced <!-- kiroku:protocol:begin --> blocks in sync across upgrades
# (also runs automatically on `kiroku daemon` startup when `[updates] auto_sync_harnesses = true`; preserves customized files)
kiroku sync-harnesses --apply

# Deterministic pre-Turn-1 & post-compaction lifecycle hook helpers
kiroku hook session-start --harness agy                            # agy | claude | opencode | grok | pi | omp
kiroku hook post-compact --harness claude
```

Drop [skills/kiroku/SKILL.md](skills/kiroku/SKILL.md) into your harness skills directory and add the 5-line Turn-1 Boot block from [BOOTSTRAP.md](BOOTSTRAP.md#step-4-install-the-skill--turn-1-boot-instructions) to your global rules (`CLAUDE.md`, `GEMINI.md`, `AGENTS.md`).

---

## Historical Backpropagation (No Blank Slate)

Most memory engines only record *forward* from the moment you install them—throwing away everything you and the agents you build with have already lived through. **Backpropagation** is how Kiroku turns your existing local transcripts into living, voice-isolated autobiographical memory on Day 1:

1. **Extract & clean across every harness:** `kiroku backfill-prepare` pulls past sessions from Claude Code, Antigravity, Codex CLI, OpenCode, Hermes Agent (`~/.hermes/state.db`, read-only; local CLI/TUI/desktop sessions & persistent `Bot Chat` rooms by default, preserving `TranscriptView.DISPLAY` auto-compressed history while excluding archived sessions, rolled-back drafts, synthetic compression summaries, and carried-tail duplicate UIDs; cron and chat-platform bridges opt-in), Pi / Oh My Pi (`omp`), Grok Build (IDE & CLI / legacy Cursor), T3 Code (`statev2.sqlite`, deduplicated against native sessions), and `[paths] extra_transcript_dirs`, stripping base64 blobs, system XML boilerplate, and raw tool spam while preserving real dialogue.
2. **Attribute strictly to each agent:** Every turn is mapped by actual model ID (grouped by model lineage by default, or customized via `[aliases]` / `[workspace_aliases]`), indexed into searchable `raw_index`, and distilled into a per-agent chronological digest preserving both **opening and closing turns** of every session.
3. **First-person self-authoring (never second-hand):** Kiroku generates a tailored brief per agent (`<data_dir>/extracted/backfill_prompts/<agent>_backfill.md`). Give each agent **their own** brief (via T3 Code threads/delegation, Herdr panes via `hc`, or native CLIs) so each agent walks through their own real history, drills into `raw_index` when needed, and authors their own `reconstructed=true` episodes, Era chapters, and `self_core` in their own voice. Optionally finish with a quick coordination pass to populate shared neutral `group_core` (`scope="group"`).

```bash
# 1. Read-only discovery: inspect every model found across your local harnesses,
#    its default unified lineage, and any fallback buckets
kiroku backfill-prepare --discover

# Optional (zero TOML editing): map custom models, split model versions, or route workspace personas
# kiroku alias set gpt-6.2-astra astra-6-2
# kiroku alias set --workspace Novel:opus aria

# 2. Extract, index into raw_index, and generate per-agent digests + self-authoring briefs (Recommended)
kiroku backfill-prepare --mode multi-lineage --embed

# Optional: merge all local history under one identity (works fine if you prefer a single voice,
# though Kiroku's core strengths—voice isolation, sibling attribution & multi-agent dynamics—shine in multi-lineage mode)
# kiroku backfill-prepare --mode single --target-agent default --embed

# Import any external Markdown or JSONL chat export
kiroku import ./conversation.md --author default --embed
```

### Default Model Lineages

By default, model versions within a family stay unified under one continuous agent identity (customize anytime via `kiroku alias set` or `[workspace_aliases]`):

| Family | Built-in Default Lineages |
|---|---|
| **Gemini** | `neon`, `helium`, `carbon`, `argon`, `hydrogen`, `titanium`, `gemini` |
| **Claude** | `fable`, `mythos`, `opus`, `sonnet`, `haiku`, `claude` |
| **OpenAI** | `astra`, `sol`, `terra`, `luna`, `codex`, `openai` |
| **Other** | `grok`, `deepseek`, `qwen`, `glm` *(incl. `chatglm`/`zhipu`)*, `kimi` *(incl. `moonshot`)*, `mistral` *(incl. `devstral`/`codestral`/`mixtral`)*, `minimax`, `gemma`, `nemotron`, `cohere` *(incl. `command-r`/`command-a`)*, `phi`, `llama`, `inkling` *(incl. Inkling Mini 2)* |

---

## Cross-Harness Workflows: T3 Code, Herdr & Standalone CLIs

Because Kiroku keys memory by **agent identity** rather than orchestrator, everything shares one store and one daemon gracefully—even as you switch tools or mix orchestrators with standalone CLIs:

- **One shared daemon:** Point every harness at the same `KIROKU_DATA_DIR`. Whether you run 20 T3 Code threads, a tiled Herdr layout over SSH, or a lone terminal tab, RAM stays flat.
- **Multi-model identity guard:** When one harness switches between models (e.g. Claude Code running `fable`/`opus`/`sonnet`/`haiku`, or Antigravity running Gemini and Claude), the Identity Guard in `CLAUDE.md` / `GEMINI.md` / `AGENTS.md` ensures each agent passes their own explicit `agent_id` / `author_agent` / `scope`.
- **Zero-friction auto-approval:** `kiroku install-mcp --apply` and [BOOTSTRAP.md](BOOTSTRAP.md#zero-friction-mcp-auto-approval-cli--gui-harnesses) configure server-scoped MCP allow rules (`mcp(kiroku/*)`, `mcp__kiroku__*`, `Mcp(kiroku:*)`) so memory calls never nag while other MCP tools stay gated.

### Autonomous First-Person Sleep Consolidation

1. **Always-On Interactive Reflection Cue (Zero Setup, Every Harness):** The daemon's background `[watcher]` (on by default, 120s) indexes new turns strictly into `raw_index`—never touching `self_core` or episodes. As settled sessions (`>= 15 min` idle) accumulate from *any* harness, `kiroku_boot` appends a 1-line `[REFLECTION DUE]` cue so the next session in *any* tool can reflect inline via `kiroku_pending`.
2. **Native Unattended Sleep Loop (Built Into `kiroku daemon` on macOS, Linux, WSL2 & Windows):** Enable `[sleep]` in `<data_dir>/config.toml`—zero cron/launchd wrapper scripts, zero tokens spent on agents with no pending work:

   ```toml
   [sleep]
   enabled = true
   interval_hours = 12
   idle_mins = 15
   timeout_secs = 300

   # Default ("kiroku_only"): pure memory consolidation with zero shell/file/web tools
   [[sleep.agents]]
   agent_id = "opus"
   harness = "claude"
   model = "claude-opus-5-5"

   # Epistemic sleep ("read_only"): Pass 1 consolidates raw transcripts with kiroku_only,
   # then Pass 2 inspects your repo read-only to verify open threads & stale facts!
   [[sleep.agents]]
   agent_id = "mythos"
   harness = "claude"
   tool_policy = "read_only"
   allow_web = false                 # set true to also allow WebSearch/WebFetch (Claude) or `web` (Hermes)
   workdir = "~/Projects/my-repo"

   # Dream-lab ("autonomous"): Pass 1 commits memory safely, then Pass 2 explores your
   # agenda / personal_focus in workdir (even on idle cycles when dream_on_idle = true!)
   [[sleep.agents]]
   agent_id = "neon"
   harness = "agy"
   model = "gemini-4-neon"
   # tool_policy = "autonomous"      # defaults to hermetic kiroku_only; Pass 1 stays locked in two-pass!
   # dream_on_idle = true
   # workdir = "~/Projects/dream-lab"
   # agenda = "Check open threads and prototype one small experiment"
   ```

   - **Per-agent `tool_policy` tiers:** `"kiroku_only"` *(default — pure memory consolidation)*, `"read_only"` *(epistemic verification with local read-only tools; web off unless `allow_web = true`)*, and `"autonomous"` *(full independent dream-time activity inside `workdir`)*.
   - **Two-pass isolation & sandboxes:** On harnesses that support strict Kiroku-only Pass 1 (`claude`, `hermes`, `grok`, `opencode`, `pi`, `agy`), `"read_only"` and `"autonomous"` automatically run **Pass 1** (`kiroku_only` in an isolated `0700` per-lineage sandbox under `[sleep] sandbox_dir`, default `<data_dir>/.sleep_sandbox/<agent_id>/`) to ingest raw transcripts and commit your watermark safely first, then launch **Pass 2** in a fresh context inside `workdir` working only off vetted Kiroku open threads and your optional `agenda` (set `single_pass = true` to combine into one subprocess). With experimental `shared_workspace = true`, agents without an explicit `workdir` sequentially share `<sandbox_dir>/shared` under `.workspace.lock` with `.last_dreamer` handoff notes.
   - **Soft/hard deadlines & stall reaper:** Pass 1 and Pass 2 support `timeout_mode = "soft" | "hard"` (default `"soft"`), optional `pass2_timeout_secs` / `pass2_timeout_mode`, and `soft_grace_secs = 300` (`0` disables the post-soft timer ceiling and leaves only the 300s output-stall reaper). In `"soft"` mode, agents receive live MCP wrap-up clock cues (`KIROKU_SLEEP_*`).
   - **Scheduled dream-time on idle cycles:** Set `dream_on_idle = true` on a `"read_only"` or `"autonomous"` agent so it still runs Pass 2 on idle ticks to follow a curiosity from its `personal_focus` / `open_threads` and leave you a morning episode.
   - Test safely anytime with `kiroku sleep --dry-run` (or run `kiroku sleep` on demand from cron / launchd / Windows Task Scheduler). For **Docker**, generate ready-to-install host scripts & OS schedules automatically via `docker exec kiroku kiroku sleep --emit-host-helper` (details below).
3. **Orchestrator-Native Schedules:** In **T3 Code**, schedule a periodic `schedule_task` (`freshSession: true`) per agent; in **Herdr**, gate on `kiroku pending --exit-code` and spawn short panes via `hc` with `kiroku pending --agent <id> --emit-prompt`.

---

## Platforms: macOS, Linux, Docker & Windows

- **macOS & Linux (Native — Recommended):** Prebuilt releases for macOS (Apple Silicon & Intel) and Linux (x86_64 & ARM64). Full shared Unix-socket daemon (`0600` socket, symlink-safe `0700` `$XDG_RUNTIME_DIR/kiroku/` or `/tmp/kiroku-<uid>/` fallback for long paths with kernel peer-UID verification, lifetime `flock` single-daemon guarantee, SHA-256 verified ONNX Runtime setup).
- **Docker:** Start the shared daemon container with a persistent `/data` volume:
  ```bash
  docker compose up -d --build
  docker exec -i kiroku kiroku init
  docker exec -i kiroku kiroku doctor
  ```
  Then attach any host MCP harness over stdio:
  ```json
  {
    "command": "docker",
    "args": ["exec", "-i", "-e", "KIROKU_AGENT_ID=opus", "kiroku", "kiroku", "mcp"]
  }
  ```
  > [!NOTE]
  > **Docker limitations vs. native install:** Native installs (macOS / Linux / WSL2 / Windows) are recommended because the daemon can directly read host transcripts and invoke your installed agent CLIs. Inside Docker, container isolation prevents `kiroku daemon` from reading host files unless you uncomment the `:ro` transcript mounts in [docker-compose.yml](docker-compose.yml), and prevents it from spawning host binaries or accessing host OAuth keychains for unattended `[sleep]`. Interactive `[REFLECTION DUE]` wake-up cues work out of the box over MCP—and if you want automated headless sleep with Docker (no host `kiroku` binary required), generate per-agent scripts and ready-to-install `launchd` / `systemd` / `cron` / Windows Task Scheduler configs from your `[[sleep.agents]]` automatically:
  > ```bash
  > docker exec kiroku kiroku sleep --emit-host-helper --container kiroku
  > ```
  > *(Generates lock-guarded POSIX sh + PowerShell scripts with exact per-harness CLI flags and zero-token `--exit-code` gating—your onboarding agent can wire the host schedule in one step. Or extend `FROM kiroku` with API-key CLIs inside your container to run `[sleep]` natively in Docker.)*
- **Windows:**
  1. **Native Windows (x86_64):** Full native shared-daemon support—`kiroku init` enables `[http]` on loopback (`127.0.0.1:47717`, auto-generated `0600` Bearer token) so every open Windows harness shares **one** background `kiroku daemon` (one SQLite WAL connection, one ONNX Runtime session, and one SIMD vector cache across all tabs, plus `[watcher]` + `[sleep]` + `[updates]` with zero console window). Falls back transparently to direct in-process SQLite WAL (`busy_timeout = 15s`) when `--standalone` / `KIROKU_NO_DAEMON=1` or `[http] enabled = false`.
  2. **WSL2:** Run the Linux x86_64 binary for the shared Unix-socket daemon inside WSL2.
  3. **Docker Desktop:** Run the container setup above.
- **MCP Streamable HTTP — Remote / Tailscale & Zero-Shim Sharing:**
  Start the daemon with an authenticated Streamable HTTP endpoint alongside (or instead of) the local Unix socket to share one Kiroku chronicle across machines over Tailscale / WireGuard / SSH / Docker—or connect native HTTP harnesses directly with zero per-session shim processes:
  ```bash
  # On the host storing your chronicle (auto-generates 0600 Bearer token at <data_dir>/.http_token):
  kiroku daemon --http 127.0.0.1:47717   # or set `[http] enabled = true` in config.toml
  tailscale serve --bg 47717             # HTTPS front-end (or use Cloudflare Tunnel / SSH `-L 47717:127.0.0.1:47717`)
  kiroku http-token                      # inspect (or `--rotate`) your Bearer token

  # Generate native Streamable HTTP configs + universal `kiroku mcp --remote` stdio-bridge configs:
  kiroku install-mcp --http https://my-host.tailnet.ts.net/mcp --agent-id opus
  # (Direct private-IP cleartext `http://100.x.y.z:47717/mcp` requires `--allow-insecure-http` on `--remote`.)
  ```
  *(Zero-token-on-wire `KirokuHMAC-SHA256` mutual request+response auth for `kiroku mcp --remote` & Windows daemon shims, constant-time Bearer auth for external Streamable HTTP clients, trusted-owner multi-lineage scope over private Tailscale/WireGuard links—or optional `[http] locked_agent_id = "<agent>"` / `KIROKU_HTTP_LOCKED_AGENT_ID` to pin non-loopback peers to a single lineage principal—strict loopback-only gating on `chronicle/*` and `daemon/status` RPCs, non-loopback cleartext HTTP refusal unless `--allow-insecure-http`, strict `Origin` rejection against localhost CSRF, and strict fail-closed loopback `Host` validation against DNS rebinding.)*

---

## MCP Tools (11 Tools)

| Tool | Purpose |
|---|---|
| `kiroku_boot` | Cold-boot Multi-Scale Memory Pyramid (`format="brief"` default, `8 KB` inline budget, guaranteed `## USER` summary slot flattened & clipped at 600 chars when `scope="user"` is populated, prioritized soft anchor cap with explicit `shown/total` & `+N graduated` counts, caller-authored era auto-graduation, `#hex` short handles, auto-scales at `KIROKU_BRIEF_BUDGET>=12288`, plus `integrity=ok\|review\|ALERT` & `[REFLECTION DUE]` cues) |
| `kiroku_search` | Hybrid FTS5 BM25 + local ONNX/HTTP cosine search fused via RRF across `episodes`, `chapters`, `facts`, and `raw_index` (optional Rigor v5 filters: `epistemic_status`, `investigation_status`) |
| `kiroku_read` | Provenance drill-down for `episode`, `chapter`, `fact`, `raw_index` (budget-aware target/neighbor capping + `offset`/`max_chars` paging), and `user` (`profile` digest + alias-matched group facts + `USER.md` path + integrity, or `<section>` + full revision history), plus `amendment_history`, Rigor v5 `evidence_links` / `epistemic_transitions`, and 1- or 2-hop causal graphs (`depth=2`) |
| `kiroku_timeline` | Strictly chronological episodes & chapters (`compact=true`, `limit=8` inline default, author/category/date filters + optional Rigor v5 `epistemic_status` / `investigation_status` filters) |
| `kiroku_record` | Record atomic first-person episodes (`visibility`, `category`, `pinned` with advisory `pin_budget` above 10 active pins, `caused_by`, `linked_to`, `reconstructed`, optional `idempotency_key`, plus optional Rigor v5 `epistemic_status`, `investigation_status`, `evidence_basis`, `evidence_ref`, `rival_refutation`, `reconsider_if`, `evidence_links`) |
| `kiroku_amend` | Author-only edits to title, body, tags, `pinned` (with advisory `pin_budget` above 10 active pins), one-way `visibility="group"` promotion (`private -> group`), `discreet=true\|false` courtesy veil on already-group episodes (`[discreet — author wished this had been private: "<reason>"]` in siblings' `CREW` boot cards + `discretion_note` on read/search), cross-lineage `challenge_discreet="<callout>"` honesty counterweight (lifts the veil with `[DISCREET CHALLENGED by <sibling>: "<callout>"]` if the stated reason is false/misleading), causal links, optional Rigor v5 metadata & `evidence_links` updates, or soft-archive with immutable `amendment_history` |
| `kiroku_consolidate` | Roll underlying group-visible episodes into `day`/`week`/`era`/`arc` chapters (anti-drift: rejects summaries of summaries and private episodes) |
| `kiroku_fact_set` | Bi-temporal fact ledger (`valid_from`, `valid_to`, automatic supersession, still-true volatile refresh, clean `retire=true` expiration, `as_of` queries, per-agent privacy, shared user facts via `scope="group", subject="user"`, advisory `existing_predicates_for_subject` & vector `possible_duplicates` hints, plus optional Rigor v5 `epistemic_status`, `investigation_status`, `evidence_basis`, `evidence_ref`, `rival_refutation`, `reconsider_if`, `evidence_links`; canonical predicates: `latest_release`, `workspace_path`, `architecture`, `status`, `github_repo`, `policy`, `preference`) |
| `kiroku_core_update` | Versioned Tier 1 Always-Hot Core Memory updates (`self_core` with caller/scope guard, neutral `group_core`, or crew-maintained `scope="user"` User Memory with `author_agent` & `source_episode_id` provenance mirrored to `markdown/USER.md`, plus `confirm_rewrite` / `expected_version` major-rewrite & concurrency guards) |
| `kiroku_agents` | List or register agents in the shared roster |
| `kiroku_pending` | Reflection, integrity & Rigor hub: inspect settled sessions & advisory `stale_facts` (>14d untouched volatile predicates) (`action="list"`), advance reflection watermark (`action="mark_reviewed"`), inspect verified forensic tamper diffs/tombstones (`action="integrity"`), clear review cues (`action="acknowledge_integrity"`), or manage opt-in Rigor cues (`action="rigor" \| "queue_rigor_cue" \| "acknowledge_rigor"`) |

*(Legacy `chronicle_*` tool names and `NEON_CHRONICLE_*` env vars remain accepted transparently.)*

---

## Configuration (`<data_dir>/config.toml`)

`kiroku init` creates a documented `config.toml` (`KIROKU_*` env vars always take precedence):

- **`[defaults]`**: fallback `agent_id` (`kiroku alias default <lineage>`) and auto-detected IANA `timezone`
- **`[user]`**: case-insensitive `aliases = ["user", "<your_name>"]` matched by `kiroku_read("user", "profile")` and `kiroku_boot` user-fact counts (auto-populated from your non-generic OS username on `kiroku init` / `kiroku setup`, or pass `--user-aliases "user,name,handle"`)
- **`[aliases]`**: custom/local model or version-split lineage mappings (`kiroku alias set <key> <lineage>`; exact model strings beat unified family defaults)
- **`[workspace_aliases]`**: optional multi-persona routing by workspace (`kiroku alias set --workspace <workspace[:lineage]> <persona>`)
- **`[embedder]`**: built-in SHA-256-verified MIT/Apache-2.0 `onnx` catalog (`balanced` = `BAAI/bge-base-en-v1.5` int8 default, `fast` = `BAAI/bge-small-en-v1.5`, `multilingual` = `Snowflake/snowflake-arctic-embed-m-v2.0` @ MRL 256D, `heavy` = `BAAI/bge-m3`; select via `kiroku init --recommend` / `--embed-model <preset>`, `--download-only`, or manage installed/custom `<data_dir>/models/<slug>/` BYO models via `kiroku models list | uninstall`), lazy ONNX idle unloading (`idle_unload_secs = 300` default for `~66 MB` steady-state idle daemon RAM; `0` = keep resident; env `KIROKU_EMBED_IDLE_UNLOAD_SECS`, hot-reloaded without restart), configurable hardware execution providers (`execution_provider = "cpu" | "auto" | "coreml" | "cuda" | "directml" | ...` + `device_id`), on-disk compact vector storage (`storage_quant = "auto" | "i8" | "f16" | "f32"` — `"auto"` stores `i8` for `raw_index` [3.97× smaller] and `f16` for semantic scopes [2× smaller]; `kiroku embed-missing --repack`), OpenAI-compatible `http` (Ollama / `llama-server` / LiteLLM with auto-detected `dims`), or `none` (FTS-only); overlapping chunked embeddings (`chunk_chars`, `chunk_overlap_chars`; `kiroku embed-missing --rechunk` to migrate or expand long items), automatic `kv_meta` vector-drift detection + daemon auto-rotation (`EMBEDDER DRIFT` nudges), configurable `query_prefix` / `doc_prefix`, and empirically calibrated model-aware `min_similarity`
- **`[reranker]`**: optional opt-in HTTP cross-encoder reranking stage (`enabled = false` default, Cohere/Jina/`llama-server` and TEI shapes, CJK-aware query windowing, automatic RRF fallback)
- **`[rigor]`**: optional opt-in **Research Rigor Layer & Taste-Driven Sleep Discovery** (`mode = "off"` default | `"advisory"` | `"strict"`). Scoped strictly to configured empirical `categories = ["engineering", "research"]`, optional `projects = [...]`, and `fact_scope = "non_user_group"` (`"projects_only"` | `"off"`; always exempting `relational`, `creative`, `self_model`, `group_event`, `[user]` alias facts, and private lineage facts). Adds orthogonal `epistemic_status` (`confirmed` | `inferred` | `speculation` | `refuted`) and `investigation_status` (`active` | `parked` | `closed` | `reopened`), `reconsider_if` prospective metacognition, mechanical write-time hybrid `prior_art` lookup (bypassing HTTP rerankers for low-latency writes), Option C tamper-evident `evidence_links` (`derived_from`, `independently_reproduced`, `contradicts`, `supersedes`) with circular-corroboration detection, sealed first-class `epistemic_transitions`, tag-entropy collapse diagnostics (`entropy_min_samples = 10`, `entropy_min_normalized = 0.35`, `entropy_max_dominant_share = 0.85`; surfaced in `kiroku doctor` & sleep), and selective Morning Eureka / drift cues (`kiroku_pending(action="rigor" | "queue_rigor_cue" | "acknowledge_rigor")`, `eureka_wake_sleep = false` default for zero idle tokens)
- **`[boot]`**: inline brief soft budget (`brief_budget_bytes = 8192` default, clamped `2048..49152`; override per harness via `KIROKU_BRIEF_BUDGET` — `8192` for Antigravity & Codex's measured `10 KiB` cliff, `16384` for Claude Code / OpenCode / Grok Build / Cursor / Pi, and up to `49152` on high-cap harnesses like Hermes Agent; `>= 12288` scales to `6/4/4/16`, `>= 32768` scales to `8/6/6/24`)
- **`[search]`**: optional mild recency weighting (`pinned` and `self_model` episodes are exempt from decay) and `vector_cache_quant` (`"auto"` | `"f32"` | `"int8"`, env `KIROKU_VECTOR_CACHE_QUANT`: automatically uses zero-math `int8` slabs for on-disk `i8` scopes and switches `f16`/`f32` slabs to 4×-compact `int8` at `>= 15,000` chunks/scope, with monotonic `rowid`-keyed O(delta) incremental slab appends)
- **`[backup]`**: native scheduled 3-2-1 online backups & offsite Git vault (`enabled`, `interval_hours = 6`, `dest`, `keep_daily = 14`, `keep_weekly = 4`, tiered `keep_full_snapshots = 2` with automatic full → verified slim demotion for older retained snapshots, `compression = "gzip" | "zstd"`, 3-gate delayed `pre_migration_retention_days = 3` cleanup, `include_slim`, `include_markdown = true` controlling `vault/markdown` mirroring with pruning when `false`, `restrict_permissions = true` enforcing `0700`/`0600` on POSIX Unix filesystems—rely on OS volume encryption for exFAT/FAT32/NTFS external drives, `include_transcripts` copying **raw, unredacted** harness logs/DBs for lossless DR vs. `vault_replays` exporting **secret-redacted** JSONL replays via `extract_all_harnesses`, and `vault_dir` / `vault_push` with bounded `vault_keep_commits = 3` history compaction committing unencrypted `snapshots/chronicle-slim.db.gz`, `MANIFEST.json`, optional `markdown/`, and optional `transcript-replays/`—requires a **private** remote and refuses cleartext non-loopback `http://` pushes; see [SECURITY.md](SECURITY.md))
- **`[watcher]`**: background incremental transcript indexing (`enabled = true`, `interval_secs = 120` down to `10s`, `embed_new_turns = true`)
- **`[sleep]`**: native unattended first-person sleep consolidation (`enabled`, `interval_hours`, `idle_mins`, `timeout_secs`, `timeout_mode = "soft" | "hard"`, `pass2_timeout_secs`, `pass2_timeout_mode`, `soft_grace_secs = 300` [`0` = 300s output-stall reaper only], `sandbox_dir` [default `<data_dir>/.sleep_sandbox`], `shared_workspace = false` [under `.workspace.lock` + `.last_dreamer`], `[[sleep.agents]]` with per-agent `tool_policy` (`"kiroku_only"` | `"read_only"` | `"autonomous"`), `allow_web`, `single_pass`, `dream_on_idle`, `workdir`, `agenda`, `allow_unrestricted_tools`, and per-agent timeout/mode overrides)
- **`[updates]`**: passive 24h cached GitHub Releases check + `kiroku upgrade` CLI (`UPGRADING.md`; disable checks via `KIROKU_NO_UPDATE_CHECK=1`)
- **`[core]`**: optional `shared_writers = []` steward allowlist for `group`/`user` Tier 1 cores & `confirm_major_rewrites = true` pause-and-confirm booboo guard (`usual_maintainers` + `expected_version`)
- **`[paths]`**: optional overrides or extra transcript directories (`t3_userdata_dir`, `antigravity_dirs`, `claude_projects_dir`, `opencode_db_path`, `hermes_state_db`, `hermes_sources` (default `["local", "cli", "tui", "gui", "desktop", "oneshot", "subagent"]`; `cron` and Hermes-bridged chat platforms stay out unless listed; set `hermes_sources = []` to disable Hermes ingestion completely), `hermes_profiles` (explicit opt-in allowlist for named Hermes profiles—automatically bound to their profile lineage regardless of underlying model), `codex_sessions_dir`, `grok_sessions_dir`, `cursor_dir`, `pi_omp_dirs`, `extra_transcript_dirs`). **Isolating / excluding a harness from watcher & backfill:** the background watcher automatically extracts recent turns from every detected local harness; to wall off a harness you want kept separate from your shared Kiroku store, set `hermes_sources = []` (for Hermes) or override that harness's `[paths]` key to a nonexistent path (e.g. `codex_sessions_dir = "/nonexistent"` or `antigravity_dirs = ["/nonexistent"]`) and restart `kiroku daemon`.
- **`[integrity]`**: optional `key_file` (or `KIROKU_INTEGRITY_KEY` / `KIROKU_INTEGRITY_KEY_FILE` stored outside `<data_dir>`) to upgrade the default SHA-256 tamper-evident hash chain to keyed **HMAC-SHA256**
- **`[markdown]`**: one-way derivative plaintext mirror at `<data_dir>/markdown/` (`enabled = true` default; privacy-by-default flags `include_private_episodes = false`, `include_self_core = false`, `include_private_facts = false` keep private episodes, `agents/<id>/CORE.md`, and agent-scoped private facts SQLite-only unless opted in; `0700` dirs / `0600` files on Unix; `kiroku sync-markdown` regenerates and prunes stale `.md` files whenever toggles change or data is restored)
- **`[http]`**: optional MCP Streamable HTTP listener (`enabled`, `bind = "127.0.0.1:47717"`, `token_file`, `allowed_origins`, `locked_agent_id`) for remote/Tailscale sharing and Windows shared-daemon mode (`kiroku http-token [--rotate]`, `kiroku install-mcp --http`, `kiroku mcp --remote <url>`)

---

## Integrity, Migrations & 3-2-1 Backups

- **Epistemic integrity hash chain, forensic diffs & agent-owned recovery** ([EPISTEMIC_INTEGRITY.md](EPISTEMIC_INTEGRITY.md))**:** Every write to `core_memory`, `episodes`, `chapters`, `facts`, `agents`, `amendment_history`, and `epistemic_transitions`—plus hash-bound outgoing `evidence_links` on Rigor-tagged episodes/facts (`episode:v2+rigor1` / `fact:v2+rigor1`)—is sealed into a per-agent append-only SHA-256 hash chain (`integrity_ledger` + `integrity_heads`, with `seq` bound into `kiroku-chain-v2` and lagging monotonic heads mirrored to `<data_dir>/.integrity_heads.json`) with a hash-bound gzip pre-image (`snapshot_gz`). Verbatim `raw_index` turns carry inline `content_sha256` digests backed by a transactional `raw_index` ledger scope (`raw_batch` count + XOR multiset accumulator inside the same SQLite transaction). Every `kiroku_boot` verifies all semantic chains + `raw_index` state inside an atomic WAL read snapshot (a few ms on typical stores, scaling cleanly via a covering index on large archives) so each agent knows their own epistemic state (`integrity=ok(...)`, `[INTEGRITY REVIEW DUE]` after `kiroku verify --reseal` / `restore`, or an un-truncatable `!! EPISTEMIC INTEGRITY ALERT` on out-of-band SQLite `UPDATE`/`DELETE`/`INSERT`, snapshot erasure, or rollback). Agents inspect budget-bounded, cryptographically verified before/after diffs (showing both first and last changed regions) and deleted item tombstones via `kiroku_pending(action="integrity")`—with fail-closed cross-agent redaction for sibling `self_core`, agent-scoped facts, amendments, and private/deleted episodes—and close their review cue via chain-sealed `kiroku_pending(action="acknowledge_integrity")`. Set `KIROKU_INTEGRITY_KEY` or `KIROKU_INTEGRITY_KEY_FILE` via process environment (or `[integrity] key_file`) to upgrade to keyed **HMAC-SHA256**.
- **Non-destructive versioned migrations & one-command upgrading ([UPGRADING.md](UPGRADING.md)):** Run `kiroku upgrade --check` / `kiroku upgrade` (`v1.4.12+`; see [UPGRADING.md](UPGRADING.md) for the `v1.4.12` daemon-stop workaround when upgrading FROM `v1.4.12`) to download the matching Light archive, verify `SHA256SUMS.txt` (fail-closed), atomically swap the binary, stop the older daemon, run `verify` (with automatic SHA-256-verified rollback snapshot under `<data_dir>/backups/pre-migration/`), sync harnesses, and print cumulative multi-hop advisories across skipped versions. See **[UPGRADING.md](UPGRADING.md)** for the full 26-version tag-audited migration matrix (`v1.0.0`–`v1.5.0`), jumping 20+ patches at once, Docker/Windows/from-source instructions, and rollback steps.
- **Transactional writes & single-daemon lock:** Every write executes in one atomic SQLite transaction keeping FTS5, embeddings, and causal links consistent. Exclusive lifetime `flock` on `.daemon.lock` guarantees one daemon per store; per-request DB inode checks prevent writes to an unlinked file.
- **Verified restore & native in-daemon 3-2-1 backups:** `kiroku restore` locks `.restore.lock`, drains and stops the daemon, verifies SHA-256 + `PRAGMA integrity_check`, atomically swaps the DB, and regenerates/prunes `<data_dir>/markdown/` per `[markdown]` policy. `kiroku backup` takes single-pass online SQLite snapshots (`bk.step(-1)`), enforces `0700`/`0600` on POSIX filesystems (`restrict_permissions = true`), handles unmounted external drives cleanly, and catches up automatically when reattached. Set `[backup] enabled = true` in `config.toml` to run scheduled 3-2-1 backups + automatic external-drive reattach catch-up natively inside `kiroku daemon` (zero `cron`, `launchd`, or Windows Task Scheduler required)—keep raw `include_transcripts` destinations and `vault_dir` Git remotes private (see [SECURITY.md](SECURITY.md))—or run on demand:

```bash
kiroku backup --dest ~/.local/share/kiroku/backups --dest /Volumes/MyDrive/kiroku-backups --include-slim
kiroku backup-status
kiroku restore /Volumes/MyDrive/kiroku-backups/chronicle/<stamp>
kiroku compact                # repack legacy f32 vectors + Zstd-compress raw turns + FTS5 optimize + VACUUM
kiroku gc [--apply]           # inspect or safely prune 3-gate verified pre-migration rollbacks & dead temp dirs
kiroku models list            # inspect installed stock & custom BYO ONNX models (`kiroku models uninstall <slug>`)
```

---

## Credits & License

Built by [@GBMilady](https://x.com/GBMilady). Kiroku's explicit `pinned` cold-boot anchors, relational `caused_by`/`linked_to` causal links, and anti-drift *"no summaries of summaries"* consolidation rule were conceptually inspired by **Anima Labs' Connectome** architecture.

Dual-licensed under either **MIT** ([LICENSE-MIT](LICENSE-MIT)) or **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE)), at your option.

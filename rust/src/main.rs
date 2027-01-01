//! CLI, Shared Daemon & Stdio MCP entrypoint for **Kiroku (記録)**.

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};
use serde_json::json;

use kiroku::backup::{
    BackupRunLock, backup_chronicle, backup_status_report, backup_transcript_replays,
    restore_chronicle, sync_offsite_vault,
};
use kiroku::brief::{render_boot_brief, render_boot_stage2};
use kiroku::config::{ChronicleConfig, env_kiroku, expand_tilde};
use kiroku::daemon::{run_daemon, run_mcp_stdio};
use kiroku::embedder::apply_bulk_embed_tuning;
use kiroku::extractor::{
    extract_all_harnesses_with_known, extract_antigravity_transcripts, import_generic_transcript,
};
use kiroku::http_mcp::{
    load_or_create_http_token, normalize_mcp_url, read_existing_http_token, rotate_http_token,
    run_mcp_http_bridge_with_options,
};
use kiroku::setup::{
    InitOptions, check_for_updates, emit_docker_sleep_host_helper, run_alias_list,
    run_alias_remove, run_alias_set, run_backfill_prepare_with_options, run_doctor,
    run_hardware_probe, run_init_full, run_install_hermes_plugin, run_install_mcp_full,
    run_install_mcp_http_with_options, run_install_opencode_plugin, run_install_pi_plugin,
    run_set_default_agent, run_sleep_consolidation,
};
use kiroku::storage::{ChronicleStore, SearchOpts, VALID_SCOPES};

#[derive(Parser)]
#[command(
    name = "kiroku",
    version,
    about = "Kiroku (記録) — Local-first, multi-lineage 3-tier autobiographical memory engine, shared daemon & MCP server"
)]
struct Cli {
    /// Override data directory (default: KIROKU_DATA_DIR, $XDG_DATA_HOME/kiroku, %LOCALAPPDATA%\kiroku, or ~/.local/share/kiroku)
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,

    /// Override caller agent_id (default: KIROKU_AGENT_ID or 'default')
    #[arg(long, global = true)]
    agent: Option<String>,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum HookAction {
    /// Emit a fast, inline-safe post-compaction Tier 1 Kiroku re-boot payload (reads optional hook JSON from stdin)
    PostCompact {
        /// Target harness format (`claude`, `codex`, `opencode`, `gemini`, `antigravity`, `agy`, `generic`)
        #[arg(long, default_value = "generic")]
        harness: String,
        /// Explicit agent/lineage identity (overrides stdin model inference)
        #[arg(long)]
        agent_id: Option<String>,
        /// Optional soft byte budget (default: min(config.brief_budget_bytes, 8192))
        #[arg(long)]
        budget: Option<usize>,
        /// Output format: `auto` (`claude-json` for claude, `agy-json` for agy/antigravity, `text` otherwise), `claude-json`, `agy-json`, or `text`
        #[arg(long, default_value = "auto")]
        format: String,
    },
    /// Emit a fast, inline-safe pre-Turn-1 Tier 1 Kiroku auto-boot payload for SessionStart hooks (reads optional hook JSON from stdin)
    SessionStart {
        /// Target harness format (`agy`, `antigravity`, `claude`, `opencode`, `codex`, `gemini`, `generic`)
        #[arg(long, default_value = "generic")]
        harness: String,
        /// Explicit agent/lineage identity (overrides stdin model inference)
        #[arg(long)]
        agent_id: Option<String>,
        /// Optional soft byte budget (default: min(config.brief_budget_bytes, 8192))
        #[arg(long)]
        budget: Option<usize>,
        /// Output format: `auto` (`agy-json` for agy/antigravity, `claude-json` for claude, `text` otherwise), `agy-json`, `claude-json`, or `text`
        #[arg(long, default_value = "auto")]
        format: String,
    },
}

#[derive(Subcommand)]
enum AliasAction {
    /// List default agent_id, [aliases], and [workspace_aliases] from config.toml
    List,
    /// Map a raw model ID / family (or `--workspace <workspace[:lineage]>`) to a canonical lineage
    Set {
        /// Exact model string, family name, or `<workspace>` / `<workspace>:<lineage>` when `--workspace` is set
        key: String,
        /// Target canonical lineage agent_id (e.g. opus, astra-6-2, aria)
        lineage: String,
        /// Write to `[workspace_aliases]` instead of `[aliases]` (multi-persona workspace routing)
        #[arg(long)]
        workspace: bool,
    },
    /// Remove an entry from `[aliases]` (or `[workspace_aliases]` with `--workspace`)
    Remove {
        key: String,
        #[arg(long)]
        workspace: bool,
    },
    /// Set `[defaults] agent_id` fallback in config.toml
    Default { lineage: String },
}

#[derive(Subcommand)]
enum ModelsAction {
    /// List stock ONNX presets (installed/active) and discovered custom models
    List,
    /// Safely uninstall a non-active model preset or custom folder slug
    Uninstall {
        /// Stock preset (`fast`, `balanced`, `multilingual`, `heavy`) or custom folder slug under `models/`
        name: String,
    },
}

#[derive(Subcommand)]
enum Commands {
    /// Bootstrap Kiroku: create data dir, config.toml (with background watcher enabled & `[user] aliases`), DB, and download local ONNX model + runtime
    #[command(visible_alias = "setup")]
    Init {
        /// Skip downloading the ONNX model/runtime (starts immediately in FTS-only mode)
        #[arg(long)]
        skip_model: bool,
        /// Select embedding preset or model: balanced (default, BAAI/bge-base-en-v1.5) | fast (bge-small) | multilingual (Snowflake/snowflake-arctic-embed-m-v2.0 @ 256D) | heavy (BAAI/bge-m3) | http | none
        #[arg(long)]
        embed_model: Option<String>,
        /// Optional Matryoshka/output vector dimension override (e.g. 256 or 768 for multilingual)
        #[arg(long)]
        embed_dims: Option<usize>,
        /// Optional OpenAI-compatible local HTTP endpoint when `--embed-model http` is selected
        #[arg(long)]
        embed_http_url: Option<String>,
        /// ONNX Runtime execution provider: cpu (default) | auto | coreml | coreml-gpu | coreml-ane | cuda | tensorrt | rocm | migraphx | directml | directml-npu | openvino | qnn | xnnpack | webgpu | onednn | acl
        #[arg(long)]
        embed_ep: Option<String>,
        /// Optional accelerator device ordinal for multi-GPU hosts (default 0)
        #[arg(long)]
        embed_device_id: Option<i32>,
        /// Download the selected ONNX model & runtime assets without modifying config.toml or restarting the daemon
        #[arg(long)]
        download_only: bool,
        /// Read-only hardware & local LLM probe: print tailored embedding tier recommendation + catalog without modifying disk
        #[arg(long)]
        recommend: bool,
        /// Overwrite existing config.toml if present
        #[arg(long)]
        force_config: bool,
        /// Disable the recommended background transcript watcher in generated config.toml
        #[arg(long)]
        no_watcher: bool,
        /// Background watcher poll interval in seconds (default 120, minimum 10)
        #[arg(long, default_value_t = 120)]
        watcher_interval: u64,
        /// Optional comma-separated `[user] aliases` for Crew-Maintained User Memory (e.g. "user,senpai,kirtaner"; defaults to ["user", <os_username>])
        #[arg(long)]
        user_aliases: Option<String>,
    },

    /// List or safely uninstall local ONNX embedding models under `<data_dir>/models/`
    Models {
        #[command(subcommand)]
        action: ModelsAction,
    },

    /// Run a fast (~50 ms) health diagnostic across DB, ONNX assets, daemon, socket, and backups
    Doctor,

    /// Verify per-lineage SHA-256 / HMAC-SHA256 epistemic integrity hash chains (exits 2 if tampering is detected)
    Verify {
        /// Optional specific lineage to verify (also checks shared `group` scope); omit for entire store
        #[arg(long)]
        agent: Option<String>,
        /// Show hash-verified forensic before/after diffs, deleted tombstones, and unreviewed reseals for `--agent`
        #[arg(long)]
        forensic: bool,
        /// Skip verifying verbatim `raw_index` turn digests (faster on huge stores)
        #[arg(long)]
        skip_raw: bool,
        /// Explicitly reseal modified/unsealed/deleted items after a manual DB repair (records permanent `manual_reseal` entries)
        #[arg(long)]
        reseal: bool,
        /// Rebuild a damaged or wrong-key ledger chain from scratch during `--reseal` (records permanent `manual_chain_rebuild` entries)
        #[arg(long)]
        force_rebuild_chain: bool,
        /// Audit reason recorded when running `--reseal`
        #[arg(long, default_value = "manual DB maintenance reseal")]
        reason: String,
    },

    /// Check GitHub Releases for a newer Kiroku version (cached 24h by default; pass --force to bypass cache)
    #[command(visible_alias = "check-update")]
    UpdateCheck {
        /// Bypass the local cache TTL and query GitHub Releases immediately
        #[arg(long)]
        force: bool,
    },

    /// Upgrade the local Kiroku binary atomically from GitHub Releases (SHA-256 verified), migrate DB & sync harnesses
    Upgrade {
        /// Dry-run only: resolve target release, schema hops & cumulative advisories without modifying disk
        #[arg(long)]
        check: bool,
        /// Target a specific release tag (e.g. v1.5.0); defaults to the latest stable GitHub Release
        #[arg(long)]
        version: Option<String>,
        /// Download the offline -full bundle instead of the default Light archive
        #[arg(long)]
        full: bool,
        /// Offline/airgapped upgrade from a local release .tar.gz or .zip archive
        #[arg(long)]
        from_file: Option<PathBuf>,
        /// Explicit expected 64-hex SHA-256 digest (required for --from-file unless --allow-unverified)
        #[arg(long)]
        sha256: Option<String>,
        /// Override target install directory (defaults to the active kiroku executable's directory)
        #[arg(long)]
        install_dir: Option<PathBuf>,
        /// Allow installing an older version (still hard-refuses unsafe SQLite schema downgrades)
        #[arg(long)]
        allow_downgrade: bool,
        /// Opt-out escape hatch if a custom fork omits SHA256SUMS.txt (default: strict fail-closed)
        #[arg(long)]
        allow_unverified: bool,
        /// Skip post-swap daemon restart and automatic harness sync
        #[arg(long)]
        no_restart: bool,
        /// Non-interactive confirmation flag for scripts and agents
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// Generate (or --apply) MCP configuration blocks and zero-friction auto-allow rules for supported harnesses
    InstallMcp {
        /// Target harness: all | claude | codex | cursor | opencode | grok | antigravity | gemini | omp | pi | hermes
        #[arg(long, default_value = "all")]
        harness: String,
        /// Agent identity to set in KIROKU_AGENT_ID (defaults to configured default)
        #[arg(long)]
        agent_id: Option<String>,
        /// Apply directly to supported config & permission files (Claude, Cursor, Antigravity, Gemini, OMP, Pi, Hermes)
        #[arg(long)]
        apply: bool,
        /// Emit Streamable HTTP & `--remote` bridge snippets instead of local stdio (optional URL/bind override)
        #[arg(long, num_args = 0..=1, default_missing_value = "")]
        http: Option<String>,
        /// Optional named Hermes profile (`default` or a profile under `<HERMES_HOME>/profiles/<name>`)
        #[arg(long)]
        profile: Option<String>,
        /// Optional explicit `KIROKU_BRIEF_BUDGET` override in bytes (2048..49152; overrides auto-sizing)
        #[arg(long)]
        budget: Option<usize>,
        /// When `--apply` is set, skip adding wildcard `kiroku` auto-allow rules to harness permission files
        #[arg(long)]
        no_auto_allow: bool,
    },

    /// Install Kiroku's native Hermes Agent `MemoryProvider` plugin (appears in Hermes Desktop's Memory provider dropdown)
    InstallHermesPlugin {
        /// Optional named Hermes profile (`default` or a profile under `<HERMES_HOME>/profiles/<name>`)
        #[arg(long)]
        profile: Option<String>,
        /// Install the plugin into every discovered Hermes profile
        #[arg(long)]
        all_profiles: bool,
        /// Agent identity to store in `<profile>/kiroku/config.json` (defaults to profile name)
        #[arg(long)]
        agent_id: Option<String>,
        /// Optional explicit `brief_budget` override in bytes (2048..49152; overrides auto-sizing)
        #[arg(long)]
        budget: Option<usize>,
        /// Write plugin files and seed `<profile>/kiroku/config.json` on disk (without activating `memory.provider`)
        #[arg(long)]
        apply: bool,
    },

    /// Install Kiroku's native OpenCode v2 server plugin (`~/.config/opencode/plugins/kiroku/`) for pre-Turn-1 auto-boot & post-compaction re-anchor
    InstallOpencodePlugin {
        /// Override OpenCode config directory (default: `$XDG_CONFIG_HOME/opencode` or `~/.config/opencode`)
        #[arg(long)]
        config_dir: Option<PathBuf>,
        /// Optional explicit `brief_budget` override in bytes (2048..49152)
        #[arg(long)]
        budget: Option<usize>,
        /// Write plugin files and seed `plugins/kiroku/config.json` on disk
        #[arg(long)]
        apply: bool,
    },

    /// Install Kiroku's native Pi / Oh-My-Pi (OMP) extension (`~/.pi/agent/extensions/kiroku/` and/or `~/.omp/agent/extensions/kiroku/`) for pre-Turn-1 auto-boot & post-compaction re-anchor
    InstallPiPlugin {
        /// Which host(s) to target: `pi`, `omp`, or `both` (default: `both`)
        #[arg(long, default_value = "both")]
        target: String,
        /// Override agent directory directly (installs into `<agent_dir>/extensions/kiroku/`)
        #[arg(long)]
        agent_dir: Option<PathBuf>,
        /// Optional explicit `brief_budget` override in bytes (2048..49152)
        #[arg(long)]
        budget: Option<usize>,
        /// Write extension files and seed `extensions/kiroku/config.json` on disk
        #[arg(long)]
        apply: bool,
    },

    /// Sync embedded `SKILL.md`, Hermes `MemoryProvider` plugins, and fenced `<!-- kiroku:protocol:begin -->` instruction blocks across installed harnesses (preserves customized skills unless `--force`)
    SyncHarnesses {
        /// Apply safe non-destructive updates to outdated stock skills, Hermes plugins, and fenced protocol blocks (default: dry-run)
        #[arg(long)]
        apply: bool,
        /// Also overwrite customized `SKILL.md` files (e.g. self-modified Hermes skills) when `--apply` is set
        #[arg(long)]
        force: bool,
        /// Append a fenced `<!-- kiroku:protocol:begin -->...<!-- kiroku:protocol:end -->` block to existing harness instruction files that do not have markers yet (only with `--apply`)
        #[arg(long)]
        init_markers: bool,
    },

    /// Print or rotate the `0600` Bearer authentication token for `kiroku daemon --http`
    HttpToken {
        /// Generate and atomically write a brand-new 256-bit Bearer token (restart daemon to apply)
        #[arg(long)]
        rotate: bool,
    },

    /// Run native unattended first-person sleep consolidation for lineages configured under `[sleep]` in config.toml
    Sleep {
        /// Optional specific lineage agent_id to consolidate (omit to check all configured `[[sleep.agents]]`)
        #[arg(long)]
        agent: Option<String>,
        /// Preview which lineages are due and the exact CLI commands without spawning any model
        #[arg(long)]
        dry_run: bool,
        /// Emit ready-to-run host sleep scripts (POSIX sh + PowerShell) & OS scheduler templates (launchd/systemd/cron/Task Scheduler) for Docker setups
        #[arg(long)]
        emit_host_helper: bool,
        /// Docker container name used with `--emit-host-helper` (default: "kiroku")
        #[arg(long, default_value = "kiroku")]
        container: String,
    },

    /// Inspect or update lineage `[aliases]`, `[workspace_aliases]`, and `[defaults] agent_id` without hand-editing config.toml
    Alias {
        #[command(subcommand)]
        action: AliasAction,
    },

    /// Extract past transcripts across harnesses and generate per-lineage (or single-agent) self-authoring backfill prompts
    BackfillPrepare {
        /// "multi-lineage" (default: each model authors its own voice-isolated history) or "single"
        #[arg(long, default_value = "multi-lineage")]
        mode: String,
        /// Optional specific lineage to generate a prompt for (or unified agent_id in single mode)
        #[arg(long)]
        target_agent: Option<String>,
        /// Read-only pre-flight scan: list discovered raw models, default lineages, fallbacks, and workspaces without writing to disk
        #[arg(long)]
        discover: bool,
        /// Skip indexing extracted turns into raw_index
        #[arg(long)]
        no_index: bool,
        /// Also compute local ONNX embeddings for newly indexed raw_index turns
        #[arg(long)]
        embed: bool,
    },

    /// Import a generic JSONL or Markdown chat transcript into raw_index
    Import {
        /// Path to a .jsonl, .ndjson, or .md chat transcript file
        path: String,
        /// Author lineage for the imported turns
        #[arg(long)]
        author: Option<String>,
        /// Compute local embeddings after importing
        #[arg(long)]
        embed: bool,
    },

    /// Run stdio MCP server (connects to shared local daemon by default; pass `--remote` for Streamable HTTP bridge)
    #[command(alias = "serve")]
    Mcp {
        /// Run in standalone in-process mode without connecting to the shared daemon
        #[arg(long)]
        standalone: bool,
        /// Connect to a remote or local Kiroku Streamable HTTP daemon URL (e.g. `https://my-host.tailnet.ts.net/mcp` or `http://127.0.0.1:47717/mcp`; also `KIROKU_REMOTE_URL`)
        #[arg(long)]
        remote: Option<String>,
        /// Bearer token for `--remote` (or set `KIROKU_REMOTE_TOKEN` / `KIROKU_HTTP_TOKEN` / local `.http_token`)
        #[arg(long)]
        token: Option<String>,
        /// Allow cleartext `http://` to non-loopback `--remote` URLs (NOT recommended; use HTTPS, Tailscale HTTPS, or SSH tunneling)
        #[arg(long)]
        allow_insecure_http: bool,
    },

    /// Run the shared background daemon (Unix socket on Unix, optional Streamable HTTP on all OSes + watcher/sleep loops)
    Daemon {
        /// Enable MCP Streamable HTTP listener (optional bind address, default `[http] bind` / `127.0.0.1:47717`)
        #[arg(long, num_args = 0..=1, default_missing_value = "")]
        http: Option<String>,
    },

    /// Print Tier 1/2/3 boot snapshot
    Boot {
        #[arg(long, default_value = "brief")]
        format: String,
        #[arg(long, default_value_t = 3)]
        episodes: usize,
        #[arg(long, default_value_t = 2)]
        group_episodes: usize,
        #[arg(long, default_value_t = 2)]
        chapters: usize,
        #[arg(long, default_value_t = 8)]
        facts: usize,
        /// Optional soft byte budget for `brief` output (default: config `brief_budget_bytes` / 8192)
        #[arg(long)]
        budget: Option<usize>,
        /// Boot stage for `brief` output: `full` (default Stage 1) or `context` (Stage 2 multi-harness continuation)
        #[arg(long, default_value = "full")]
        stage: String,
        /// Format as an explicit post-compaction re-anchor brief (inline-safe <=8 KiB default)
        #[arg(long)]
        post_compact: bool,
    },

    /// Harness lifecycle hooks (deterministic pre-Turn-1 `session-start` & `post-compact` Tier 1 boot)
    Hook {
        #[command(subcommand)]
        action: HookAction,
    },

    /// Run hybrid/FTS/semantic search
    Search {
        query: String,
        #[arg(long, num_args = 1..)]
        scopes: Option<Vec<String>>,
        #[arg(long)]
        author: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        thread_kind: Option<String>,
        #[arg(long)]
        date_from: Option<String>,
        #[arg(long)]
        date_to: Option<String>,
        #[arg(long)]
        as_of: Option<String>,
        #[arg(long)]
        include_superseded: bool,
        /// Filter by Research Rigor epistemic status (`confirmed | inferred | speculation | refuted`)
        #[arg(long)]
        epistemic_status: Option<String>,
        /// Filter by Research Rigor investigation status (`active | parked | closed | reopened`)
        #[arg(long)]
        investigation_status: Option<String>,
        /// Search mode (`hybrid | fts | semantic | vector`)
        #[arg(long, default_value = "hybrid")]
        mode: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },

    /// Read full unclipped text of an episode, chapter, fact, raw_index turn, or user memory (`user profile` | `user <section>`)
    Read {
        item_type: String,
        item_id: String,
        #[arg(long, default_value_t = 2)]
        context_window: usize,
        #[arg(long)]
        include_source_episodes: bool,
        #[arg(long, default_value_t = 1)]
        depth: usize,
    },

    /// Extract clean chronological dialogue turns (pass `--all-harnesses` for all discovered harnesses)
    Extract {
        #[arg(long)]
        all_harnesses: bool,
        #[arg(long)]
        include_subagents: bool,
        #[arg(long)]
        date_from: Option<String>,
        #[arg(long)]
        date_to: Option<String>,
        #[arg(long)]
        index: bool,
        #[arg(long)]
        embed: bool,
    },

    /// Take WAL-safe online snapshot + optional transcript replay mirrors & offsite git vault sync
    Backup {
        #[arg(long)]
        dest: Vec<String>,
        #[arg(long)]
        keep_daily: Option<usize>,
        #[arg(long)]
        keep_weekly: Option<usize>,
        #[arg(long)]
        include_slim: bool,
        #[arg(long)]
        include_transcripts: bool,
        #[arg(long)]
        transcript_dest: Vec<String>,
        #[arg(long)]
        vault_dir: Option<String>,
        #[arg(long)]
        no_push: bool,
        #[arg(long)]
        no_vault_replays: bool,
    },

    /// Show persistent backup sync ledger and live mount availability
    BackupStatus,

    /// Verify SHA-256 + integrity_check and restore DB cleanly (stops running daemon automatically)
    Restore {
        snapshot: String,
        #[arg(long)]
        no_rebuild_index: bool,
        #[arg(long)]
        embed: bool,
    },

    /// Sync markdown + slim DB + redacted replays to private git vault
    VaultSync {
        #[arg(long)]
        vault_dir: Option<String>,
        #[arg(long)]
        no_push: bool,
        #[arg(long)]
        no_replays: bool,
    },

    /// Rebuild FTS5 indexes preserving stored embeddings
    RebuildFts {
        #[arg(long, num_args = 1..)]
        scopes: Option<Vec<String>>,
    },

    /// Compute local ONNX/HTTP embeddings for any un-embedded items
    EmbedMissing {
        #[arg(long, num_args = 1..)]
        scopes: Option<Vec<String>>,
        #[arg(long, default_value_t = 128)]
        batch_size: usize,
        /// Also re-embed existing single-vector (chunk_ix = 0 only) items whose text exceeds chunk_chars (useful after upgrading Schema v2 -> v3)
        #[arg(long)]
        rechunk: bool,
        /// Convert existing on-disk embeddings in place to the configured `[embedder] storage_quant` format (`i8`/`f16`/`f32`) without re-running ONNX inference
        #[arg(long)]
        repack: bool,
        /// Run SQLite `VACUUM` after `--repack` to reclaim freed pages on disk immediately
        #[arg(long)]
        vacuum: bool,
    },

    /// Compact SQLite storage in place: repack embeddings (`i8`/`f16`), Zstd-compress legacy `raw_index.content`, optimize FTS5, and reclaim freed pages
    Compact {
        /// Skip repacking embeddings (`i8`/`f16`)
        #[arg(long)]
        no_repack_embeddings: bool,
        /// Skip SQLite `VACUUM` at the end
        #[arg(long)]
        no_vacuum: bool,
    },

    /// Inspect or safely prune expired pre-migration backups (after 3-day verified grace window) and dead temp files (dry-run by default)
    Gc {
        /// Actually remove eligible expired pre-migration backups and dead temp files (default is dry-run)
        #[arg(long)]
        apply: bool,
        /// Also remove the scratch `<data_dir>/extracted/` directory when `--apply` is passed
        #[arg(long)]
        include_extracted: bool,
    },

    /// Check settled unreviewed sessions for first-person sleep consolidation (per-lineage or all lineages)
    Pending {
        /// Lineage agent_id to inspect (omit to summarize all lineages)
        #[arg(long)]
        agent: Option<String>,
        /// Minimum session idle minutes before treating a session as settled (default 15)
        #[arg(long, default_value_t = 15)]
        idle_mins: i64,
        /// Maximum pending sessions to include in the digest
        #[arg(long, default_value_t = 12)]
        limit: usize,
        /// Include short single-turn sessions
        #[arg(long)]
        include_trivial: bool,
        /// Emit a ready-to-run first-person sleep-consolidation prompt to stdout (requires --agent)
        #[arg(long)]
        emit_prompt: bool,
        /// Advance this lineage's review watermark to the idle cutoff, covering every settled
        /// session whether or not it was listed (requires --agent)
        #[arg(long)]
        mark_reviewed: bool,
        /// Exit 0 if reflection is due, exit 2 if nothing is pending (zero-token gate for cron/launchd/systemd/Herdr)
        #[arg(long)]
        exit_code: bool,
    },

    /// Re-sync all Markdown mirrors from SQLite
    SyncMarkdown,
}

fn parse_path_list(cli_paths: &[String], env_suffix: &str, default: Vec<PathBuf>) -> Vec<PathBuf> {
    if !cli_paths.is_empty() {
        return cli_paths
            .iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(s.trim()))
            .collect();
    }
    if let Some(raw) = env_kiroku(env_suffix) {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return std::env::split_paths(trimmed)
                .filter_map(|p| p.to_str().map(|s| expand_tilde(s.trim())))
                .filter(|p| !p.as_os_str().is_empty())
                .collect();
        }
    }
    default
}

fn main() -> Result<()> {
    #[cfg(windows)]
    {
        // Windows defaults the main thread stack to 1 MiB (vs 8 MiB on macOS/Linux), which can
        // overflow in unoptimized debug builds during large CLI subcommand frames.
        let handle = std::thread::Builder::new()
            .name("kiroku-main".into())
            .stack_size(8 * 1024 * 1024)
            .spawn(run_cli)?;
        match handle.join() {
            Ok(res) => res,
            Err(payload) => std::panic::resume_unwind(payload),
        }
    }
    #[cfg(not(windows))]
    {
        run_cli()
    }
}

fn run_cli() -> Result<()> {
    let cli = Cli::parse();
    let cfg = ChronicleConfig::from_env(cli.data_dir, cli.agent.as_deref());

    match cli.command {
        Commands::Init {
            skip_model,
            embed_model,
            embed_dims,
            embed_http_url,
            embed_ep,
            embed_device_id,
            download_only,
            recommend,
            force_config,
            no_watcher,
            watcher_interval,
            user_aliases,
        } => {
            if recommend {
                let res = run_hardware_probe(&cfg);
                println!("{}", serde_json::to_string_pretty(&res)?);
                return Ok(());
            }
            let parsed_aliases: Option<Vec<String>> = user_aliases.map(|csv| {
                csv.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect()
            });
            let res = run_init_full(
                &cfg,
                InitOptions {
                    skip_model,
                    force_config,
                    watcher_enabled: !no_watcher,
                    watcher_interval_secs: watcher_interval,
                    user_aliases: parsed_aliases.as_deref(),
                    embed_model: embed_model.as_deref(),
                    embed_dims,
                    embed_http_url: embed_http_url.as_deref(),
                    embed_ep: embed_ep.as_deref(),
                    embed_device_id,
                    download_only,
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Models { action } => {
            let res = match action {
                ModelsAction::List => kiroku::setup::list_embedder_models(&cfg),
                ModelsAction::Uninstall { name } => {
                    kiroku::setup::uninstall_embedder_model(&cfg, &name)?
                }
            };
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Doctor => {
            let res = run_doctor(&cfg)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Verify {
            agent,
            forensic,
            skip_raw,
            reseal,
            force_rebuild_chain,
            reason,
        } => {
            let store = if reseal && force_rebuild_chain {
                // Explicit operator-authorized rebuild: acquires `.restore.lock`, stops any older
                // daemon, and authorizes initial keyed genesis on a pre-v2 store!
                ChronicleStore::open_for_keyed_upgrade(cfg)?
            } else {
                ChronicleStore::open(cfg)?
            };
            if reseal {
                let res = store.reseal_integrity(agent.as_deref(), &reason, force_rebuild_chain)?;
                println!("{}", serde_json::to_string_pretty(&res)?);
                if !res["post_verify"]["ok"].as_bool().unwrap_or(false) {
                    std::process::exit(2);
                }
            } else if forensic {
                let res = store.forensic_integrity_report(agent.as_deref(), 25, None)?;
                println!("{}", serde_json::to_string_pretty(&res)?);
                if !res["ok"].as_bool().unwrap_or(false) {
                    std::process::exit(2);
                }
            } else {
                let res = store.verify_integrity(agent.as_deref(), !skip_raw)?;
                println!("{}", serde_json::to_string_pretty(&res)?);
                if !res["ok"].as_bool().unwrap_or(false) {
                    std::process::exit(2);
                }
            }
        }
        Commands::UpdateCheck { force } => {
            let res = check_for_updates(&cfg, force);
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Upgrade {
            check,
            version,
            full,
            from_file,
            sha256,
            install_dir,
            allow_downgrade,
            allow_unverified,
            no_restart,
            yes: _,
        } => {
            let opts = kiroku::setup::UpgradeOptions {
                check_only: check,
                target_version: version,
                full_bundle: full,
                from_file,
                explicit_sha256: sha256,
                install_dir,
                allow_downgrade,
                allow_unverified,
                no_restart,
            };
            let res = kiroku::setup::run_upgrade(&cfg, &opts)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::InstallMcp {
            harness,
            agent_id,
            apply,
            http,
            profile,
            budget,
            no_auto_allow,
        } => {
            let aid = agent_id.as_deref().unwrap_or(&cfg.default_agent_id);
            let res = if let Some(http_target) = http {
                let ov = if http_target.trim().is_empty() {
                    None
                } else {
                    Some(http_target.as_str())
                };
                run_install_mcp_http_with_options(
                    &cfg,
                    &harness,
                    aid,
                    ov,
                    profile.as_deref(),
                    budget,
                )?
            } else {
                run_install_mcp_full(
                    &cfg,
                    &harness,
                    aid,
                    apply,
                    profile.as_deref(),
                    budget,
                    no_auto_allow,
                )?
            };
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::InstallHermesPlugin {
            profile,
            all_profiles,
            agent_id,
            budget,
            apply,
        } => {
            let res = run_install_hermes_plugin(
                &cfg,
                profile.as_deref(),
                all_profiles,
                agent_id.as_deref(),
                budget,
                apply,
            )?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::InstallOpencodePlugin {
            config_dir,
            budget,
            apply,
        } => {
            let res = run_install_opencode_plugin(&cfg, config_dir.as_deref(), budget, apply)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::InstallPiPlugin {
            target,
            agent_dir,
            budget,
            apply,
        } => {
            let res = run_install_pi_plugin(&cfg, &target, agent_dir.as_deref(), budget, apply)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::SyncHarnesses {
            apply,
            force,
            init_markers,
        } => {
            let res = kiroku::setup::run_sync_harnesses(&cfg, apply, force, init_markers)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::HttpToken { rotate } => {
            let tok = if rotate {
                rotate_http_token(&cfg)?
            } else {
                load_or_create_http_token(&cfg)?
            };
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "token": tok,
                    "token_file": cfg.http_token_path().to_string_lossy(),
                    "bind": cfg.http.bind,
                    "mcp_url": normalize_mcp_url(&cfg.http.bind),
                    "rotated": rotate,
                }))?
            );
        }
        Commands::Sleep {
            agent,
            dry_run,
            emit_host_helper,
            container,
        } => {
            let res = if emit_host_helper {
                emit_docker_sleep_host_helper(&cfg, agent.as_deref(), &container)?
            } else {
                run_sleep_consolidation(&cfg, None, agent.as_deref(), dry_run)?
            };
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Alias { action } => {
            let res = match action {
                AliasAction::List => run_alias_list(&cfg)?,
                AliasAction::Set {
                    key,
                    lineage,
                    workspace,
                } => run_alias_set(&cfg, &key, &lineage, workspace)?,
                AliasAction::Remove { key, workspace } => run_alias_remove(&cfg, &key, workspace)?,
                AliasAction::Default { lineage } => run_set_default_agent(&cfg, &lineage)?,
            };
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::BackfillPrepare {
            mode,
            target_agent,
            discover,
            no_index,
            embed,
        } => {
            let mut bulk_cfg = cfg;
            if embed {
                apply_bulk_embed_tuning(&mut bulk_cfg);
            }
            let res = run_backfill_prepare_with_options(
                &bulk_cfg,
                &mode,
                target_agent.as_deref(),
                !no_index,
                embed,
                discover,
            )?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Import {
            path,
            author,
            embed,
        } => {
            let mut bulk_cfg = cfg;
            if embed {
                apply_bulk_embed_tuning(&mut bulk_cfg);
            }
            let author_id = bulk_cfg.resolve_agent(author.as_deref());
            let turns = import_generic_transcript(
                &expand_tilde(&path),
                &author_id,
                &bulk_cfg.timezone_name,
                "imp",
            )?;
            let store = ChronicleStore::open(bulk_cfg)?;
            let idx = store.index_raw_turns(&turns, embed)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "imported": turns.len(),
                    "author_agent": author_id,
                    "raw_index": idx,
                }))?
            );
        }
        Commands::Mcp {
            standalone,
            remote,
            token,
            allow_insecure_http,
        } => {
            let remote_url = remote
                .filter(|s| !s.trim().is_empty())
                .or_else(|| env_kiroku("REMOTE_URL"));
            if let Some(url) = remote_url {
                let resolved_tok = token
                    .filter(|s| !s.trim().is_empty())
                    .or_else(|| env_kiroku("REMOTE_TOKEN"))
                    .or_else(|| read_existing_http_token(&cfg))
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "Missing Bearer token for `--remote {url}`. Pass `--token <TOKEN>`, set KIROKU_REMOTE_TOKEN, or run `kiroku http-token` on the host."
                        )
                    })?;
                run_mcp_http_bridge_with_options(&cfg, &url, &resolved_tok, allow_insecure_http)?;
            } else {
                run_mcp_stdio(cfg, standalone)?;
            }
        }
        Commands::Daemon { http } => {
            let mut daemon_cfg = cfg;
            if let Some(addr) = http {
                daemon_cfg.http.enabled = true;
                if !addr.trim().is_empty() {
                    daemon_cfg.http.bind = addr.trim().to_string();
                }
            }
            run_daemon(daemon_cfg)?;
        }
        Commands::Boot {
            format,
            episodes,
            group_episodes,
            chapters,
            facts,
            budget,
            stage,
            post_compact,
        } => {
            if post_compact {
                let out = kiroku::setup::run_post_compact_hook(
                    &cfg,
                    "generic",
                    cli.agent.as_deref(),
                    budget,
                    "text",
                    None,
                )?;
                println!("{out}");
            } else {
                let eff_budget = budget.unwrap_or(cfg.brief_budget_bytes).clamp(
                    kiroku::config::MIN_BRIEF_BUDGET_BYTES,
                    kiroku::config::MAX_BRIEF_BUDGET_BYTES,
                );
                let store = ChronicleStore::open(cfg)?;
                let is_stage2 = matches!(
                    stage.trim().to_lowercase().as_str(),
                    "context" | "stage2" | "2"
                );
                let eff_eps = if format == "brief" {
                    episodes.max(6)
                } else {
                    episodes
                };
                let eff_grp = if format == "brief" {
                    group_episodes.max(4)
                } else {
                    group_episodes
                };
                let eff_chs = if format == "brief" {
                    chapters.max(4)
                } else {
                    chapters
                };
                let eff_facts = if format == "brief" {
                    facts.max(16)
                } else {
                    facts
                };
                let payload =
                    store.boot(cli.agent.as_deref(), eff_eps, eff_grp, eff_chs, eff_facts)?;
                if format == "brief" {
                    if is_stage2 {
                        println!("{}", render_boot_stage2(&payload, eff_budget));
                    } else {
                        println!("{}", render_boot_brief(&payload, eff_budget));
                    }
                } else {
                    println!("{}", serde_json::to_string_pretty(&payload)?);
                }
            }
        }
        Commands::Hook { action } => {
            let read_hook_stdin_bounded = || -> (Option<String>, bool) {
                use std::io::{IsTerminal, Read};
                use std::sync::mpsc;
                use std::time::{Duration, Instant};
                if std::io::stdin().is_terminal() {
                    return (None, false);
                }
                let (tx, rx) = mpsc::channel::<Vec<u8>>();
                std::thread::spawn(move || {
                    let mut stdin = std::io::stdin().lock();
                    let mut chunk = [0u8; 4096];
                    let mut total = 0usize;
                    while total < 65_536 {
                        match stdin.read(&mut chunk) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                let take = n.min(65_536 - total);
                                total += take;
                                if tx.send(chunk[..take].to_vec()).is_err() {
                                    break;
                                }
                            }
                        }
                    }
                });
                let deadline = Instant::now() + Duration::from_millis(250);
                let mut acc: Vec<u8> = Vec::new();
                let mut timed_out = false;
                loop {
                    let rem = deadline.saturating_duration_since(Instant::now());
                    if rem.is_zero() {
                        timed_out = true;
                        break;
                    }
                    match rx.recv_timeout(rem) {
                        Ok(bytes) => {
                            acc.extend_from_slice(&bytes);
                            if let Ok(s) = std::str::from_utf8(&acc) {
                                let trimmed = s.trim();
                                if !trimmed.is_empty()
                                    && serde_json::from_str::<serde_json::Value>(trimmed).is_ok()
                                {
                                    break;
                                }
                            }
                            if acc.len() >= 65_536 {
                                break;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            timed_out = true;
                            break;
                        }
                    }
                }
                let got_bytes = acc.iter().any(|b| !b.is_ascii_whitespace());
                let parsed_text = String::from_utf8(acc).ok().filter(|s| !s.trim().is_empty());
                let has_valid_json = parsed_text
                    .as_deref()
                    .is_some_and(|s| serde_json::from_str::<serde_json::Value>(s.trim()).is_ok());
                if has_valid_json {
                    (parsed_text, false)
                } else if timed_out || got_bytes {
                    (None, true)
                } else {
                    (parsed_text, false)
                }
            };
            match action {
                HookAction::PostCompact {
                    harness,
                    agent_id,
                    budget,
                    format,
                } => {
                    let (stdin_json, stdin_timed_out) = read_hook_stdin_bounded();
                    let out = kiroku::setup::run_post_compact_hook_with_stdin_state(
                        &cfg,
                        &harness,
                        agent_id.as_deref().or(cli.agent.as_deref()),
                        budget,
                        &format,
                        stdin_json.as_deref(),
                        stdin_timed_out,
                    )?;
                    println!("{out}");
                }
                HookAction::SessionStart {
                    harness,
                    agent_id,
                    budget,
                    format,
                } => {
                    let (stdin_json, stdin_timed_out) = read_hook_stdin_bounded();
                    let out = kiroku::setup::run_session_start_hook_with_stdin_state(
                        &cfg,
                        &harness,
                        agent_id.as_deref().or(cli.agent.as_deref()),
                        budget,
                        &format,
                        stdin_json.as_deref(),
                        stdin_timed_out,
                    )?;
                    println!("{out}");
                }
            }
        }
        Commands::Search {
            query,
            scopes,
            author,
            category,
            thread_kind,
            date_from,
            date_to,
            as_of,
            include_superseded,
            epistemic_status,
            investigation_status,
            mode,
            limit,
        } => {
            let store = ChronicleStore::open(cfg)?;
            let hits = store.search(
                &query,
                SearchOpts {
                    scopes,
                    author_agent: author.as_deref(),
                    category: category.as_deref(),
                    thread_kind: thread_kind.as_deref(),
                    caller_agent: cli.agent.as_deref(),
                    date_from: date_from.as_deref(),
                    date_to: date_to.as_deref(),
                    as_of: as_of.as_deref(),
                    include_superseded,
                    epistemic_status: epistemic_status.as_deref(),
                    investigation_status: investigation_status.as_deref(),
                    mode: &mode,
                    limit,
                    ..SearchOpts::default()
                },
            )?;
            println!("{}", serde_json::to_string_pretty(&hits)?);
        }
        Commands::Read {
            item_type,
            item_id,
            context_window,
            include_source_episodes,
            depth,
        } => {
            let store = ChronicleStore::open(cfg)?;
            let res = store.read_item_with_depth(
                &item_type,
                &item_id,
                context_window,
                include_source_episodes,
                depth.clamp(1, 2),
                cli.agent.as_deref(),
            )?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Extract {
            all_harnesses,
            include_subagents,
            date_from,
            date_to,
            index,
            embed,
        } => {
            let _backup_lock =
                kiroku::daemon::FileLock::acquire_exclusive(&cfg.data_dir.join(".backup.lock"))?;
            let mut out = serde_json::Map::new();
            let existing_known = if all_harnesses && index && cfg.db_path().is_file() {
                ChronicleStore::open(cfg.clone())
                    .ok()
                    .and_then(|s| s.existing_native_conversation_ids().ok())
            } else {
                None
            };
            let turns = if all_harnesses {
                let res = extract_all_harnesses_with_known(
                    &cfg,
                    include_subagents,
                    date_from.as_deref(),
                    date_to.as_deref(),
                    existing_known.as_ref(),
                );
                out.insert(
                    "extracted".into(),
                    json!({
                        "all_harnesses": true,
                        "counts": res.counts,
                        "by_agent": res.by_agent,
                    }),
                );
                res.turns
            } else {
                let turns = extract_antigravity_transcripts(
                    &cfg,
                    include_subagents,
                    date_from.as_deref(),
                    date_to.as_deref(),
                );
                out.insert(
                    "extracted".into(),
                    json!({
                        "all_harnesses": false,
                        "turns": turns.len(),
                    }),
                );
                turns
            };
            if index {
                let mut bulk_cfg = cfg.clone();
                if embed {
                    apply_bulk_embed_tuning(&mut bulk_cfg);
                }
                let store = ChronicleStore::open(bulk_cfg)?;
                let idx_res = store.index_raw_turns(&turns, embed)?;
                out.insert("raw_index".into(), idx_res);
                if all_harnesses {
                    let dedup_res = store.purge_duplicate_t3_raw_turns(&cfg.t3_userdata_dir)?;
                    out.insert("t3_dedup".into(), dedup_res);
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::Value::Object(out))?
            );
        }
        Commands::Backup {
            dest,
            keep_daily,
            keep_weekly,
            include_slim,
            include_transcripts,
            transcript_dest,
            vault_dir,
            no_push,
            no_vault_replays,
        } => {
            let Some(_backup_lock) = BackupRunLock::try_acquire(&cfg.data_dir)? else {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "skipped": true,
                        "reason": "backup_already_running",
                    }))?
                );
                return Ok(());
            };
            let default_dests = kiroku::backup::configured_backup_dests(&cfg);
            let dests = parse_path_list(&dest, "BACKUP_DIRS", default_dests);
            let eff_keep_daily = keep_daily.unwrap_or(cfg.backup.keep_daily).max(1);
            let eff_keep_weekly = keep_weekly.unwrap_or(cfg.backup.keep_weekly).max(1);
            let eff_include_slim = include_slim || cfg.backup.include_slim;
            let eff_include_transcripts = include_transcripts || cfg.backup.include_transcripts;
            let eff_push = !no_push && cfg.backup.vault_push;
            let eff_vault_replays = !no_vault_replays && cfg.backup.vault_replays;
            let mut out = serde_json::Map::new();
            out.insert(
                "chronicle".into(),
                backup_chronicle(
                    &cfg,
                    &dests,
                    eff_keep_daily,
                    eff_keep_weekly,
                    eff_include_slim,
                )?,
            );
            if eff_include_transcripts {
                let default_tr_dests = kiroku::backup::configured_transcript_dests(&cfg, &dests);
                let tr_dests =
                    parse_path_list(&transcript_dest, "TRANSCRIPT_BACKUP_DIRS", default_tr_dests);
                out.insert(
                    "transcript_replays".into(),
                    backup_transcript_replays(&cfg, &tr_dests)?,
                );
            }
            let vd = vault_dir
                .or_else(|| env_kiroku("VAULT_DIR"))
                .or_else(|| cfg.backup.vault_dir.clone())
                .filter(|s| !s.trim().is_empty());
            if let Some(vraw) = vd {
                match sync_offsite_vault(&cfg, &expand_tilde(&vraw), eff_push, eff_vault_replays) {
                    Ok(v) => {
                        out.insert("offsite_vault".into(), v);
                    }
                    Err(e) => {
                        out.insert(
                            "offsite_vault".into(),
                            json!({ "status": "error", "error": e.to_string() }),
                        );
                    }
                }
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::Value::Object(out))?
            );
        }
        Commands::BackupStatus => {
            println!(
                "{}",
                serde_json::to_string_pretty(&backup_status_report(&cfg))?
            );
        }
        Commands::Restore {
            snapshot,
            no_rebuild_index,
            embed,
        } => {
            let res = restore_chronicle(&cfg, &expand_tilde(&snapshot), !no_rebuild_index, embed)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::VaultSync {
            vault_dir,
            no_push,
            no_replays,
        } => {
            let vd = vault_dir
                .or_else(|| env_kiroku("VAULT_DIR"))
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| anyhow::anyhow!("Provide --vault-dir or set KIROKU_VAULT_DIR"))?;
            let _backup_lock =
                kiroku::daemon::FileLock::acquire_exclusive(&cfg.data_dir.join(".backup.lock"))?;
            let res = sync_offsite_vault(&cfg, &expand_tilde(&vd), !no_push, !no_replays)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::RebuildFts { scopes } => {
            let store = ChronicleStore::open(cfg)?;
            let sc_refs: Vec<&str> = match &scopes {
                Some(v) => v.iter().map(String::as_str).collect(),
                None => VALID_SCOPES.to_vec(),
            };
            let res = store.rebuild_fts(&sc_refs)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "rebuilt": res }))?
            );
        }
        Commands::EmbedMissing {
            scopes,
            batch_size,
            rechunk,
            repack,
            vacuum,
        } => {
            let mut bulk_cfg = cfg;
            apply_bulk_embed_tuning(&mut bulk_cfg);
            let sc_refs: Vec<&str> = match &scopes {
                Some(v) => v.iter().map(String::as_str).collect(),
                None => VALID_SCOPES.to_vec(),
            };
            if repack {
                if vacuum {
                    std::fs::create_dir_all(&bulk_cfg.data_dir)?;
                    let _restore_lock = kiroku::daemon::FileLock::acquire_exclusive(
                        &kiroku::daemon::restore_lock_path(&bulk_cfg.data_dir),
                    )?;
                    let _daemon_stopped = kiroku::daemon::stop_daemon_if_running(
                        &bulk_cfg.socket_path,
                        &bulk_cfg.data_dir,
                    )?;
                    let store = ChronicleStore::open_for_daemon(bulk_cfg)?;
                    let repack_res = store.repack_embeddings(&sc_refs, true)?;
                    println!("{}", serde_json::to_string_pretty(&repack_res)?);
                } else {
                    let store = ChronicleStore::open(bulk_cfg)?;
                    let repack_res = store.repack_embeddings(&sc_refs, false)?;
                    println!("{}", serde_json::to_string_pretty(&repack_res)?);
                }
                return Ok(());
            }
            let store = ChronicleStore::open(bulk_cfg)?;
            let report = store.embed_missing_report_with_options(&sc_refs, batch_size, rechunk)?;
            if report.skipped_locked {
                eprintln!(
                    "[kiroku] Another embed-missing process already holds .embed_missing.lock; skipping duplicate backfill."
                );
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "embedded": report.embedded,
                    "failed": report.failed,
                    "chunks": report.chunks,
                    "rechunk": rechunk,
                    "skipped_locked": report.skipped_locked,
                    "scopes": sc_refs,
                }))?
            );
        }
        Commands::Compact {
            no_repack_embeddings,
            no_vacuum,
        } => {
            std::fs::create_dir_all(&cfg.data_dir)?;
            let _restore_lock = kiroku::daemon::FileLock::acquire_exclusive(
                &kiroku::daemon::restore_lock_path(&cfg.data_dir),
            )?;
            let daemon_stopped =
                kiroku::daemon::stop_daemon_if_running(&cfg.socket_path, &cfg.data_dir)?;
            let store = ChronicleStore::open_for_daemon(cfg)?;
            let emb_res = if no_repack_embeddings {
                serde_json::Value::Null
            } else {
                store.repack_embeddings(VALID_SCOPES, false)?
            };
            let raw_res = store.compact_raw_storage(true, !no_vacuum)?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({
                    "daemon_stopped": daemon_stopped,
                    "embeddings": emb_res,
                    "raw_index": raw_res,
                }))?
            );
        }
        Commands::Gc {
            apply,
            include_extracted,
        } => {
            let res = kiroku::backup::run_stale_artifact_gc(&cfg, apply, include_extracted)?;
            println!("{}", serde_json::to_string_pretty(&res)?);
        }
        Commands::Pending {
            agent,
            idle_mins,
            limit,
            include_trivial,
            emit_prompt,
            mark_reviewed,
            exit_code,
        } => {
            let store = ChronicleStore::open(cfg)?;
            if let Some(ag) = agent {
                if mark_reviewed {
                    let res =
                        store.mark_reviewed(Some(&ag), None, idle_mins, "cli mark_reviewed")?;
                    println!("{}", serde_json::to_string_pretty(&res)?);
                } else {
                    let res = store.pending_consolidation(
                        Some(&ag),
                        idle_mins,
                        limit,
                        include_trivial,
                    )?;
                    let due = res["reflection_due"].as_bool().unwrap_or(false);
                    if exit_code {
                        if !due {
                            std::process::exit(2);
                        }
                    } else if emit_prompt {
                        if due {
                            print!("{}", ChronicleStore::render_reflection_prompt(&res));
                        }
                    } else {
                        println!("{}", serde_json::to_string_pretty(&res)?);
                    }
                }
            } else {
                if mark_reviewed || emit_prompt {
                    anyhow::bail!("--mark-reviewed and --emit-prompt require --agent <lineage_id>");
                }
                let res = store.pending_summary_all_agents(idle_mins, include_trivial)?;
                let any_due = res["any_due"].as_bool().unwrap_or(false);
                if exit_code {
                    if !any_due {
                        std::process::exit(2);
                    }
                } else {
                    println!("{}", serde_json::to_string_pretty(&res)?);
                }
            }
        }
        Commands::SyncMarkdown => {
            let store = ChronicleStore::open(cfg)?;
            let res = store.sync_markdown_all()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&json!({ "synced": res }))?
            );
        }
    }
    Ok(())
}

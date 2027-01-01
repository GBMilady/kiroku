//! Configuration, `<data_dir>/config.toml`, cross-platform paths, and lineage normalization.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use sha2::{Digest, Sha256};

pub const DEFAULT_EMBEDDING_MODEL: &str = "BAAI/bge-base-en-v1.5";
pub const LEGACY_DEFAULT_EMBEDDING_MODEL: &str = "BAAI/bge-small-en-v1.5";
pub const DEFAULT_AGENT_ID: &str = "default";
pub const GROUP_SCOPE: &str = "group";
pub const USER_SCOPE: &str = "user";
pub const DEFAULT_HTTP_BIND: &str = "127.0.0.1:47717";

const GENERIC_OS_USERNAMES: &[&str] = &[
    "root",
    "admin",
    "administrator",
    "runner",
    "ubuntu",
    "nobody",
    "system",
    "kiroku",
    "app",
    "appuser",
    "node",
    "daemon",
    "vscode",
    "codespace",
];

/// Deduplicate and normalize `[user] aliases` case-insensitively while always ensuring `"user"`
/// is present first.
pub fn normalize_user_aliases(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![USER_SCOPE.to_string()];
    let mut seen: std::collections::HashSet<String> =
        std::collections::HashSet::from([USER_SCOPE.to_string()]);
    for item in raw {
        let trimmed = item.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lc = trimmed.to_ascii_lowercase();
        if seen.insert(lc) {
            out.push(trimmed.to_string());
        }
    }
    out
}

/// Comparison key for a workspace label.
///
/// Windows paths (drive-letter or UNC) are case-insensitive and may arrive
/// with either separator style (e.g. `D:\\Proj` from one session and
/// `d:/Proj` from another), so they are lowercased with `/` separators and
/// no trailing slash. Other workspace labels (basenames, as produced by
/// the extractors) compare case-insensitively, matching
/// `[workspace_aliases]` routing. Callers keep the original spelling for
/// display and group/match on this key.
pub fn workspace_comparison_key(workspace: &str) -> String {
    let trimmed = workspace.trim();
    let bytes = trimmed.as_bytes();
    let is_drive = bytes.len() >= 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes.len() == 2 || bytes[2] == b'\\' || bytes[2] == b'/');
    let is_unc = trimmed.starts_with("\\\\") || trimmed.starts_with("//");
    if !is_drive && !is_unc {
        return trimmed.replace('\\', "/").to_lowercase();
    }
    let mut key = trimmed.replace('\\', "/").to_lowercase();
    while key.len() > 1 && key.ends_with('/') {
        // Keep a bare drive root (`d:/`) intact.
        if key.len() == 3 && key.as_bytes()[1] == b':' {
            break;
        }
        key.pop();
    }
    key
}

/// Normalise a `[workspace_aliases]` key (`<workspace>` or
/// `<workspace>:<lineage>`) the same way `apply_workspace_alias`
/// normalises its candidates, so a Windows path written with backslashes,
/// a trailing slash, or a capital drive letter still matches.
fn normalize_workspace_alias_key(key: &str) -> String {
    let trimmed = key.trim();
    let bytes = trimmed.as_bytes();
    // Skip any leading Windows drive colon (`C:`) when splitting `<workspace>:<lineage>`.
    let search_from = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        2
    } else {
        0
    };
    if let Some(rel) = trimmed[search_from..].rfind(':') {
        let split_at = search_from + rel;
        let ws = workspace_comparison_key(&trimmed[..split_at]);
        let ag = trimmed[split_at + 1..].trim().to_lowercase();
        format!("{ws}:{ag}")
    } else {
        workspace_comparison_key(trimmed)
    }
}

/// Pure, cross-platform helper that picks a non-generic OS account name from primary/fallback
/// env vars or home-directory basename, skipping generic/CI usernames (`root`, `admin`,
/// `administrator`, `runner`, `ubuntu`, `nobody`, `system`) and `"user"`.
pub fn detect_os_username_from(
    env_primary: Option<&str>,
    env_fallback: Option<&str>,
    home_path: Option<&Path>,
) -> Option<String> {
    let candidates = [
        env_primary.map(str::to_string),
        env_fallback.map(str::to_string),
        home_path
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(str::to_string),
    ];
    for cand in candidates.into_iter().flatten() {
        let trimmed = cand.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lc = trimmed.to_ascii_lowercase();
        if lc == USER_SCOPE || GENERIC_OS_USERNAMES.contains(&lc.as_str()) {
            continue;
        }
        return Some(trimmed.to_string());
    }
    None
}

/// Derive default `[user] aliases` for the current host (always `["user"]`, plus the local
/// OS username when it is non-generic).
pub fn default_user_aliases_for_host() -> Vec<String> {
    #[cfg(windows)]
    let detected = detect_os_username_from(
        env::var("USERNAME").ok().as_deref(),
        None,
        env::var("USERPROFILE").ok().map(PathBuf::from).as_deref(),
    );
    #[cfg(not(windows))]
    let detected = detect_os_username_from(
        env::var("USER").ok().as_deref(),
        env::var("LOGNAME").ok().as_deref(),
        Some(home_dir().as_path()),
    );
    let mut out = vec![USER_SCOPE.to_string()];
    if let Some(name) = detected {
        out.push(name);
    }
    normalize_user_aliases(&out)
}

fn slug_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"[^a-z0-9_-]+").expect("valid regex"))
}

/// Read an environment variable preferring `KIROKU_<SUFFIX>`, falling back to legacy `NEON_CHRONICLE_<SUFFIX>`.
pub fn env_kiroku(suffix: &str) -> Option<String> {
    env::var(format!("KIROKU_{suffix}"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            env::var(format!("NEON_CHRONICLE_{suffix}"))
                .ok()
                .filter(|s| !s.trim().is_empty())
        })
}

/// Like [`env_kiroku`], but preserves an explicit empty value (`""`) when the variable is set
/// (needed for `KIROKU_EMBED_QUERY_PREFIX=""` / `KIROKU_EMBED_DOC_PREFIX=""` to disable defaults).
pub fn env_kiroku_allow_empty(suffix: &str) -> Option<String> {
    env::var(format!("KIROKU_{suffix}"))
        .ok()
        .or_else(|| env::var(format!("NEON_CHRONICLE_{suffix}")).ok())
}

/// Detect the host's local IANA timezone (falling back cleanly to UTC).
pub fn detect_local_timezone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_string())
}

/// Platform-appropriate ONNX Runtime shared library filename.
pub fn ort_library_filename() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "libonnxruntime.dylib"
    }
    #[cfg(target_os = "windows")]
    {
        "onnxruntime.dll"
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        "libonnxruntime.so"
    }
}

/// Optional user configuration loaded from `<data_dir>/config.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FileConfig {
    #[serde(default)]
    pub defaults: DefaultsSection,
    #[serde(default)]
    pub user: UserSection,
    #[serde(default)]
    pub aliases: HashMap<String, String>,
    #[serde(default)]
    pub workspace_aliases: HashMap<String, String>,
    #[serde(default)]
    pub embedder: EmbedderSection,
    #[serde(default)]
    pub search: SearchSection,
    #[serde(default)]
    pub boot: BootSection,
    #[serde(default)]
    pub core: CoreSection,
    #[serde(default)]
    pub watcher: WatcherSection,
    #[serde(default)]
    pub sleep: SleepSection,
    #[serde(default)]
    pub backup: BackupSection,
    #[serde(default)]
    pub markdown: MarkdownSection,
    #[serde(default)]
    pub updates: UpdatesSection,
    #[serde(default)]
    pub paths: PathsSection,
    #[serde(default)]
    pub integrity: IntegritySection,
    #[serde(default)]
    pub http: HttpSection,
    #[serde(default)]
    pub reranker: RerankerSection,
    #[serde(default)]
    pub rigor: RigorSection,
}

fn default_http_bind() -> String {
    DEFAULT_HTTP_BIND.to_string()
}

/// Optional MCP Streamable HTTP listener configuration for remote/Tailscale sharing
/// and Windows shared-daemon mode. Always requires Bearer token authentication.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpSection {
    /// Enable the Streamable HTTP listener inside `kiroku daemon` (default: false; opt-in).
    #[serde(default)]
    pub enabled: bool,
    /// Bind address (default `"127.0.0.1:47717"`; set e.g. `"100.x.y.z:47717"` for Tailscale).
    #[serde(default = "default_http_bind")]
    pub bind: String,
    /// Optional path to a `0600` Bearer token file; if unset, auto-generates `<data_dir>/.http_token`.
    #[serde(default)]
    pub token_file: Option<String>,
    /// Optional explicit browser `Origin` allowlist (by default, browser `Origin` headers are rejected
    /// to prevent localhost CSRF/DNS-rebinding; non-browser MCP clients omit `Origin`).
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    /// Optional single-lineage principal lock for non-loopback HTTP MCP endpoints (default: `None`,
    /// meaning remote Bearer/HMAC holders have trusted-owner multi-lineage scope while `chronicle/*`
    /// remains loopback-only). When set (e.g. `"neon"`), non-loopback HTTP MCP calls are strictly
    /// pinned to this lineage and requests naming a different `agent_id`/`author_agent` are rejected.
    #[serde(default)]
    pub locked_agent_id: Option<String>,
}

impl Default for HttpSection {
    fn default() -> Self {
        Self {
            enabled: false,
            bind: default_http_bind(),
            token_file: None,
            allowed_origins: Vec::new(),
            locked_agent_id: None,
        }
    }
}

/// Optional cross-encoder reranker applied to the top RRF candidates of hybrid/semantic search.
/// Any reranker error or timeout falls back to the RRF order; search never fails because of it.
#[derive(Debug, Clone, Serialize, Deserialize)]
/// Optional HTTP cross-encoder reranker stage (`[reranker]`).
///
/// Privacy note: cross-agent visibility is enforced before reranking (another agent's private
/// items are never sent), while the calling agent's own `visibility = "private"` items *are*
/// sent during their own search. Point `url` at a local/trusted server if you store sensitive
/// private episodes.
pub struct RerankerSection {
    /// Enable the reranker stage (default: false; opt-in).
    #[serde(default)]
    pub enabled: bool,
    /// Only `"http"` (a `/v1/rerank` endpoint: llama-server `--reranking`, TEI, Infinity, Jina) for now.
    #[serde(default = "default_reranker_backend")]
    pub backend: String,
    /// Full endpoint URL, e.g. `"http://127.0.0.1:8080/v1/rerank"`.
    #[serde(default)]
    pub url: Option<String>,
    /// Model name sent in the request body (gateways such as LiteLLM/Ollama route on it).
    #[serde(default)]
    pub model: Option<String>,
    /// Optional Bearer token (env override `KIROKU_RERANK_HTTP_KEY`).
    #[serde(default)]
    pub api_key: Option<String>,
    /// How many top RRF candidates to rerank (default 50).
    #[serde(default = "default_reranker_candidates")]
    pub candidates: usize,
    /// Per-document character cap on what is sent to the reranker (default 1500; CJK text is
    /// ~1 token/char and llama.cpp rerankers reject query+document pairs over their ubatch).
    /// Long items send their header plus the window of this size that best overlaps the query.
    #[serde(default = "default_reranker_max_doc_chars")]
    pub max_doc_chars: usize,
    /// Whole-request timeout in seconds (default 20).
    #[serde(default = "default_reranker_timeout_secs")]
    pub timeout_secs: u64,
}

fn default_reranker_backend() -> String {
    "http".to_string()
}
fn default_reranker_candidates() -> usize {
    50
}
fn default_reranker_max_doc_chars() -> usize {
    1500
}
fn default_reranker_timeout_secs() -> u64 {
    20
}

impl Default for RerankerSection {
    fn default() -> Self {
        Self {
            enabled: false,
            backend: default_reranker_backend(),
            url: None,
            model: None,
            api_key: None,
            candidates: default_reranker_candidates(),
            max_doc_chars: default_reranker_max_doc_chars(),
            timeout_secs: default_reranker_timeout_secs(),
        }
    }
}

/// Optional, opt-in Research Rigor Layer & Taste-Driven Sleep Discovery (`[rigor]`).
/// Off by default so everyday autobiographical memory stays 100% zero-friction.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigorSection {
    /// `"off"` (default) | `"advisory"` | `"strict"`
    #[serde(default = "default_rigor_mode")]
    pub mode: String,
    /// Episode categories where rigor applies when `mode != "off"`.
    /// Never enforced on `relational` / `creative` / `self_model` / `group_event` unless explicitly listed.
    #[serde(default = "default_rigor_categories")]
    pub categories: Vec<String>,
    /// Optional project allowlist (empty = all projects matching `categories`).
    #[serde(default)]
    pub projects: Vec<String>,
    /// Fact scoping when `mode != "off"`: `"non_user_group"` (default) | `"projects_only"` | `"off"`.
    #[serde(default = "default_rigor_fact_scope")]
    pub fact_scope: String,
    /// Mechanical write-time prior-art hybrid search (active when mode is `"advisory"` or `"strict"`).
    #[serde(default = "default_rigor_true")]
    pub prior_art_on_write: bool,
    /// Top-k prior-art matches returned on write (default 3, clamped 1..=10).
    #[serde(default = "default_rigor_prior_art_top_k")]
    pub prior_art_top_k: usize,
    /// Optional cosine similarity floor override for semantic prior-art (unset => v1.3.0 model-aware `min_similarity`).
    #[serde(default)]
    pub prior_art_min_similarity: Option<f32>,
    /// Queue drift review cue if an in-scope pinned episode lacks `confirmed` status.
    #[serde(default = "default_rigor_true")]
    pub gate_pinned_unverified: bool,
    /// Surface drift if a `speculation`/`inferred` claim becomes load-bearing.
    #[serde(default = "default_rigor_true")]
    pub gate_core_speculation: bool,
    /// Check active empirical tracks for unverified load-bearing premises during sleep.
    #[serde(default = "default_rigor_true")]
    pub sleep_drift_audit: bool,
    /// Selective cross-project reopening / Morning Eureka sweep during sleep.
    #[serde(default = "default_rigor_true")]
    pub sleep_eureka_sweep: bool,
    /// Allow a freshly confirmed breakthrough matching a parked `reconsider_if` item to wake sleep
    /// proactively (default false: hitchhike only on already-due sleep cycles = 0 idle LLM tokens).
    #[serde(default)]
    pub eureka_wake_sleep: bool,
    /// Minimum tagged in-scope items before running tag-entropy collapse diagnostics (default 10).
    #[serde(default = "default_rigor_entropy_min_samples")]
    pub entropy_min_samples: usize,
    /// Normalized Shannon entropy floor (0..1) below which tag collapse is flagged (default 0.35).
    #[serde(default = "default_rigor_entropy_min_normalized")]
    pub entropy_min_normalized: f64,
    /// Single-tag share ceiling (0..1) above which tag collapse is flagged (default 0.85).
    #[serde(default = "default_rigor_entropy_max_dominant_share")]
    pub entropy_max_dominant_share: f64,
}

fn default_rigor_mode() -> String {
    "off".to_string()
}
fn default_rigor_categories() -> Vec<String> {
    vec!["engineering".to_string(), "research".to_string()]
}
fn default_rigor_fact_scope() -> String {
    "non_user_group".to_string()
}
fn default_rigor_true() -> bool {
    true
}
fn default_rigor_prior_art_top_k() -> usize {
    3
}
fn default_rigor_entropy_min_samples() -> usize {
    10
}
fn default_rigor_entropy_min_normalized() -> f64 {
    0.35
}
fn default_rigor_entropy_max_dominant_share() -> f64 {
    0.85
}

impl Default for RigorSection {
    fn default() -> Self {
        Self {
            mode: default_rigor_mode(),
            categories: default_rigor_categories(),
            projects: Vec::new(),
            fact_scope: default_rigor_fact_scope(),
            prior_art_on_write: true,
            prior_art_top_k: default_rigor_prior_art_top_k(),
            prior_art_min_similarity: None,
            gate_pinned_unverified: true,
            gate_core_speculation: true,
            sleep_drift_audit: true,
            sleep_eureka_sweep: true,
            eureka_wake_sleep: false,
            entropy_min_samples: default_rigor_entropy_min_samples(),
            entropy_min_normalized: default_rigor_entropy_min_normalized(),
            entropy_max_dominant_share: default_rigor_entropy_max_dominant_share(),
        }
    }
}

impl RigorSection {
    pub fn normalized_mode(&self) -> &'static str {
        match self.mode.trim().to_ascii_lowercase().as_str() {
            "advisory" => "advisory",
            "strict" => "strict",
            _ => "off",
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.normalized_mode() != "off"
    }

    pub fn is_strict(&self) -> bool {
        self.normalized_mode() == "strict"
    }

    pub fn is_advisory(&self) -> bool {
        self.normalized_mode() == "advisory"
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UserSection {
    /// Case-insensitive subject aliases treated as referring to the user for `kiroku_read("user", "profile")`
    /// and `kiroku_boot` user-fact counts (`"user"` is always included automatically).
    #[serde(default)]
    pub aliases: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct IntegritySection {
    /// Optional path to an external secret key file (stored outside `<data_dir>`) to upgrade
    /// the per-lineage hash chain from SHA-256 to keyed HMAC-SHA256.
    pub key_file: Option<String>,
}

fn load_integrity_key(
    sec: &IntegritySection,
    data_dir: &Path,
) -> (Option<Vec<u8>>, Option<String>) {
    if let Some(raw) = env_kiroku("INTEGRITY_KEY") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            return (Some(trimmed.as_bytes().to_vec()), None);
        }
    }
    let raw_path = env_kiroku("INTEGRITY_KEY_FILE").or_else(|| sec.key_file.clone());
    if let Some(rp) = raw_path {
        let s = rp.trim();
        if !s.is_empty() {
            let expanded = expand_tilde(s);
            let resolved = if expanded.is_absolute() {
                expanded
            } else {
                data_dir.join(expanded)
            };
            match fs::read_to_string(&resolved) {
                Ok(raw) => {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() {
                        return (
                            None,
                            Some(format!(
                                "Configured integrity key file {} is empty",
                                resolved.display()
                            )),
                        );
                    }
                    return (Some(trimmed.as_bytes().to_vec()), None);
                }
                Err(e) => {
                    return (
                        None,
                        Some(format!(
                            "Configured integrity key file {} could not be read: {e}",
                            resolved.display()
                        )),
                    );
                }
            }
        }
    }
    (None, None)
}

/// How Kiroku enforces a sleep pass time limit (`[sleep]` or per-agent override).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepTimeoutMode {
    /// Target budget with live MCP wrap-up clock cues and a grace / stall-reap ceiling.
    #[default]
    Soft,
    /// Strict wall-clock cutoff (`SIGTERM` -> `SIGKILL` at the limit).
    Hard,
}

impl SleepTimeoutMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Soft => "soft",
            Self::Hard => "hard",
        }
    }

    pub fn parse_str(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "soft" => Ok(Self::Soft),
            "hard" => Ok(Self::Hard),
            other => Err(anyhow::anyhow!(
                "Invalid sleep timeout_mode {other:?}; expected one of: \"soft\", \"hard\""
            )),
        }
    }
}

/// Per-agent tool capability policy for unattended sleep consolidation & independent dream-time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SleepToolPolicy {
    /// Pure memory consolidation only — zero shell, filesystem, or web tools.
    #[default]
    KirokuOnly,
    /// Epistemic sleep — local read-only inspection + Kiroku MCP (web off unless `allow_web = true`).
    ReadOnly,
    /// Dream-lab independent activity — full harness tools inside `workdir` with optional `agenda`.
    Autonomous,
}

impl SleepToolPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::KirokuOnly => "kiroku_only",
            Self::ReadOnly => "read_only",
            Self::Autonomous => "autonomous",
        }
    }

    pub fn parse_str(raw: &str) -> anyhow::Result<Self> {
        match raw.trim().to_lowercase().as_str() {
            "kiroku_only" | "kiroku-only" => Ok(Self::KirokuOnly),
            "read_only" | "read-only" => Ok(Self::ReadOnly),
            "autonomous" => Ok(Self::Autonomous),
            other => Err(anyhow::anyhow!(
                "Invalid sleep tool_policy {other:?}; expected one of: \"kiroku_only\", \"read_only\", \"autonomous\""
            )),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SleepAgentConfig {
    pub agent_id: String,
    /// Harness CLI to invoke: agy | claude | codex | opencode | grok | omp | pi | cursor | hermes
    pub harness: String,
    /// Optional explicit model ID passed via `--model` / `-m`
    #[serde(default)]
    pub model: Option<String>,
    /// Optional named profile (used by `harness = "hermes"` -> `hermes -p <profile> ...`)
    #[serde(default)]
    pub profile: Option<String>,
    /// Explicit opt-in required for harnesses whose headless CLI cannot mechanically restrict
    /// tools for the requested `tool_policy` (e.g. `kiroku_only` on codex/omp/cursor).
    /// On mechanically scoped harnesses (`claude`, `hermes`, `grok`, `opencode`, `pi`, `agy`),
    /// setting `allow_unrestricted_tools = true` without an explicit `tool_policy` also unlocks
    /// full tools (`autonomous`) instead of keeping them locked to Kiroku MCP.
    #[serde(default)]
    pub allow_unrestricted_tools: bool,
    /// Optional tool capability tier: `"kiroku_only"` (default) | `"read_only"` | `"autonomous"`.
    #[serde(default)]
    pub tool_policy: Option<String>,
    /// Allow read-only web lookup (`WebSearch`/`WebFetch` on Claude, `web` toolset on Hermes)
    /// when `tool_policy = "read_only"`. Default: false.
    #[serde(default)]
    pub allow_web: bool,
    /// Force single-pass execution instead of Pass 1 (`kiroku_only` raw transcript consolidation)
    /// followed by Pass 2 (`read_only` / `autonomous` independent activity). Default: false.
    #[serde(default)]
    pub single_pass: bool,
    /// When `tool_policy` is `"read_only"` or `"autonomous"`, also run Pass 2 dream-time on idle
    /// cycles (no new pending sessions/episodes) so the agent can verify open threads or pursue a
    /// curiosity from `personal_focus` / `agenda` and leave a morning episode. Default: false.
    #[serde(default)]
    pub dream_on_idle: bool,
    /// Optional working directory for Pass 2 (`read_only` / `autonomous`) independent activity
    /// (supports `~`). Pass 1 raw transcript consolidation ALWAYS runs in `<data_dir>/.sleep_sandbox`.
    #[serde(default)]
    pub workdir: Option<String>,
    /// Optional user-defined sleep/dream-time agenda or focus instructions for Pass 2.
    #[serde(default)]
    pub agenda: Option<String>,
    /// Optional per-lineage Pass 1 subprocess timeout override in seconds (defaults to `[sleep].timeout_secs`).
    #[serde(default)]
    pub timeout_secs: Option<u64>,
    /// Optional per-lineage Pass 1 timeout enforcement mode override (`"soft"` | `"hard"`).
    #[serde(default)]
    pub timeout_mode: Option<SleepTimeoutMode>,
    /// Optional per-lineage Pass 2 (dream-time) subprocess timeout override in seconds.
    #[serde(default)]
    pub pass2_timeout_secs: Option<u64>,
    /// Optional per-lineage Pass 2 (dream-time) timeout enforcement mode override (`"soft"` | `"hard"`).
    #[serde(default)]
    pub pass2_timeout_mode: Option<SleepTimeoutMode>,
}

impl SleepAgentConfig {
    /// Resolve this lineage's effective sleep subprocess timeout (falling back to `[sleep].timeout_secs`),
    /// clamped to `[30s, 86_400s]` so pathological config values cannot panic `Instant + Duration`.
    pub fn effective_timeout_secs(&self, global_timeout_secs: u64) -> u64 {
        self.timeout_secs
            .unwrap_or(global_timeout_secs)
            .clamp(30, 86_400)
    }

    /// Resolve this lineage's effective Pass 1 (consolidation) timeout and enforcement mode.
    pub fn effective_pass1_limit(&self, sleep: &SleepSection) -> (u64, SleepTimeoutMode) {
        let secs = self
            .timeout_secs
            .unwrap_or(sleep.timeout_secs)
            .clamp(30, 86_400);
        let mode = self.timeout_mode.unwrap_or(sleep.timeout_mode);
        (secs, mode)
    }

    /// Resolve this lineage's effective Pass 2 (dream-time) timeout and enforcement mode.
    /// Precedence:
    /// - duration: `self.pass2_timeout_secs` -> `sleep.pass2_timeout_secs` -> `self.timeout_secs` -> `sleep.timeout_secs` (clamped `30..=86_400`)
    /// - mode: `self.pass2_timeout_mode` -> `sleep.pass2_timeout_mode` -> `self.timeout_mode` -> `sleep.timeout_mode`
    pub fn effective_pass2_limit(&self, sleep: &SleepSection) -> (u64, SleepTimeoutMode) {
        let secs = self
            .pass2_timeout_secs
            .or(sleep.pass2_timeout_secs)
            .or(self.timeout_secs)
            .unwrap_or(sleep.timeout_secs)
            .clamp(30, 86_400);
        let mode = self
            .pass2_timeout_mode
            .or(sleep.pass2_timeout_mode)
            .or(self.timeout_mode)
            .unwrap_or(sleep.timeout_mode);
        (secs, mode)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepSection {
    /// Run native unattended first-person sleep consolidation inside the shared daemon (and via `kiroku sleep`).
    #[serde(default)]
    pub enabled: bool,
    /// Hours between sleep consolidation checks (default 12h, min 1h).
    #[serde(default = "default_sleep_interval_hours")]
    pub interval_hours: u64,
    /// Minimum session idle minutes before a session is considered settled (default 15m).
    #[serde(default = "default_sleep_idle_mins")]
    pub idle_mins: i64,
    /// Per-lineage Pass 1 consolidation subprocess timeout in seconds (default 300s).
    #[serde(default = "default_sleep_timeout_secs")]
    pub timeout_secs: u64,
    /// Pass 1 timeout enforcement mode: `"soft"` (default) or `"hard"`.
    #[serde(default)]
    pub timeout_mode: SleepTimeoutMode,
    /// Optional separate Pass 2 (dream-time) subprocess timeout in seconds (defaults to `timeout_secs`).
    #[serde(default)]
    pub pass2_timeout_secs: Option<u64>,
    /// Optional separate Pass 2 (dream-time) timeout enforcement mode (defaults to `timeout_mode`).
    #[serde(default)]
    pub pass2_timeout_mode: Option<SleepTimeoutMode>,
    /// Grace ceiling in seconds after a soft timeout before forced termination (default 300s;
    /// `0` = no hard timer cutoff, stall-reap only).
    #[serde(default = "default_sleep_soft_grace_secs")]
    pub soft_grace_secs: u64,
    /// Early cold-start stall watchdog in seconds (default 300s; `0` disables).
    /// If a sleep pass emits 0 bytes to its log AND triggers zero Kiroku MCP tool calls for
    /// that lineage within this window, Kiroku reaps it early as `startup_stall`.
    #[serde(default = "default_sleep_startup_stall_secs")]
    pub startup_stall_secs: u64,
    /// Configurable root sleep sandbox directory (supports `~`; defaults to `<data_dir>/.sleep_sandbox`).
    #[serde(default)]
    pub sandbox_dir: Option<String>,
    /// Experimental flag (default `false`): when `true`, agents without an explicit `agent.workdir`
    /// sequentially share `<sandbox_root>/shared` for Pass 2 under `.workspace.lock`.
    #[serde(default)]
    pub shared_workspace: bool,
    /// Explicit list of lineages to consolidate automatically (zero quota spent on unlisted lineages).
    #[serde(default)]
    pub agents: Vec<SleepAgentConfig>,
}

fn default_sleep_interval_hours() -> u64 {
    12
}
fn default_sleep_idle_mins() -> i64 {
    15
}
fn default_sleep_timeout_secs() -> u64 {
    300
}
fn default_sleep_soft_grace_secs() -> u64 {
    300
}
fn default_sleep_startup_stall_secs() -> u64 {
    300
}

impl Default for SleepSection {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_hours: default_sleep_interval_hours(),
            idle_mins: default_sleep_idle_mins(),
            timeout_secs: default_sleep_timeout_secs(),
            timeout_mode: SleepTimeoutMode::Soft,
            pass2_timeout_secs: None,
            pass2_timeout_mode: None,
            soft_grace_secs: default_sleep_soft_grace_secs(),
            startup_stall_secs: default_sleep_startup_stall_secs(),
            sandbox_dir: None,
            shared_workspace: false,
            agents: Vec::new(),
        }
    }
}

impl SleepSection {
    /// Resolve the global effective Pass 2 (dream-time) timeout in seconds, clamped to `[30, 86_400]`.
    pub fn effective_pass2_timeout_secs(&self) -> u64 {
        self.pass2_timeout_secs
            .unwrap_or(self.timeout_secs)
            .clamp(30, 86_400)
    }

    /// Resolve the global effective Pass 2 (dream-time) timeout enforcement mode.
    pub fn effective_pass2_timeout_mode(&self) -> SleepTimeoutMode {
        self.pass2_timeout_mode.unwrap_or(self.timeout_mode)
    }
    /// Sanitize an agent/lineage ID into a single safe ASCII path segment (`[a-z0-9_-]`),
    /// stripping/collapsing everything else and falling back to `"default"` if empty.
    /// Never returns `.`, `..`, or any path separator.
    pub fn sanitize_sandbox_segment(agent_id: &str) -> String {
        let lower = agent_id.trim().to_ascii_lowercase();
        let mut out = String::with_capacity(lower.len());
        let mut prev_sep = false;
        for ch in lower.chars() {
            if ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_' || ch == '-' {
                out.push(ch);
                prev_sep = false;
            } else if !out.is_empty() && !prev_sep {
                out.push('-');
                prev_sep = true;
            }
        }
        let trimmed = out.trim_matches('-');
        if trimmed.is_empty()
            || trimmed == "."
            || trimmed == ".."
            || trimmed.chars().all(|c| c == '-' || c == '_')
        {
            return DEFAULT_AGENT_ID.to_string();
        }
        let bounded = if trimmed.len() > 64 {
            trimmed[..64].trim_end_matches('-')
        } else {
            trimmed
        };
        if bounded.is_empty() || bounded.chars().all(|c| c == '-' || c == '_') {
            DEFAULT_AGENT_ID.to_string()
        } else {
            bounded.to_string()
        }
    }

    /// Resolve the root sleep sandbox directory: uses `sandbox_dir` (expanding `~`, joining relative
    /// paths onto `data_dir`) when configured and non-empty, else `<data_dir>/.sleep_sandbox`.
    /// Rejects any path containing `..` parent traversal components, falling back to `<data_dir>/.sleep_sandbox`.
    pub fn resolve_sandbox_root(&self, data_dir: &Path) -> PathBuf {
        if let Some(raw) = self
            .sandbox_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let expanded = expand_tilde(raw);
            if expanded
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                eprintln!(
                    "[kiroku] warning: refusing [sleep].sandbox_dir={raw:?} containing '..' path traversal; falling back to <data_dir>/.sleep_sandbox"
                );
                return data_dir.join(".sleep_sandbox");
            }
            if expanded.is_relative() {
                data_dir.join(expanded)
            } else {
                expanded
            }
        } else {
            data_dir.join(".sleep_sandbox")
        }
    }

    /// Resolve the per-lineage sleep sandbox subdirectory `<sandbox_root>/<sanitized_agent_id>`.
    pub fn resolve_agent_sandbox_dir(&self, data_dir: &Path, agent_id: &str) -> PathBuf {
        self.resolve_sandbox_root(data_dir)
            .join(Self::sanitize_sandbox_segment(agent_id))
    }

    /// Resolve an agent's Pass 2 working directory:
    /// returns `(path, is_managed_sandbox, is_shared_workspace)`.
    pub fn resolve_agent_workdir(
        &self,
        data_dir: &Path,
        agent_id: &str,
        explicit_workdir: Option<&str>,
    ) -> (PathBuf, bool, bool) {
        if let Some(raw) = explicit_workdir.map(str::trim).filter(|s| !s.is_empty()) {
            (expand_tilde(raw), false, false)
        } else if self.shared_workspace {
            (
                self.resolve_sandbox_root(data_dir).join("shared"),
                true,
                true,
            )
        } else {
            (
                self.resolve_agent_sandbox_dir(data_dir, agent_id),
                true,
                false,
            )
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupSection {
    /// Run native 3-2-1 WAL-safe backups inside the shared daemon (zero cron / launchd / Task Scheduler).
    #[serde(default)]
    pub enabled: bool,
    /// Hours between scheduled backups (default 6h, min 1h).
    #[serde(default = "default_backup_interval_hours")]
    pub interval_hours: u64,
    /// Backup destination directories (supports `~`; empty defaults to `<data_dir>/backups`).
    #[serde(default)]
    pub dest: Vec<String>,
    /// Daily snapshots to retain per destination (default 14).
    #[serde(default = "default_backup_keep_daily")]
    pub keep_daily: usize,
    /// Weekly snapshots to retain per destination (default 4).
    #[serde(default = "default_backup_keep_weekly")]
    pub keep_weekly: usize,
    /// Also write a slimmed `chronicle-slim.db.gz` snapshot without raw transcripts/embeddings.
    #[serde(default)]
    pub include_slim: bool,
    /// Mirror raw session transcript replays alongside database snapshots.
    #[serde(default)]
    pub include_transcripts: bool,
    /// Optional separate destinations for transcript replays (defaults to `dest` when empty).
    #[serde(default)]
    pub transcript_dest: Vec<String>,
    /// Optional private Git vault directory for offsite markdown + slim DB + redacted replay sync.
    #[serde(default)]
    pub vault_dir: Option<String>,
    /// Push to remote after committing in `vault_dir` (default true).
    #[serde(default = "default_backup_true")]
    pub vault_push: bool,
    /// Include redacted transcript replays in `vault_dir` (default true).
    #[serde(default = "default_backup_true")]
    pub vault_replays: bool,
    /// Include the plaintext `markdown/` mirror inside offsite vault syncs (default true; also requires `[markdown] enabled = true`).
    #[serde(default = "default_backup_true")]
    pub include_markdown: bool,
    /// Enforce owner-only Unix permissions (`0o700` dirs / `0o600` files) on backup snapshots, transcript replays, and vault files (default true).
    #[serde(default = "default_backup_true")]
    pub restrict_permissions: bool,
    /// Number of newest backup snapshots that retain the full DB with embedding vectors
    /// (`2` default; `0` = slim-only everywhere; `-1` = keep full DB on every snapshot).
    /// Older retained snapshots automatically demote to lossless `chronicle-slim` when present (Issue #37).
    #[serde(default = "default_backup_keep_full_snapshots")]
    pub keep_full_snapshots: i32,
    /// Snapshot archive compression codec: `"gzip"` (default for compatibility) or `"zstd"` (faster & smaller).
    /// `kiroku restore` transparently reads both `.zst` and `.gz` (Issue #37).
    #[serde(default = "default_backup_compression")]
    pub compression: String,
    /// Grace window in days before verified pre-migration rollback backups become eligible for
    /// delayed scheduled cleanup (default `3`, `0` = never auto-prune; Issue #38).
    #[serde(default = "default_pre_migration_retention_days")]
    pub pre_migration_retention_days: u64,
    /// Maximum number of commits retained in the offsite Git `vault_dir` before compacting older
    /// un-diffable binary `.db.{zst,gz}` / `.jsonl.{zst,gz}` history via `git commit-tree` +
    /// `git gc --prune=now` + `--force-with-lease` push (`3` default; `0` = unlimited append-only
    /// history without history rewrites; Issue #39).
    #[serde(default = "default_vault_keep_commits")]
    pub vault_keep_commits: usize,
}

fn default_backup_true() -> bool {
    true
}
fn default_backup_interval_hours() -> u64 {
    6
}
fn default_backup_keep_daily() -> usize {
    14
}
fn default_backup_keep_weekly() -> usize {
    4
}
fn default_backup_keep_full_snapshots() -> i32 {
    2
}
fn default_backup_compression() -> String {
    "gzip".to_string()
}
fn default_pre_migration_retention_days() -> u64 {
    3
}
fn default_vault_keep_commits() -> usize {
    3
}

/// Normalize `[backup] compression` (`"zstd"` | `"gzip"`).
pub fn normalize_backup_compression(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "zstd" | "zst" => "zstd".to_string(),
        _ => "gzip".to_string(),
    }
}

impl Default for BackupSection {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_hours: default_backup_interval_hours(),
            dest: Vec::new(),
            keep_daily: default_backup_keep_daily(),
            keep_weekly: default_backup_keep_weekly(),
            include_slim: false,
            include_transcripts: false,
            transcript_dest: Vec::new(),
            vault_dir: None,
            vault_push: true,
            vault_replays: true,
            include_markdown: true,
            restrict_permissions: true,
            keep_full_snapshots: default_backup_keep_full_snapshots(),
            compression: default_backup_compression(),
            pre_migration_retention_days: default_pre_migration_retention_days(),
            vault_keep_commits: default_vault_keep_commits(),
        }
    }
}

/// Plaintext Markdown mirror controls (`[markdown]`).
/// Defaults mirror shared group/user memory only while excluding private episodes,
/// per-lineage `agents/<id>/CORE.md` self-core files, and agent-scoped private facts.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkdownSection {
    /// Enable the plaintext Markdown mirror under `<data_dir>/markdown` (default: true).
    #[serde(default = "default_markdown_true")]
    pub enabled: bool,
    /// Mirror `visibility = "private"` episodes into `markdown/episodes/...` (default: false).
    #[serde(default)]
    pub include_private_episodes: bool,
    /// Mirror per-lineage self-core files into `markdown/agents/<id>/CORE.md` (default: false).
    #[serde(default)]
    pub include_self_core: bool,
    /// Mirror agent-scoped private facts (`scope != "group" && scope != "user"`) into `markdown/FACTS.md` (default: false).
    #[serde(default)]
    pub include_private_facts: bool,
}

fn default_markdown_true() -> bool {
    true
}

impl Default for MarkdownSection {
    fn default() -> Self {
        Self {
            enabled: true,
            include_private_episodes: false,
            include_self_core: false,
            include_private_facts: false,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PathsSection {
    /// Optional custom or additional Antigravity root directories (each containing `brain/`).
    #[serde(default)]
    pub antigravity_dirs: Vec<String>,
    /// Optional override for T3 Code userdata directory (default `~/.t3/userdata`, containing `statev2.sqlite` & `providers/`).
    pub t3_userdata_dir: Option<String>,
    /// Optional override for Claude Code projects directory (default `~/.claude/projects`).
    pub claude_projects_dir: Option<String>,
    /// Optional override for OpenCode SQLite DB path.
    pub opencode_db_path: Option<String>,
    /// Optional override for Berserker SQLite sessions DB path (default `$BERSERKER_DATA_DIR/sessions.db` or `~/.local/share/berserker/sessions.db`).
    pub berserker_db_path: Option<String>,
    /// Optional override for the Hermes Agent SQLite DB (default `$HERMES_HOME/state.db` or `~/.hermes/state.db`; opened read-only).
    pub hermes_state_db: Option<String>,
    /// Hermes `sessions.source` values to ingest (default: local interactive sources, see
    /// `default_hermes_sources`; `["*"]` = all sources except `kiroku_sleep`, `[]` = none).
    /// `cron`, `photon`, `tool`, and messaging/bot sources (`telegram`, `bot_room`, `webui`, `api_server`, ...)
    /// are skipped unless listed.
    pub hermes_sources: Option<Vec<String>>,
    /// Explicit opt-in allowlist of named Hermes profiles under `<HERMES_HOME>/profiles/<name>/state.db`.
    /// Empty by default so Kiroku never auto-globs split-use multi-profile installations.
    #[serde(default)]
    pub hermes_profiles: Vec<String>,
    /// Optional override for Grok CLI sessions directory (default `~/.grok/sessions`).
    pub grok_sessions_dir: Option<String>,
    /// Optional override for Codex CLI sessions directory (default `~/.codex/sessions`).
    pub codex_sessions_dir: Option<String>,
    /// Optional override for Cursor / Grok Build IDE `User` data directory (containing `workspaceStorage/`).
    pub cursor_dir: Option<String>,
    /// Optional custom or additional Pi / Oh My Pi (`omp` / `pi`) sessions directories.
    #[serde(default)]
    pub pi_omp_dirs: Vec<String>,
    /// Optional extra directories of generic `.jsonl` / `.md` chat exports (e.g. exported Herdr pane logs or custom harnesses).
    #[serde(default)]
    pub extra_transcript_dirs: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DefaultsSection {
    pub agent_id: Option<String>,
    pub timezone: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EmbedderSection {
    /// "onnx" (default) | "http" (OpenAI-compatible local endpoint) | "hash" | "none"
    pub backend: Option<String>,
    pub model: Option<String>,
    /// Optional local HTTP endpoint (e.g., "http://127.0.0.1:11434/v1/embeddings" or llama-server)
    pub http_url: Option<String>,
    pub http_api_key: Option<String>,
    /// Vector size. Unset for "http": detected from the first response (a later mismatch is an error).
    pub dims: Option<usize>,
    /// Retrieval instruction prepended to search queries (`KIROKU_EMBED_QUERY_PREFIX`). Unset: the
    /// BGE v1.5 English instruction for `bge-{small,base,large}-en*` models and nothing for every
    /// other model (including `bge-m3`). `""` disables it explicitly.
    pub query_prefix: Option<String>,
    /// Prefix prepended to every stored document chunk (`KIROKU_EMBED_DOC_PREFIX`), e.g.
    /// `"search_document: "` (nomic) or `"passage: "` (E5). Unset: none.
    pub doc_prefix: Option<String>,
    /// Max characters per embedded chunk, item header included. Default 1500 for every backend
    /// (larger windows dilute matches). Counted in characters, not tokens: CJK text is roughly
    /// 1 token per character, so lower this (e.g. 400 for a 512-token model) for CJK data.
    pub chunk_chars: Option<usize>,
    /// Overlap between consecutive chunks, in characters. Default 15% of `chunk_chars`.
    pub chunk_overlap_chars: Option<usize>,
    /// Optional pinned SHA-256 (hex) of `model_int8.onnx` (or `model_optimized.onnx` for legacy fast; `KIROKU_EMBED_MODEL_SHA256`).
    /// On mismatch the ONNX embedder is not loaded (FTS-only degraded mode).
    pub model_sha256: Option<String>,
    /// Optional pinned SHA-256 (hex) of the ONNX Runtime library (`KIROKU_ORT_SHA256`).
    pub ort_sha256: Option<String>,
    /// Minimum cosine similarity (0..1) for a semantic hit (`KIROKU_EMBED_MIN_SIMILARITY`).
    /// Model-specific: unset means 0.58 for `bge-base-en-v1.5`, 0.62 for `bge-small-en-v1.5`,
    /// 0.32 for `snowflake-arctic-embed-m-v2.0`, 0.38 for `embeddinggemma`, 0.05 for `hash`,
    /// and 0.30 for `bge-m3` and any other model.
    pub min_similarity: Option<f32>,
    /// ONNX Runtime execution provider (`KIROKU_EMBED_EP` / `KIROKU_EMBED_DEVICE`):
    /// `"cpu"` (default), `"auto"`, `"coreml"`, `"coreml-ane"`, `"coreml-gpu"`, `"cuda"`,
    /// `"tensorrt"`, `"rocm"`, `"migraphx"`, `"directml"`, `"directml-npu"`, `"openvino"`,
    /// `"qnn"`, `"xnnpack"`, `"webgpu"`, `"onednn"`, or `"acl"`.
    pub execution_provider: Option<String>,
    /// Optional accelerator device ordinal for multi-GPU hosts (`KIROKU_EMBED_DEVICE_ID`, default `0`).
    pub device_id: Option<i32>,
    /// On-disk vector storage format in SQLite `embeddings.vector` (`KIROKU_EMBED_STORAGE_QUANT`):
    /// `"auto"` (default: symmetric `i8` for `raw_index` [3.97× smaller] and IEEE-754 `f16` for
    /// `episodes`/`chapters`/`facts` [2× smaller, 10/10 recall]), `"i8"`, `"f16"`, or `"f32"`.
    /// Legacy `f32` rows remain readable transparently in every mode.
    pub storage_quant: Option<String>,
    /// Idle timeout in seconds after which the daemon drops its resident ONNX Runtime session
    /// and returns unused heap pages to the OS (`KIROKU_EMBED_IDLE_UNLOAD_SECS`, default `300`;
    /// `0` keeps the ONNX session permanently resident in RAM). Reloading a local ONNX model on
    /// the next search/embed takes ~120–180 ms (Issue #47).
    pub idle_unload_secs: Option<u64>,
}

/// Default idle timeout (seconds) before `kiroku daemon` unloads its resident ONNX embedder
/// session to reclaim ~300+ MB of idle RAM (`0` = keep resident forever).
pub const DEFAULT_EMBEDDER_IDLE_UNLOAD_SECS: u64 = 300;

/// Normalize `[embedder] storage_quant` (`"auto"` | `"i8"` | `"f16"` | `"f32"`).
pub fn normalize_storage_quant(raw: &str) -> String {
    match raw.trim().to_lowercase().as_str() {
        "" | "auto" => "auto".to_string(),
        "i8" | "int8" | "q8" => "i8".to_string(),
        "f16" | "fp16" | "half" => "f16".to_string(),
        "f32" | "fp32" | "float32" | "off" | "none" => "f32".to_string(),
        _ => "auto".to_string(),
    }
}

/// Canonicalize an ONNX Runtime execution provider identifier or friendly alias
/// (e.g. `"metal"` -> `"coreml-gpu"`, `"ane"` -> `"coreml-ane"`, `"dml"` -> `"directml"`,
/// `"trt"` -> `"tensorrt"`, `"hexagon"` -> `"qnn"`). Defaults unknown/empty inputs to `"cpu"`.
pub fn normalize_execution_provider(raw: &str) -> String {
    let norm = raw.trim().to_lowercase().replace('_', "-");
    match norm.as_str() {
        "" | "cpu" | "default" => "cpu".to_string(),
        "auto" => "auto".to_string(),
        "coreml" | "apple" | "apple-silicon" => "coreml".to_string(),
        "coreml-ane" | "ane" | "neural-engine" | "apple-ane" => "coreml-ane".to_string(),
        "coreml-gpu" | "metal" | "apple-gpu" => "coreml-gpu".to_string(),
        "cuda" | "nvidia" => "cuda".to_string(),
        "tensorrt" | "trt" => "tensorrt".to_string(),
        "rocm" | "amd" | "hip" => "rocm".to_string(),
        "migraphx" => "migraphx".to_string(),
        "directml" | "dml" | "dx12" => "directml".to_string(),
        "directml-npu" | "dml-npu" | "copilot-npu" => "directml-npu".to_string(),
        "openvino" | "intel" | "intel-npu" => "openvino".to_string(),
        "qnn" | "qualcomm" | "hexagon" | "snapdragon" => "qnn".to_string(),
        "xnnpack" => "xnnpack".to_string(),
        "webgpu" | "wgpu" => "webgpu".to_string(),
        "onednn" | "dnnl" => "onednn".to_string(),
        "acl" | "arm-compute" => "acl".to_string(),
        _ => "cpu".to_string(),
    }
}

/// Chunk count threshold at which `[search] vector_cache_quant = "auto"` automatically switches
/// a scope's in-RAM scan slab from lossless `f32` to 4×-compact symmetric `int8` (Issue #47:
/// lowered from 50,000 to 15,000 so legacy `f32` stores stay compact while normal episode/chapter/fact
/// scopes remain lossless `f32`).
pub const AUTO_INT8_VECTOR_THRESHOLD: usize = 15_000;

/// Resolve whether an in-RAM vector cache slab of `chunk_count` rows should use symmetric `int8`.
pub fn resolve_vector_cache_int8(mode: &str, chunk_count: usize) -> bool {
    match mode.trim().to_lowercase().as_str() {
        "int8" | "i8" => true,
        "f32" | "float32" | "off" => false,
        _ => chunk_count >= AUTO_INT8_VECTOR_THRESHOLD,
    }
}

/// Scope-aware in-RAM slab quantization: under `vector_cache_quant = "auto"`, scopes stored on
/// disk as `i8` (e.g. `raw_index` under `storage_quant = "auto"`) load straight into
/// `SlabVectors::Int8` via zero-conversion memcpy instead of expanding 4× back to `f32`.
pub fn resolve_scope_cache_int8(
    cache_mode: &str,
    storage_mode: &str,
    scope: &str,
    chunk_count: usize,
) -> bool {
    match cache_mode.trim().to_lowercase().as_str() {
        "int8" | "i8" => true,
        "f32" | "float32" | "off" => false,
        _ => {
            if chunk_count >= AUTO_INT8_VECTOR_THRESHOLD {
                return true;
            }
            let sq = normalize_storage_quant(storage_mode);
            sq == "i8" || (sq == "auto" && scope == "raw_index")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchSection {
    /// Mild recency boost weight (0.0 disables). Pinned & self_model episodes are exempt from decay.
    #[serde(default = "default_recency_weight")]
    pub recency_weight: f64,
    /// Half-life in days for mild recency boost.
    #[serde(default = "default_recency_half_life")]
    pub recency_half_life_days: f64,
    /// In-RAM vector cache storage format: `"auto"` (default: `f32` below 15,000 chunks per scope,
    /// automatic 4×-compact symmetric `int8` at >= 15,000 chunks or for `i8`-stored scopes like
    /// `raw_index`), `"f32"`, or `"int8"`. Env override: `KIROKU_VECTOR_CACHE_QUANT`.
    #[serde(default = "default_vector_cache_quant")]
    pub vector_cache_quant: String,
}

fn default_recency_weight() -> f64 {
    0.0
}
fn default_recency_half_life() -> f64 {
    45.0
}
fn default_vector_cache_quant() -> String {
    "auto".to_string()
}

impl Default for SearchSection {
    fn default() -> Self {
        Self {
            recency_weight: default_recency_weight(),
            recency_half_life_days: default_recency_half_life(),
            vector_cache_quant: default_vector_cache_quant(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BootSection {
    /// Soft byte budget for `kiroku_boot(format="brief")` inline rendering.
    /// Default 8192 B stays safely under Antigravity & Codex's measured 10 KiB inline MCP cap;
    /// override per-harness via `KIROKU_BRIEF_BUDGET` (e.g. 16384 for Claude Code / OpenCode / Grok).
    #[serde(default = "default_brief_budget_bytes")]
    pub brief_budget_bytes: usize,
}

pub const DEFAULT_BRIEF_BUDGET_BYTES: usize = 8192;
pub const MIN_BRIEF_BUDGET_BYTES: usize = 2048;
/// Upper clamp for `KIROKU_BRIEF_BUDGET` / `kiroku_boot(budget=...)` (48 KiB: fits cleanly
/// under Hermes Agent's 50,000-char default MCP inline spillover threshold with wrapper headroom).
pub const MAX_BRIEF_BUDGET_BYTES: usize = 49_152;

fn default_brief_budget_bytes() -> usize {
    DEFAULT_BRIEF_BUDGET_BYTES
}

impl Default for BootSection {
    fn default() -> Self {
        Self {
            brief_budget_bytes: default_brief_budget_bytes(),
        }
    }
}

fn default_confirm_major_rewrites() -> bool {
    true
}

/// Optional Tier 1 Core Memory guardrails (`[core]` in `config.toml`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreSection {
    /// Optional steward allowlist for shared Tier 1 sections (`scope = "group"` and `scope = "user"`).
    /// Empty (default) allows any lineage to update shared cores. When non-empty (e.g. `["neon", "opus"]`),
    /// only listed steward lineages may directly call `kiroku_core_update` on `group`/`user` scopes;
    /// other lineages are guided to persist discoveries via `kiroku_record` or `kiroku_fact_set` instead.
    #[serde(default)]
    pub shared_writers: Vec<String>,
    /// Soft pause-and-confirm guard on major Tier 1 core rewrites/shrinks (default: `true`).
    /// When an update shrinks an existing section (>= 160 chars) by >50% or retains <35% of
    /// existing non-trivial tokens without `confirm_rewrite = true`, `kiroku_core_update` returns
    /// `updated: false, confirmation_required: true` with `current_content`, `current_version`,
    /// and `usual_maintainers` without mutating the store.
    #[serde(default = "default_confirm_major_rewrites")]
    pub confirm_major_rewrites: bool,
}

impl Default for CoreSection {
    fn default() -> Self {
        Self {
            shared_writers: Vec::new(),
            confirm_major_rewrites: default_confirm_major_rewrites(),
        }
    }
}

/// Normalize `[core] shared_writers`: trim, lowercase, drop empties and reserved shared scopes, deduplicate.
pub fn normalize_core_shared_writers(raw: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    for item in raw {
        let cleaned = item.trim().to_lowercase();
        if cleaned.is_empty()
            || cleaned == GROUP_SCOPE
            || cleaned == USER_SCOPE
            || out.contains(&cleaned)
        {
            continue;
        }
        out.push(cleaned);
    }
    out
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WatcherSection {
    /// Background incremental transcript indexer inside the shared daemon (enabled by default).
    #[serde(default = "default_watcher_enabled")]
    pub enabled: bool,
    /// Poll interval in seconds when watcher is enabled (default 120s, minimum 10s).
    #[serde(default = "default_watcher_interval")]
    pub interval_secs: u64,
    /// Automatically embed newly indexed raw turns during background watch cycles (enabled by default).
    #[serde(default = "default_watcher_embed")]
    pub embed_new_turns: bool,
}

fn default_watcher_enabled() -> bool {
    true
}

fn default_watcher_interval() -> u64 {
    120
}

fn default_watcher_embed() -> bool {
    true
}

impl Default for WatcherSection {
    fn default() -> Self {
        Self {
            enabled: default_watcher_enabled(),
            interval_secs: default_watcher_interval(),
            embed_new_turns: default_watcher_embed(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdatesSection {
    /// Periodically check GitHub Releases for newer Kiroku versions (cached locally, never blocks MCP calls).
    #[serde(default = "default_update_check_enabled")]
    pub check_enabled: bool,
    /// Minimum hours between remote release checks (default 24h).
    #[serde(default = "default_update_check_interval_hours")]
    pub check_interval_hours: u64,
    /// GitHub repository slug (`owner/repo`) checked for releases.
    #[serde(default = "default_update_repo")]
    pub repo: String,
    /// Automatically refresh installed stock `SKILL.md`, Hermes `MemoryProvider` plugins, and
    /// fenced `<!-- kiroku:protocol:begin -->...<!-- kiroku:protocol:end -->` instruction blocks
    /// on daemon startup without touching customized skill files or surrounding persona rules.
    #[serde(default = "default_auto_sync_harnesses")]
    pub auto_sync_harnesses: bool,
}

fn default_auto_sync_harnesses() -> bool {
    true
}

fn default_update_check_enabled() -> bool {
    true
}

fn default_update_check_interval_hours() -> u64 {
    24
}

fn default_update_repo() -> String {
    "GBMilady/kiroku".to_string()
}

impl Default for UpdatesSection {
    fn default() -> Self {
        Self {
            check_enabled: default_update_check_enabled(),
            check_interval_hours: default_update_check_interval_hours(),
            repo: default_update_repo(),
            auto_sync_harnesses: default_auto_sync_harnesses(),
        }
    }
}

/// Normalize a model lineage identifier, resolving user-configured aliases from `config.toml`.
pub fn normalize_agent_id_with_aliases(
    agent_id: Option<&str>,
    fallback: &str,
    aliases: &HashMap<String, String>,
) -> String {
    let raw = agent_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            let fb = fallback.trim();
            if fb.is_empty() { DEFAULT_AGENT_ID } else { fb }
        })
        .to_lowercase();
    let slug = slug_re()
        .replace_all(&raw, "-")
        .trim_matches(|c| c == '-' || c == '_')
        .to_string();
    let slug = if slug.is_empty() {
        let fb = slug_re()
            .replace_all(&fallback.trim().to_lowercase(), "-")
            .trim_matches(|c| c == '-' || c == '_')
            .to_string();
        if fb.is_empty() {
            "default".to_string()
        } else {
            fb
        }
    } else {
        slug
    };
    if let Some(mapped) = aliases.get(&slug) {
        let m = slug_re()
            .replace_all(&mapped.trim().to_lowercase(), "-")
            .trim_matches(|c| c == '-' || c == '_')
            .to_string();
        if !m.is_empty() {
            return m;
        }
    }
    slug
}

/// Backwards-compatible helper without custom aliases.
pub fn normalize_agent_id(agent_id: Option<&str>, fallback: &str) -> String {
    static EMPTY: OnceLock<HashMap<String, String>> = OnceLock::new();
    normalize_agent_id_with_aliases(agent_id, fallback, EMPTY.get_or_init(HashMap::new))
}

pub fn home_dir() -> PathBuf {
    env::var_os("HOME")
        .or_else(|| env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn expand_tilde(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        home_dir().join(rest)
    } else if p == "~" {
        home_dir()
    } else {
        PathBuf::from(p)
    }
}

/// Auto-discover the active T3 Antigravity userdata directory without hardcoding usernames/hashes.
pub fn discover_antigravity_dir() -> PathBuf {
    let base = home_dir()
        .join(".t3")
        .join("userdata")
        .join("providers")
        .join("antigravity");
    if let Ok(entries) = fs::read_dir(&base) {
        let mut candidates: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let acp = entry.path().join("antigravity-acp");
            if acp.is_dir() {
                let mtime = acp
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(std::time::UNIX_EPOCH);
                candidates.push((mtime, acp));
            }
        }
        candidates.sort_by(|a, b| b.0.cmp(&a.0));
        if let Some((_, newest)) = candidates.into_iter().next() {
            return newest;
        }
    }
    base.join("default").join("antigravity-acp")
}

/// Platform default Cursor user data directory.
pub fn discover_all_antigravity_dirs(primary: &Path, t3_userdata: &Path) -> Vec<PathBuf> {
    let mut raw = vec![primary.to_path_buf()];
    let t3_base = t3_userdata.join("providers").join("antigravity");
    if let Ok(entries) = fs::read_dir(&t3_base) {
        for entry in entries.flatten() {
            let acp = entry.path().join("antigravity-acp");
            if acp.is_dir() {
                raw.push(acp);
            }
        }
    }
    for standalone in [
        home_dir().join(".gemini").join("antigravity-cli"),
        home_dir().join(".gemini").join("antigravity"),
    ] {
        if standalone.is_dir() {
            raw.push(standalone);
        }
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for p in raw {
        let key = fs::canonicalize(&p).unwrap_or_else(|_| p.clone());
        if seen.insert(key) {
            out.push(p);
        }
    }
    out
}

pub fn discover_pi_omp_session_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(p) = env::var("PI_CODING_AGENT_DIR")
        && !p.trim().is_empty()
    {
        dirs.push(expand_tilde(&p).join("sessions"));
    }
    if let Ok(p) = env::var("PI_CONFIG_DIR")
        && !p.trim().is_empty()
    {
        dirs.push(expand_tilde(&p).join("agent").join("sessions"));
    }
    dirs.push(home_dir().join(".omp").join("agent").join("sessions"));
    dirs.push(home_dir().join(".pi").join("agent").join("sessions"));
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for d in dirs {
        if seen.insert(d.clone()) {
            out.push(d);
        }
    }
    out
}

pub fn default_cursor_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("Cursor")
            .join("User")
    }
    #[cfg(target_os = "windows")]
    {
        env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Roaming"))
            .join("Cursor")
            .join("User")
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        env::var_os("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".config"))
            .join("Cursor")
            .join("User")
    }
}

pub fn default_berserker_db_path() -> PathBuf {
    if let Some(dir) = env::var_os("BERSERKER_DATA_DIR").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir).join("sessions.db");
    }
    #[cfg(target_os = "windows")]
    {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
            .join("berserker")
            .join("sessions.db")
    }
    #[cfg(not(target_os = "windows"))]
    {
        env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(|| home_dir().join(".local").join("share"))
            .join("berserker")
            .join("sessions.db")
    }
}

pub fn default_opencode_db_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
            .join("opencode")
            .join("opencode.db")
    }
    #[cfg(not(target_os = "windows"))]
    {
        env::var_os("XDG_DATA_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join(".local").join("share"))
            .join("opencode")
            .join("opencode.db")
    }
}

/// Hermes `sessions.source` values ingested by default.
///
/// `source` records where a Hermes conversation came from. The default keeps only sessions the user
/// drove locally on this machine (terminal, TUI, desktop/GUI apps, one-shot runs) plus their
/// delegated `subagent` runs (still gated by `include_subagents`). Unattended `cron` jobs and every
/// messaging/remote/bot surface (`telegram`, `bot_room`, `webui`, `api_server`, `community`, ...)
/// may carry other people's messages, so they are opt-in via `[paths] hermes_sources`; any source
/// not listed here is excluded too.
pub fn default_hermes_sources() -> Vec<String> {
    [
        "local", "cli", "tui", "gui", "desktop", "oneshot", "subagent",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

fn normalize_hermes_sources(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in raw {
        let v = s.trim().to_lowercase();
        if !v.is_empty() && !out.contains(&v) {
            out.push(v);
        }
    }
    out
}

/// Validate a Hermes profile name (rejects empty strings, `.`/`..`, and path separators).
pub fn is_valid_hermes_profile_name(raw: &str) -> bool {
    let v = raw.trim();
    !v.is_empty()
        && v != "."
        && v != ".."
        && !v.contains('/')
        && !v.contains('\\')
        && !v.contains('\0')
}

fn normalize_hermes_profiles(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in raw {
        let v = s.trim();
        if is_valid_hermes_profile_name(v) && !out.iter().any(|x| x == v) {
            out.push(v.to_string());
        }
    }
    out
}

/// Default data directory:
/// 1. `<exe_parent_parent>/data` if binary lives in `<root>/bin/kiroku` and `<root>/data` exists
/// 2. `$XDG_DATA_HOME/kiroku` (Unix) / `%LOCALAPPDATA%\kiroku` (Windows) / `~/.local/share/kiroku`
pub fn default_data_dir() -> PathBuf {
    if let Ok(exe) = env::current_exe()
        && let Some(parent) = exe.parent()
        && parent.file_name().and_then(|s| s.to_str()) == Some("bin")
        && let Some(root) = parent.parent()
        && root.join("data").exists()
    {
        return root.join("data");
    }
    if let Ok(xdg) = env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        return expand_tilde(&xdg).join("kiroku");
    }
    #[cfg(target_os = "windows")]
    {
        return env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir().join("AppData").join("Local"))
            .join("kiroku");
    }
    #[cfg(not(target_os = "windows"))]
    {
        home_dir().join(".local").join("share").join("kiroku")
    }
}

/// Ensure a Unix directory exists, is NOT a symlink, is owned by the current effective UID,
/// and has strict `0700` permissions (no group/other access) using `O_NOFOLLOW | O_DIRECTORY`
/// and `fstat`/`fchmod` on the opened file descriptor (symlink-race safe).
#[cfg(unix)]
pub fn ensure_private_unix_dir(dir: &Path) -> bool {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(cpath) = CString::new(dir.as_os_str().as_bytes()) else {
        return false;
    };
    let uid = unsafe { libc::geteuid() };

    let open_dir_nofollow = || -> libc::c_int {
        unsafe {
            libc::open(
                cpath.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        }
    };

    let mut fd = open_dir_nofollow();
    if fd < 0 {
        // Attempt atomic single-level mkdir(dir, 0700); never follows a trailing symlink.
        let rc = unsafe { libc::mkdir(cpath.as_ptr(), 0o700) };
        if rc != 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() != Some(libc::EEXIST) {
                return false;
            }
        }
        fd = open_dir_nofollow();
        if fd < 0 {
            return false;
        }
    }

    let ok = unsafe {
        let mut st: libc::stat = std::mem::zeroed();
        if libc::fstat(fd, &mut st) != 0 {
            false
        } else if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR || st.st_uid != uid {
            false
        } else if (st.st_mode & 0o077) != 0 {
            libc::fchmod(fd, 0o700) == 0
                && libc::fstat(fd, &mut st) == 0
                && st.st_uid == uid
                && (st.st_mode & 0o077) == 0
        } else {
            true
        }
    };
    unsafe {
        libc::close(fd);
    }
    ok
}

/// Verify an existing directory is a real (non-symlink) directory owned by current `euid`
/// and neither group- nor world-writable (`mode & 0o022 == 0`).
#[cfg(unix)]
pub fn is_trusted_unix_dir(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let uid = unsafe { libc::geteuid() };
    fs::symlink_metadata(dir)
        .map(|m| {
            !m.file_type().is_symlink() && m.is_dir() && m.uid() == uid && (m.mode() & 0o022) == 0
        })
        .unwrap_or(false)
}

/// Path to the persisted fallback socket path marker inside `<data_dir>`.
pub fn persisted_socket_marker_path(data_dir: &Path) -> PathBuf {
    data_dir.join(".daemon_socket")
}

/// Compute a safe Unix socket path guaranteed to fit within the 104-byte `sun_path` limit on macOS/BSD/Linux.
/// Persists/reads fallback paths via `<data_dir>/.daemon_socket` so processes with different
/// `$XDG_RUNTIME_DIR` values still meet at the exact same private `0700` socket directory.
/// Never falls back to an attacker-squatted or foreign-owned directory.
pub fn safe_socket_path(preferred: PathBuf, data_dir: &Path) -> PathBuf {
    #[cfg(not(unix))]
    {
        let _ = data_dir;
        preferred
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // If `data_dir` itself is a user-configured symlink (e.g. pointing to an external drive),
        // canonicalize it once so socket binding & parent ownership/mode checks operate on the real
        // directory rather than rejecting the user's symlinked data_dir.
        let eff_preferred = if preferred.parent() == Some(data_dir)
            && let Some(fname) = preferred.file_name()
            && let Ok(canon) = fs::canonicalize(data_dir)
        {
            canon.join(fname)
        } else {
            preferred
        };
        let s = eff_preferred.to_string_lossy();
        if s.len() <= 96 {
            return eff_preferred;
        }
        let uid = unsafe { libc::geteuid() };

        // 0. If a daemon already persisted a verified fallback socket path inside our own data_dir,
        //    reuse it so clients with different $XDG_RUNTIME_DIR settings still find the live daemon.
        let marker = persisted_socket_marker_path(data_dir);
        if let Ok(mmeta) = fs::symlink_metadata(&marker)
            && !mmeta.file_type().is_symlink()
            && mmeta.is_file()
            && mmeta.uid() == uid
            && let Ok(saved) = fs::read_to_string(&marker)
        {
            let cand = PathBuf::from(saved.trim());
            if cand.to_string_lossy().len() <= 96
                && cand.parent().is_some_and(ensure_private_unix_dir)
            {
                return cand;
            }
        }

        let mut h = Sha256::new();
        h.update(data_dir.to_string_lossy().as_bytes());
        let hex_hash = hex::encode(h.finalize());
        let short = &hex_hash[..10];

        // 1. Prefer $XDG_RUNTIME_DIR/kiroku/ if $XDG_RUNTIME_DIR itself is trusted & private.
        if let Ok(xdg) = env::var("XDG_RUNTIME_DIR")
            && !xdg.trim().is_empty()
        {
            let xdg_root = PathBuf::from(xdg.trim());
            let xdg_dir = xdg_root.join("kiroku");
            let cand = xdg_dir.join(format!("k-{short}.sock"));
            if cand.to_string_lossy().len() <= 96
                && is_trusted_unix_dir(&xdg_root)
                && ensure_private_unix_dir(&xdg_dir)
            {
                return cand;
            }
        }

        // 2. Fallback: private 0700 per-user directory under /tmp (never directly in /tmp).
        let priv_dir = PathBuf::from(format!("/tmp/kiroku-{uid}"));
        if ensure_private_unix_dir(&priv_dir) {
            return priv_dir.join(format!("k-{short}.sock"));
        }

        // 3. Secondary fallback keyed by uid + hash if /tmp/kiroku-<uid> was squatted.
        let alt_dir = PathBuf::from(format!("/tmp/kiroku-{uid}-{short}"));
        if ensure_private_unix_dir(&alt_dir) {
            return alt_dir.join("k.sock");
        }

        // 4. Unpredictable private 0700 directory under /tmp if both predictable paths were squatted.
        for _ in 0..8 {
            let rnd = &uuid::Uuid::new_v4().simple().to_string()[..10];
            let rnd_dir = PathBuf::from(format!("/tmp/k-{uid}-{rnd}"));
            if ensure_private_unix_dir(&rnd_dir) {
                return rnd_dir.join("k.sock");
            }
        }

        // Fail closed: return the overlong preferred path inside data_dir rather than any foreign dir!
        eff_preferred
    }
}

#[derive(Debug, Clone)]
pub struct ChronicleConfig {
    pub data_dir: PathBuf,
    pub t3_userdata_dir: PathBuf,
    pub antigravity_dir: PathBuf,
    pub antigravity_dirs: Vec<PathBuf>,
    pub claude_projects_dir: PathBuf,
    pub opencode_db_path: PathBuf,
    pub berserker_db_path: PathBuf,
    pub hermes_home: PathBuf,
    pub hermes_state_db: PathBuf,
    pub hermes_sources: Vec<String>,
    pub hermes_profiles: Vec<String>,
    pub grok_sessions_dir: PathBuf,
    pub codex_sessions_dir: PathBuf,
    pub cursor_dir: PathBuf,
    pub pi_omp_dirs: Vec<PathBuf>,
    pub extra_transcript_dirs: Vec<PathBuf>,
    pub timezone_name: String,
    pub embedding_model: String,
    pub embedding_backend: String,
    pub embedding_http_url: Option<String>,
    pub embedding_http_api_key: Option<String>,
    pub embedding_dims: Option<usize>,
    pub embedding_intra_threads: Option<usize>,
    pub embedding_sessions: Option<usize>,
    pub embedding_query_prefix: Option<String>,
    pub embedding_doc_prefix: Option<String>,
    pub embedding_chunk_chars: Option<usize>,
    pub embedding_chunk_overlap_chars: Option<usize>,
    pub embedding_model_sha256: Option<String>,
    pub ort_sha256: Option<String>,
    /// Opt-out flag (`KIROKU_ALLOW_UNVERIFIED_ONNX=1`) to allow custom/local ONNX model or ORT
    /// binaries that do not match Kiroku's built-in default SHA-256 pins. Default: false.
    pub allow_unverified_onnx: bool,
    pub embedding_min_similarity: Option<f32>,
    /// Configured ONNX Runtime execution provider (`"cpu"` default, `"auto"`, `"coreml"`, `"cuda"`, `"directml"`, etc.).
    pub embedding_execution_provider: String,
    /// Optional accelerator device ordinal for multi-GPU/NPU hosts (default `0`).
    pub embedding_device_id: i32,
    /// On-disk vector storage quantization mode (`"auto"` default, `"i8"`, `"f16"`, `"f32"`).
    pub embedding_storage_quant: String,
    /// Idle timeout in seconds before `kiroku daemon` unloads its resident ONNX Runtime session
    /// (`300` default; `0` disables idle unload and pre-warms ONNX on daemon startup).
    pub embedding_idle_unload_secs: u64,
    pub default_agent_id: String,
    pub user_aliases: Vec<String>,
    pub agent_aliases: HashMap<String, String>,
    pub workspace_aliases: HashMap<String, String>,
    pub socket_path: PathBuf,
    pub recency_weight: f64,
    pub recency_half_life_days: f64,
    pub vector_cache_quant: String,
    pub brief_budget_bytes: usize,
    /// Tier 1 Core Memory guardrails (`[core]`: optional `shared_writers` steward list & major-rewrite confirmation).
    pub core: CoreSection,
    pub watcher: WatcherSection,
    pub sleep: SleepSection,
    pub backup: BackupSection,
    pub markdown: MarkdownSection,
    pub updates: UpdatesSection,
    /// Optional HMAC-SHA256 secret key (from `KIROKU_INTEGRITY_KEY`, `KIROKU_INTEGRITY_KEY_FILE`, or `[integrity] key_file`).
    pub integrity_key: Option<Vec<u8>>,
    /// Fail-closed error if `<data_dir>/config.toml` existed but could not be read or parsed.
    pub config_parse_error: Option<String>,
    /// Fail-closed error if an integrity key file was configured but could not be loaded.
    pub integrity_key_error: Option<String>,
    /// Optional MCP Streamable HTTP transport settings.
    pub http: HttpSection,
    /// Optional Bearer token override from `KIROKU_HTTP_TOKEN` (otherwise loaded/generated at `http_token_path()`).
    pub http_token: Option<String>,
    /// Optional reranker stage for hybrid/semantic search (disabled by default).
    pub reranker: RerankerSection,
    /// Optional opt-in Research Rigor Layer & Taste-Driven Sleep Discovery (disabled by default).
    pub rigor: RigorSection,
    /// True if `<data_dir>/config.toml` existed when this config was loaded (prevents hot-reload
    /// from silently resetting to compiled defaults during a non-atomic editor save).
    had_config_file: bool,
}

impl ChronicleConfig {
    /// Reload `<data_dir>/config.toml` strictly from disk for hot-reloading daemon loops.
    /// Returns `Err` if `config.toml` vanished after previously existing, cannot be read, contains
    /// invalid TOML, or changes the active `[integrity]` key (which requires a daemon restart),
    /// so callers can safely retain their last-known-good config without resetting to defaults.
    pub fn reload_from_disk(&self) -> anyhow::Result<Self> {
        let cfg_path = self.data_dir.join("config.toml");
        if cfg_path.exists() {
            let raw = fs::read_to_string(&cfg_path)?;
            let _: FileConfig = toml::from_str(&raw)?;
        } else if self.had_config_file || self.integrity_key.is_some() {
            return Err(anyhow::anyhow!(
                "config.toml at '{}' is temporarily absent; refusing to reset to defaults",
                cfg_path.display()
            ));
        }
        let fresh = Self::from_env(Some(self.data_dir.clone()), Some(&self.default_agent_id));
        if let Some(ref err) = fresh.integrity_key_error {
            return Err(anyhow::anyhow!("{err}"));
        }
        if fresh.integrity_key != self.integrity_key {
            return Err(anyhow::anyhow!(
                "integrity key changed on disk; restart the Kiroku daemon to apply [integrity] changes"
            ));
        }
        Ok(fresh)
    }

    /// True when `<data_dir>/config.toml` existed on disk when this config was loaded.
    pub fn has_config_file(&self) -> bool {
        self.had_config_file
    }

    pub fn from_env(data_dir: Option<PathBuf>, agent_id: Option<&str>) -> Self {
        let home = home_dir();
        let resolved_data = data_dir
            .or_else(|| env_kiroku("DATA_DIR").map(|s| expand_tilde(&s)))
            .unwrap_or_else(default_data_dir);

        // Load optional `<data_dir>/config.toml` in a single read — fail closed if it exists and is
        // malformed so `[integrity] key_file` can never be silently dropped on a parse error!
        let cfg_path = resolved_data.join("config.toml");
        let mut had_config_file = false;
        let mut config_parse_error: Option<String> = None;
        let file_cfg: FileConfig = match fs::read_to_string(&cfg_path) {
            Ok(raw) => {
                had_config_file = true;
                match toml::from_str::<FileConfig>(&raw) {
                    Ok(parsed) => parsed,
                    Err(e) => {
                        config_parse_error = Some(format!(
                            "config.toml at '{}' failed to parse ({e}); refusing to open silently without verifying [integrity] settings",
                            cfg_path.display()
                        ));
                        FileConfig::default()
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => FileConfig::default(),
            Err(e) => {
                had_config_file = true;
                config_parse_error = Some(format!(
                    "config.toml at '{}' could not be read ({e}); refusing to open silently without verifying [integrity] settings",
                    cfg_path.display()
                ));
                FileConfig::default()
            }
        };

        let user_aliases = if let Some(env_aliases) = env_kiroku("USER_ALIASES") {
            let parsed: Vec<String> = env_aliases
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            normalize_user_aliases(&parsed)
        } else {
            normalize_user_aliases(&file_cfg.user.aliases)
        };

        let mut aliases: HashMap<String, String> = HashMap::new();
        for (k, v) in &file_cfg.aliases {
            aliases.insert(k.trim().to_lowercase(), v.trim().to_lowercase());
        }
        let mut workspace_aliases: HashMap<String, String> = HashMap::new();
        for (k, v) in &file_cfg.workspace_aliases {
            let kk = k.trim().to_lowercase();
            let vv = v.trim().to_lowercase();
            if !kk.is_empty() && !vv.is_empty() {
                workspace_aliases.insert(kk, vv);
            }
        }

        let resolved_ag = env_kiroku("ANTIGRAVITY_DIR")
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(discover_antigravity_dir);
        let tz = env_kiroku("TZ")
            .or_else(|| env::var("TZ").ok().filter(|s| !s.trim().is_empty()))
            .or(file_cfg.defaults.timezone.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(detect_local_timezone);
        let backend = env_kiroku("EMBEDDER")
            .or(file_cfg.embedder.backend.clone())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "onnx".to_string());
        let raw_model = env_kiroku("EMBED_MODEL")
            .or(file_cfg.embedder.model.clone())
            .filter(|s| !s.trim().is_empty());
        let model = Self::resolve_embedding_model_id(&resolved_data, &backend, raw_model);
        let http_url = env_kiroku("EMBED_HTTP_URL").or(file_cfg.embedder.http_url.clone());
        let http_api_key = env_kiroku("EMBED_HTTP_KEY").or(file_cfg.embedder.http_api_key.clone());
        let embedding_dims = env_kiroku("EMBED_DIMS")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .filter(|&d| d > 0)
            .or(file_cfg.embedder.dims);
        let embedding_intra_threads = env_kiroku("EMBED_THREADS")
            .and_then(|s| s.trim().parse::<usize>().ok())
            .filter(|&n| n > 0);
        // Keep daemon/MCP strictly single-session; bulk CLI reads KIROKU_EMBED_SESSIONS in apply_bulk_embed_tuning.
        let embedding_sessions = None;
        let query_prefix =
            env_kiroku_allow_empty("EMBED_QUERY_PREFIX").or(file_cfg.embedder.query_prefix.clone());
        let doc_prefix =
            env_kiroku_allow_empty("EMBED_DOC_PREFIX").or(file_cfg.embedder.doc_prefix.clone());
        let model_sha256 =
            env_kiroku("EMBED_MODEL_SHA256").or(file_cfg.embedder.model_sha256.clone());
        let ort_sha256 = env_kiroku("ORT_SHA256").or(file_cfg.embedder.ort_sha256.clone());
        let allow_unverified_onnx = env_kiroku("ALLOW_UNVERIFIED_ONNX")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
            .unwrap_or(false);
        let min_similarity = env_kiroku("EMBED_MIN_SIMILARITY")
            .and_then(|s| s.trim().parse::<f32>().ok())
            .or(file_cfg.embedder.min_similarity);
        let embedding_execution_provider = normalize_execution_provider(
            env_kiroku("EMBED_EP")
                .or_else(|| env_kiroku("EMBED_DEVICE"))
                .or(file_cfg.embedder.execution_provider.clone())
                .as_deref()
                .unwrap_or("cpu"),
        );
        let embedding_device_id = env_kiroku("EMBED_DEVICE_ID")
            .and_then(|s| s.trim().parse::<i32>().ok())
            .or(file_cfg.embedder.device_id)
            .unwrap_or(0)
            .max(0);

        let env_agent = env_kiroku("AGENT_ID");
        let fallback_agent = file_cfg
            .defaults
            .agent_id
            .as_deref()
            .unwrap_or(DEFAULT_AGENT_ID);
        let resolved_agent = normalize_agent_id_with_aliases(
            agent_id.or(env_agent.as_deref()),
            fallback_agent,
            &aliases,
        );

        let default_sock = if resolved_data.join("chronicle.sock").exists()
            || resolved_data.join("chronicle.db").exists()
        {
            resolved_data.join("chronicle.sock")
        } else {
            resolved_data.join("kiroku.sock")
        };
        let preferred_sock = env_kiroku("SOCKET")
            .map(|s| expand_tilde(&s))
            .unwrap_or(default_sock);
        let socket_path = safe_socket_path(preferred_sock, &resolved_data);

        let brief_budget_bytes = env_kiroku("BRIEF_BUDGET")
            .and_then(|v| v.trim().parse::<usize>().ok())
            .unwrap_or(file_cfg.boot.brief_budget_bytes)
            .clamp(MIN_BRIEF_BUDGET_BYTES, MAX_BRIEF_BUDGET_BYTES);

        let mut watcher = file_cfg.watcher;
        if let Some(v) = env_kiroku("WATCHER_ENABLED") {
            watcher.enabled =
                v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes");
        }
        if let Some(v) = env_kiroku("WATCHER_INTERVAL_SECS")
            && let Ok(secs) = v.trim().parse::<u64>()
        {
            watcher.interval_secs = secs.max(10);
        } else {
            watcher.interval_secs = watcher.interval_secs.max(10);
        }
        if let Some(v) = env_kiroku("WATCHER_EMBED") {
            watcher.embed_new_turns =
                v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes");
        }

        let mut updates = file_cfg.updates;
        if let Some(v) = env_kiroku("NO_UPDATE_CHECK")
            && (v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
        {
            updates.check_enabled = false;
        }
        if let Some(v) = env_kiroku("UPDATE_CHECK") {
            updates.check_enabled =
                v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes");
        }
        if let Some(v) = env_kiroku("UPDATE_REPO") {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                updates.repo = trimmed.to_string();
            }
        }
        updates.check_interval_hours = updates.check_interval_hours.max(1);

        let t3_userdata_dir = env_kiroku("T3_USERDATA_DIR")
            .or(file_cfg.paths.t3_userdata_dir.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(|| home.join(".t3").join("userdata"));

        let mut ag_dirs = discover_all_antigravity_dirs(&resolved_ag, &t3_userdata_dir);
        for extra in &file_cfg.paths.antigravity_dirs {
            let trimmed = extra.trim();
            if !trimmed.is_empty() {
                let p = expand_tilde(trimmed);
                if !ag_dirs.contains(&p) {
                    ag_dirs.push(p);
                }
            }
        }
        let mut pi_dirs = discover_pi_omp_session_dirs();
        for extra in &file_cfg.paths.pi_omp_dirs {
            let trimmed = extra.trim();
            if !trimmed.is_empty() {
                let p = expand_tilde(trimmed);
                if !pi_dirs.contains(&p) {
                    pi_dirs.push(p);
                }
            }
        }
        let extra_transcript_dirs: Vec<PathBuf> = file_cfg
            .paths
            .extra_transcript_dirs
            .iter()
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(s.trim()))
            .collect();
        let mut sleep = file_cfg.sleep;
        sleep.interval_hours = sleep.interval_hours.max(1);
        sleep.idle_mins = sleep.idle_mins.max(0);
        sleep.timeout_secs = sleep.timeout_secs.clamp(30, 86_400);
        sleep.pass2_timeout_secs = sleep.pass2_timeout_secs.map(|v| v.clamp(30, 86_400));
        sleep.soft_grace_secs = sleep.soft_grace_secs.min(86_400);
        sleep.startup_stall_secs = sleep.startup_stall_secs.min(7_200);
        if let Some(v) = env_kiroku("SLEEP_ENABLED") {
            sleep.enabled =
                v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes");
        }
        if let Some(v) = env_kiroku("SLEEP_INTERVAL_HOURS")
            && let Ok(h) = v.trim().parse::<u64>()
        {
            sleep.interval_hours = h.max(1);
        }
        let claude_projects_dir = env_kiroku("CLAUDE_PROJECTS_DIR")
            .or(file_cfg.paths.claude_projects_dir.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(|| home.join(".claude").join("projects"));
        let opencode_db_path = env_kiroku("OPENCODE_DB_PATH")
            .or(file_cfg.paths.opencode_db_path.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(default_opencode_db_path);
        let berserker_db_path = env_kiroku("BERSERKER_DB_PATH")
            .or(file_cfg.paths.berserker_db_path.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(default_berserker_db_path);
        let hermes_home = env::var("HERMES_HOME")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(|| home.join(".hermes"));
        let hermes_state_db = env_kiroku("HERMES_STATE_DB")
            .or(file_cfg.paths.hermes_state_db.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(|| hermes_home.join("state.db"));
        let hermes_sources = file_cfg
            .paths
            .hermes_sources
            .as_ref()
            .map(|v| normalize_hermes_sources(v))
            .unwrap_or_else(default_hermes_sources);
        let hermes_profiles = normalize_hermes_profiles(&file_cfg.paths.hermes_profiles);
        let grok_sessions_dir = env_kiroku("GROK_SESSIONS_DIR")
            .or(file_cfg.paths.grok_sessions_dir.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(|| home.join(".grok").join("sessions"));
        let codex_sessions_dir = env_kiroku("CODEX_SESSIONS_DIR")
            .or(file_cfg.paths.codex_sessions_dir.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(|| home.join(".codex").join("sessions"));
        let cursor_dir = env_kiroku("CURSOR_DIR")
            .or(file_cfg.paths.cursor_dir.clone())
            .filter(|s| !s.trim().is_empty())
            .map(|s| expand_tilde(&s))
            .unwrap_or_else(default_cursor_dir);

        let (integrity_key, key_err) = load_integrity_key(&file_cfg.integrity, &resolved_data);
        let integrity_key_error = config_parse_error.clone().or(key_err);

        let mut http = file_cfg.http.clone();
        if http.bind.trim().is_empty() {
            http.bind = default_http_bind();
        }
        if let Some(v) = env_kiroku("HTTP_ENABLED") {
            http.enabled =
                v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes");
        }
        if let Some(v) = env_kiroku("HTTP_BIND")
            && !v.trim().is_empty()
        {
            http.bind = v.trim().to_string();
        }
        if let Some(v) = env_kiroku("HTTP_TOKEN_FILE")
            && !v.trim().is_empty()
        {
            http.token_file = Some(v.trim().to_string());
        }
        if let Some(v) = env_kiroku("HTTP_ALLOWED_ORIGINS") {
            http.allowed_origins = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = env_kiroku("HTTP_LOCKED_AGENT_ID") {
            let trimmed = v.trim();
            http.locked_agent_id = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        } else {
            http.locked_agent_id = http
                .locked_agent_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string);
        }
        let http_token = env_kiroku("HTTP_TOKEN").map(|s| s.trim().to_string());

        let mut reranker = file_cfg.reranker.clone();
        if let Some(v) = env_kiroku("RERANK_ENABLED") {
            reranker.enabled =
                v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes");
        }
        if let Some(v) = env_kiroku("RERANK_BACKEND") {
            reranker.backend = v.trim().to_lowercase();
        }
        if reranker.backend.trim().is_empty() {
            reranker.backend = default_reranker_backend();
        }
        reranker.url = env_kiroku("RERANK_URL").or(reranker.url);
        reranker.model = env_kiroku("RERANK_MODEL").or(reranker.model);
        reranker.api_key = env_kiroku("RERANK_HTTP_KEY").or(reranker.api_key);
        if let Some(v) = env_kiroku("RERANK_CANDIDATES")
            && let Ok(n) = v.trim().parse::<usize>()
        {
            reranker.candidates = n;
        }
        if let Some(v) = env_kiroku("RERANK_MAX_DOC_CHARS")
            && let Ok(n) = v.trim().parse::<usize>()
        {
            reranker.max_doc_chars = n;
        }
        if let Some(v) = env_kiroku("RERANK_TIMEOUT_SECS")
            && let Ok(n) = v.trim().parse::<u64>()
        {
            reranker.timeout_secs = n;
        }
        reranker.candidates = reranker.candidates.clamp(1, 500);
        reranker.max_doc_chars = reranker.max_doc_chars.max(64);
        reranker.timeout_secs = reranker.timeout_secs.max(1);

        let mut backup = file_cfg.backup.clone();
        if let Some(v) = env_kiroku("BACKUP_ENABLED") {
            backup.enabled =
                v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes");
        }
        backup.interval_hours = backup.interval_hours.max(1);
        backup.keep_daily = backup.keep_daily.max(1);
        backup.keep_weekly = backup.keep_weekly.max(1);

        let mut rigor = file_cfg.rigor.clone();
        if let Some(v) = env_kiroku("RIGOR_MODE") {
            rigor.mode = v.trim().to_ascii_lowercase();
        }
        let raw_rigor_mode = rigor.mode.trim().to_ascii_lowercase();
        if !matches!(raw_rigor_mode.as_str(), "" | "off" | "advisory" | "strict") {
            eprintln!(
                "[kiroku] warning: unrecognized [rigor].mode={raw_rigor_mode:?}; expected 'off', 'advisory', or 'strict' (falling back to 'off')"
            );
        }
        rigor.mode = rigor.normalized_mode().to_string();
        if let Some(v) = env_kiroku("RIGOR_CATEGORIES") {
            rigor.categories = v
                .split(',')
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
        } else {
            rigor.categories = rigor
                .categories
                .iter()
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = env_kiroku("RIGOR_PROJECTS") {
            rigor.projects = v
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        } else {
            rigor.projects = rigor
                .projects
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
        }
        if let Some(v) = env_kiroku("RIGOR_FACT_SCOPE") {
            rigor.fact_scope = v.trim().to_ascii_lowercase();
        }
        let raw_fact_scope = rigor.fact_scope.trim().to_ascii_lowercase();
        rigor.fact_scope = match raw_fact_scope.as_str() {
            "" | "non_user_group" => "non_user_group".to_string(),
            "projects_only" => "projects_only".to_string(),
            "off" => "off".to_string(),
            other => {
                eprintln!(
                    "[kiroku] warning: unrecognized [rigor].fact_scope={other:?}; expected 'non_user_group', 'projects_only', or 'off' (falling back to 'non_user_group')"
                );
                "non_user_group".to_string()
            }
        };
        if let Some(sim) = rigor.prior_art_min_similarity {
            rigor.prior_art_min_similarity = Some(sim.clamp(0.0, 1.0));
        }
        rigor.prior_art_top_k = rigor.prior_art_top_k.clamp(1, 10);
        rigor.entropy_min_samples = rigor.entropy_min_samples.max(2);
        rigor.entropy_min_normalized = rigor.entropy_min_normalized.clamp(0.0, 1.0);
        rigor.entropy_max_dominant_share = rigor.entropy_max_dominant_share.clamp(0.0, 1.0);

        let mut core = file_cfg.core.clone();
        core.shared_writers = normalize_core_shared_writers(&core.shared_writers);

        Self {
            data_dir: resolved_data,
            t3_userdata_dir,
            antigravity_dir: resolved_ag,
            antigravity_dirs: ag_dirs,
            claude_projects_dir,
            opencode_db_path,
            berserker_db_path,
            hermes_home,
            hermes_state_db,
            hermes_sources,
            hermes_profiles,
            grok_sessions_dir,
            codex_sessions_dir,
            cursor_dir,
            pi_omp_dirs: pi_dirs,
            extra_transcript_dirs,
            timezone_name: tz,
            embedding_model: model,
            embedding_backend: backend,
            embedding_http_url: http_url,
            embedding_http_api_key: http_api_key,
            embedding_dims,
            embedding_intra_threads,
            embedding_sessions,
            embedding_query_prefix: query_prefix,
            embedding_doc_prefix: doc_prefix,
            embedding_chunk_chars: file_cfg.embedder.chunk_chars,
            embedding_chunk_overlap_chars: file_cfg.embedder.chunk_overlap_chars,
            embedding_model_sha256: model_sha256,
            ort_sha256,
            allow_unverified_onnx,
            embedding_min_similarity: min_similarity,
            embedding_execution_provider,
            embedding_device_id,
            embedding_storage_quant: env_kiroku("EMBED_STORAGE_QUANT")
                .or(file_cfg.embedder.storage_quant)
                .map(|s| normalize_storage_quant(&s))
                .unwrap_or_else(|| "auto".to_string()),
            embedding_idle_unload_secs: env_kiroku("EMBED_IDLE_UNLOAD_SECS")
                .and_then(|s| s.trim().parse::<u64>().ok())
                .or(file_cfg.embedder.idle_unload_secs)
                .unwrap_or(DEFAULT_EMBEDDER_IDLE_UNLOAD_SECS),
            default_agent_id: resolved_agent,
            user_aliases,
            agent_aliases: aliases,
            workspace_aliases,
            socket_path,
            recency_weight: file_cfg.search.recency_weight,
            recency_half_life_days: file_cfg.search.recency_half_life_days,
            vector_cache_quant: env_kiroku("VECTOR_CACHE_QUANT")
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .unwrap_or(file_cfg.search.vector_cache_quant),
            brief_budget_bytes,
            core,
            watcher,
            sleep,
            backup,
            markdown: file_cfg.markdown,
            updates,
            integrity_key,
            config_parse_error,
            integrity_key_error,
            http,
            http_token,
            reranker,
            rigor,
            had_config_file,
        }
    }

    pub fn for_test(data_dir: PathBuf) -> Self {
        let sock = safe_socket_path(data_dir.join("kiroku.sock"), &data_dir);
        Self {
            data_dir: data_dir.clone(),
            t3_userdata_dir: data_dir.join("__no_t3__"),
            antigravity_dir: data_dir.join("__no_ag__"),
            antigravity_dirs: vec![data_dir.join("__no_ag__")],
            claude_projects_dir: data_dir.join("__no_cc__"),
            opencode_db_path: data_dir.join("__no_oc.db"),
            berserker_db_path: data_dir.join("__no_bsk.db"),
            hermes_home: data_dir.join("__no_hermes__"),
            hermes_state_db: data_dir.join("__no_hermes.db"),
            hermes_sources: default_hermes_sources(),
            hermes_profiles: Vec::new(),
            grok_sessions_dir: data_dir.join("__no_gk__"),
            codex_sessions_dir: data_dir.join("__no_cx__"),
            cursor_dir: data_dir.join("__no_cur__"),
            pi_omp_dirs: vec![data_dir.join("__no_pi__")],
            extra_transcript_dirs: Vec::new(),
            timezone_name: "UTC".to_string(),
            embedding_model: DEFAULT_EMBEDDING_MODEL.to_string(),
            embedding_backend: "hash".to_string(),
            embedding_http_url: None,
            embedding_http_api_key: None,
            embedding_dims: None,
            embedding_intra_threads: None,
            embedding_sessions: None,
            embedding_query_prefix: None,
            embedding_doc_prefix: None,
            embedding_chunk_chars: None,
            embedding_chunk_overlap_chars: None,
            embedding_model_sha256: None,
            ort_sha256: None,
            allow_unverified_onnx: false,
            embedding_min_similarity: None,
            embedding_execution_provider: "cpu".to_string(),
            embedding_device_id: 0,
            embedding_storage_quant: "auto".to_string(),
            embedding_idle_unload_secs: DEFAULT_EMBEDDER_IDLE_UNLOAD_SECS,
            default_agent_id: DEFAULT_AGENT_ID.to_string(),
            user_aliases: vec![USER_SCOPE.to_string()],
            agent_aliases: HashMap::new(),
            workspace_aliases: HashMap::new(),
            socket_path: sock,
            recency_weight: 0.0,
            recency_half_life_days: 45.0,
            vector_cache_quant: default_vector_cache_quant(),
            brief_budget_bytes: DEFAULT_BRIEF_BUDGET_BYTES,
            core: CoreSection::default(),
            watcher: WatcherSection {
                enabled: false,
                interval_secs: 120,
                embed_new_turns: false,
            },
            sleep: SleepSection::default(),
            backup: BackupSection::default(),
            markdown: MarkdownSection::default(),
            updates: UpdatesSection {
                check_enabled: false,
                check_interval_hours: 24,
                repo: default_update_repo(),
                auto_sync_harnesses: false,
            },
            integrity_key: None,
            config_parse_error: None,
            integrity_key_error: None,
            http: HttpSection::default(),
            http_token: None,
            reranker: RerankerSection::default(),
            rigor: RigorSection::default(),
            had_config_file: false,
        }
    }

    /// True when `[rigor]` is enabled and applies to an episode with `(category, projects)`.
    pub fn rigor_applies_to_episode(&self, category: &str, projects: &[String]) -> bool {
        if !self.rigor.is_enabled() {
            return false;
        }
        let cat = category.trim().to_ascii_lowercase();
        if !self.rigor.categories.iter().any(|c| c == &cat) {
            return false;
        }
        if self.rigor.projects.is_empty() {
            return true;
        }
        projects.iter().any(|p| {
            let pt = p.trim();
            !pt.is_empty()
                && self
                    .rigor
                    .projects
                    .iter()
                    .any(|rp| rp.eq_ignore_ascii_case(pt))
        })
    }

    /// True when `[rigor]` is enabled and applies to a fact with `(scope, subject, predicate)`.
    /// Always exempts private lineage facts (`scope != "group"`), user-profile subjects matching
    /// `[user] aliases`, and soft `preference` predicates.
    pub fn rigor_applies_to_fact(&self, scope: &str, subject: &str, predicate: &str) -> bool {
        if !self.rigor.is_enabled() || self.rigor.fact_scope == "off" {
            return false;
        }
        if !scope.trim().eq_ignore_ascii_case(GROUP_SCOPE) {
            return false;
        }
        let subj = subject.trim();
        if subj.is_empty() {
            return false;
        }
        if self
            .user_aliases
            .iter()
            .any(|ua| ua.eq_ignore_ascii_case(subj))
        {
            return false;
        }
        if predicate.trim().eq_ignore_ascii_case("preference") {
            return false;
        }
        if self.rigor.fact_scope == "projects_only" || !self.rigor.projects.is_empty() {
            return self
                .rigor
                .projects
                .iter()
                .any(|rp| rp.eq_ignore_ascii_case(subj));
        }
        true
    }

    /// Resolve a Hermes profile home directory (`default` -> `self.hermes_home`,
    /// `<name>` -> `self.hermes_home/profiles/<name>`). Returns `None` on invalid/traversal names.
    pub fn hermes_profile_dir(&self, profile: &str) -> Option<PathBuf> {
        let p = profile.trim();
        if p.eq_ignore_ascii_case("default") {
            return Some(self.hermes_home.clone());
        }
        if !is_valid_hermes_profile_name(p) {
            return None;
        }
        Some(self.hermes_home.join("profiles").join(p))
    }

    pub fn resolve_agent(&self, agent_id: Option<&str>) -> String {
        normalize_agent_id_with_aliases(agent_id, &self.default_agent_id, &self.agent_aliases)
    }

    /// Optional advanced persona routing via `[workspace_aliases]` in `config.toml`.
    /// Checks exact `"<workspace>:<lineage>"` first (e.g. `"novel:opus" = "aria"`), then
    /// workspace-wide `"<workspace>"` (e.g. `"novel" = "aria"`), matching both full label and basename.
    pub fn apply_workspace_alias(&self, workspace: &str, current_agent: &str) -> String {
        if self.workspace_aliases.is_empty() {
            return current_agent.to_string();
        }
        // Windows workspaces compare case-insensitively with one separator
        // style; other labels keep the historical lowercase matching.
        let ws_lc = workspace_comparison_key(workspace);
        if ws_lc.is_empty() {
            return current_agent.to_string();
        }
        let ag_lc = current_agent.trim().to_lowercase();
        let base_lc = ws_lc.rsplit('/').next().unwrap_or(&ws_lc);

        let candidates = [
            format!("{ws_lc}:{ag_lc}"),
            format!("{base_lc}:{ag_lc}"),
            ws_lc.clone(),
            base_lc.to_string(),
        ];
        for key in &candidates {
            if let Some(target) = self
                .workspace_aliases
                .iter()
                .find(|(k, _)| normalize_workspace_alias_key(k) == *key)
                .map(|(_, v)| v)
            {
                return self.resolve_agent(Some(target));
            }
        }
        current_agent.to_string()
    }

    /// Backwards-compatible DB path: uses existing `chronicle.db` if present, otherwise `kiroku.db`.
    /// If `chronicle.db` is a stray 0-byte file while `kiroku.db` exists and is non-empty, prefers
    /// `kiroku.db` so an empty placeholder never shadows a live store.
    pub fn db_path(&self) -> PathBuf {
        let legacy = self.data_dir.join("chronicle.db");
        let modern = self.data_dir.join("kiroku.db");
        if legacy.exists() {
            let legacy_len = fs::metadata(&legacy).map(|m| m.len()).unwrap_or(0);
            let modern_len = fs::metadata(&modern).map(|m| m.len()).unwrap_or(0);
            if legacy_len == 0 && modern_len > 0 {
                return modern;
            }
            return legacy;
        }
        modern
    }

    pub fn config_toml_path(&self) -> PathBuf {
        self.data_dir.join("config.toml")
    }

    pub fn http_token_path(&self) -> PathBuf {
        if let Some(ref tf) = self.http.token_file
            && !tf.trim().is_empty()
        {
            let expanded = expand_tilde(tf.trim());
            if expanded.is_absolute() {
                return expanded;
            }
            return self.data_dir.join(expanded);
        }
        self.data_dir.join(".http_token")
    }

    pub fn markdown_dir(&self) -> PathBuf {
        self.data_dir.join("markdown")
    }

    pub fn extracted_dir(&self) -> PathBuf {
        self.data_dir.join("extracted")
    }

    pub fn models_dir(&self) -> PathBuf {
        if crate::embedder::lookup_onnx_model(&self.embedding_model).is_none() {
            let trimmed = self.embedding_model.trim();
            if !trimmed.is_empty()
                && !trimmed.contains("..")
                && !trimmed.contains('/')
                && !trimmed.contains('\\')
            {
                let custom_local = self.data_dir.join("models").join(trimmed);
                if custom_local.is_dir() {
                    return custom_local;
                }
            }
            if !trimmed.is_empty() {
                let explicit = expand_tilde(trimmed);
                if explicit.is_dir() && explicit.join("tokenizer.json").is_file() {
                    return explicit;
                }
            }
        }
        let spec = crate::embedder::lookup_onnx_model(&self.embedding_model)
            .unwrap_or_else(crate::embedder::default_onnx_spec);
        let local = self.data_dir.join("models").join(spec.dir_slug);
        if local.join(spec.onnx_local_name).exists() {
            return local;
        }
        if let Ok(exe) = env::current_exe()
            && let Some(parent) = exe.parent()
        {
            let bundled = parent.join("models").join(spec.dir_slug);
            if bundled.join(spec.onnx_local_name).exists() {
                return bundled;
            }
        }
        // Backwards-compatibility fallback: if using the default model name and a legacy
        // `bge-small-en-v1.5-onnx-Q` directory is present locally, resolve it cleanly.
        let legacy = crate::embedder::legacy_fast_onnx_spec();
        if spec.dir_slug != legacy.dir_slug
            && self
                .embedding_model
                .eq_ignore_ascii_case(DEFAULT_EMBEDDING_MODEL)
        {
            let legacy_local = self.data_dir.join("models").join(legacy.dir_slug);
            if legacy_local.join(legacy.onnx_local_name).exists() {
                return legacy_local;
            }
            if let Ok(exe) = env::current_exe()
                && let Some(parent) = exe.parent()
            {
                let legacy_bundled = parent.join("models").join(legacy.dir_slug);
                if legacy_bundled.join(legacy.onnx_local_name).exists() {
                    return legacy_bundled;
                }
            }
        }
        local
    }

    pub fn ort_dylib_path(&self) -> PathBuf {
        if let Ok(p) = env::var("ORT_DYLIB_PATH")
            && !p.trim().is_empty()
        {
            return expand_tilde(&p);
        }
        let lib_name = ort_library_filename();
        let local = self.data_dir.join("lib").join(lib_name);
        if local.exists() {
            return local;
        }
        if let Ok(exe) = env::current_exe()
            && let Some(parent) = exe.parent()
        {
            let bundled = parent.join("lib").join(lib_name);
            if bundled.exists() {
                return bundled;
            }
        }
        let root_lib = default_data_dir().join("lib").join(lib_name);
        if root_lib.exists() {
            return root_lib;
        }
        for sys_dir in [
            "/opt/homebrew/lib",
            "/usr/local/lib",
            "/usr/lib/x86_64-linux-gnu",
            "/usr/lib/aarch64-linux-gnu",
            "/usr/lib",
        ] {
            let cand = Path::new(sys_dir).join(lib_name);
            if cand.exists() {
                return cand;
            }
        }
        local
    }

    pub fn summaries_db_path(&self) -> PathBuf {
        self.antigravity_dir.join("conversation_summaries.db")
    }

    pub fn brain_dir(&self) -> PathBuf {
        self.antigravity_dir.join("brain")
    }

    /// Expand ONNX preset shorthands ("balanced", "fast", "multilingual", "heavy") and honor the
    /// legacy `bge-small-en-v1.5-onnx-Q` fallback identically across `from_env` and disk reloads.
    fn resolve_embedding_model_id(
        data_dir: &Path,
        backend: &str,
        raw_model: Option<String>,
    ) -> String {
        match raw_model.filter(|s| !s.trim().is_empty()) {
            Some(m) => {
                if backend.eq_ignore_ascii_case("onnx") {
                    crate::embedder::lookup_onnx_model(&m)
                        .map(|spec| spec.model_id.to_string())
                        .unwrap_or(m)
                } else {
                    m
                }
            }
            None => {
                let legacy_onnx = data_dir
                    .join("models")
                    .join("bge-small-en-v1.5-onnx-Q")
                    .join("model_optimized.onnx");
                let balanced_onnx = data_dir
                    .join("models")
                    .join("bge-base-en-v1.5-onnx-int8")
                    .join("model_int8.onnx");
                if legacy_onnx.is_file() && !balanced_onnx.is_file() {
                    LEGACY_DEFAULT_EMBEDDING_MODEL.to_string()
                } else {
                    DEFAULT_EMBEDDING_MODEL.to_string()
                }
            }
        }
    }

    /// Return a clone with `[embedder]` fields loaded strictly from on-disk `<data_dir>/config.toml`
    /// (ignoring per-process `KIROKU_EMBED*` env overrides) whenever `config.toml` exists.
    /// Prevents multi-harness env-var daemon kill ping-pong and lets a live daemon detect
    /// `config.toml` edits without env shadowing (Issue #34).
    pub fn embedder_from_disk_file_or_self(&self) -> Self {
        let cfg_path = self.data_dir.join("config.toml");
        let Ok(raw) = fs::read_to_string(&cfg_path) else {
            return self.clone();
        };
        let Ok(fc) = toml::from_str::<FileConfig>(&raw) else {
            return self.clone();
        };
        let mut out = self.clone();
        let e = fc.embedder;
        out.embedding_backend = e
            .backend
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "onnx".to_string());
        out.embedding_model =
            Self::resolve_embedding_model_id(&self.data_dir, &out.embedding_backend, e.model);
        out.embedding_http_url = e.http_url.filter(|s| !s.trim().is_empty());
        out.embedding_http_api_key = e.http_api_key.filter(|s| !s.trim().is_empty());
        out.embedding_dims = e.dims;
        out.embedding_query_prefix = e.query_prefix;
        out.embedding_doc_prefix = e.doc_prefix;
        out.embedding_chunk_chars = e.chunk_chars;
        out.embedding_chunk_overlap_chars = e.chunk_overlap_chars;
        out.embedding_model_sha256 = e.model_sha256.filter(|s| !s.trim().is_empty());
        out.ort_sha256 = e.ort_sha256.filter(|s| !s.trim().is_empty());
        out.embedding_min_similarity = e.min_similarity;
        out.embedding_execution_provider = e
            .execution_provider
            .as_deref()
            .map(normalize_execution_provider)
            .unwrap_or_else(|| "cpu".to_string());
        out.embedding_device_id = e.device_id.unwrap_or(0).max(0);
        out.embedding_storage_quant = e
            .storage_quant
            .as_deref()
            .map(normalize_storage_quant)
            .unwrap_or_else(|| "auto".to_string());
        out.embedding_idle_unload_secs = e
            .idle_unload_secs
            .unwrap_or(DEFAULT_EMBEDDER_IDLE_UNLOAD_SECS);
        out
    }
}

/// Canonical 8-field stored-vector fingerprint covering ONLY `[embedder]` settings that affect
/// stored embedding vectors in SQLite (`backend`, `model`, `http_url`, `dims`, `chunk_chars`,
/// `chunk_overlap_chars`, `doc_prefix`, `model_sha256`) (Issue #34).
/// Explicitly excludes query-time / accelerator-only knobs (`query_prefix`, `min_similarity`,
/// `execution_provider`, `device_id`, `ort_sha256`, `storage_quant`).
pub fn embedder_vector_fingerprint(cfg: &ChronicleConfig) -> serde_json::Value {
    let (chunk_chars, chunk_overlap_chars) = crate::embedder::chunk_params(cfg);
    let catalog_spec = crate::embedder::lookup_onnx_model(&cfg.embedding_model);
    let effective_dims = if cfg.embedding_backend.eq_ignore_ascii_case("onnx") {
        if let Some(spec) = catalog_spec {
            Some(spec.resolve_dims(cfg.embedding_dims))
        } else if cfg.embedding_dims.is_some() {
            cfg.embedding_dims
        } else {
            // Custom BYO ONNX folder: read `hidden_size` from `config.json` when present
            // instead of blindly defaulting to the stock catalog model's 768 dims.
            let mdir = cfg.models_dir();
            fs::read_to_string(mdir.join("config.json"))
                .ok()
                .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
                .and_then(|v| v.get("hidden_size").and_then(|h| h.as_u64()))
                .map(|h| h as usize)
        }
    } else {
        cfg.embedding_dims
    };
    let effective_doc_prefix = match cfg.embedding_doc_prefix.as_deref() {
        Some(p) => p.to_string(),
        None => crate::embedder::default_doc_prefix(&cfg.embedding_model)
            .unwrap_or("")
            .to_string(),
    };
    let effective_model_sha = match cfg.embedding_model_sha256.as_deref() {
        Some(s) if !s.trim().is_empty() => s.trim().to_string(),
        _ if cfg.embedding_backend.eq_ignore_ascii_case("onnx") && catalog_spec.is_none() => {
            // Custom BYO ONNX model without explicit pin: fingerprint resolved file name + size + mtime
            // so in-place `.onnx` swaps inside `<data_dir>/models/<custom>/` trigger drift detection.
            let onnx_p = crate::embedder::resolve_onnx_model_path(&cfg.models_dir(), None);
            if let Ok(meta) = fs::metadata(&onnx_p) {
                let fname = onnx_p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("model.onnx");
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                format!("custom:{fname}:{}:{mtime}", meta.len())
            } else {
                String::new()
            }
        }
        _ => String::new(),
    };
    serde_json::json!({
        "backend": cfg.embedding_backend.to_ascii_lowercase(),
        "model": cfg.embedding_model,
        "http_url": cfg.embedding_http_url.as_deref().unwrap_or(""),
        "dims": effective_dims,
        "chunk_chars": chunk_chars,
        "chunk_overlap_chars": chunk_overlap_chars,
        "doc_prefix": effective_doc_prefix,
        "model_sha256": effective_model_sha,
    })
}

/// Short deterministic SHA-256 prefix covering ALL runtime `[embedder]` settings (including
/// `execution_provider`, `device_id`, `query_prefix`, `min_similarity`, `ort_sha256`,
/// `storage_quant`) so `kiroku daemon` & `kiroku doctor` detect any `[embedder]` edit (Issue #34).
pub fn embedder_runtime_config_hash(cfg: &ChronicleConfig) -> String {
    use sha2::{Digest, Sha256};
    let vec_fp = embedder_vector_fingerprint(cfg);
    let full = serde_json::json!({
        "vector": vec_fp,
        "query_prefix": cfg.embedding_query_prefix.as_deref(),
        "min_similarity": cfg.embedding_min_similarity,
        "execution_provider": cfg.embedding_execution_provider,
        "device_id": cfg.embedding_device_id,
        "ort_sha256": cfg.ort_sha256.as_deref().unwrap_or(""),
        "storage_quant": cfg.embedding_storage_quant,
    });
    let digest = Sha256::digest(full.to_string().as_bytes());
    hex::encode(&digest[..8])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sleep_section_sandbox_resolution_and_sanitization() {
        let data_dir = PathBuf::from("/tmp/kiroku-test-data");

        // 1. Default sandbox_root -> <data_dir>/.sleep_sandbox
        let def = SleepSection::default();
        assert_eq!(def.sandbox_dir, None);
        assert!(!def.shared_workspace);
        assert_eq!(
            def.resolve_sandbox_root(&data_dir),
            data_dir.join(".sleep_sandbox")
        );

        // 2. Custom absolute, relative, and tilde sandbox_dir
        let custom_abs = SleepSection {
            sandbox_dir: Some("/var/tmp/custom-dream-box".to_string()),
            ..Default::default()
        };
        assert_eq!(
            custom_abs.resolve_sandbox_root(&data_dir),
            PathBuf::from("/var/tmp/custom-dream-box")
        );

        let custom_rel = SleepSection {
            sandbox_dir: Some("dreams/sandbox".to_string()),
            ..Default::default()
        };
        assert_eq!(
            custom_rel.resolve_sandbox_root(&data_dir),
            data_dir.join("dreams/sandbox")
        );

        let custom_tilde = SleepSection {
            sandbox_dir: Some("~/kiroku-dreams".to_string()),
            ..Default::default()
        };
        assert_eq!(
            custom_tilde.resolve_sandbox_root(&data_dir),
            home_dir().join("kiroku-dreams")
        );

        // Blank whitespace sandbox_dir falls back to default
        let blank_sd = SleepSection {
            sandbox_dir: Some("   ".to_string()),
            ..Default::default()
        };
        assert_eq!(
            blank_sd.resolve_sandbox_root(&data_dir),
            data_dir.join(".sleep_sandbox")
        );

        // 3. Per-lineage subfolder vs shared workspace vs explicit workdir override
        let (wd_iso, is_sb, is_shared) = def.resolve_agent_workdir(&data_dir, "Neon", None);
        assert_eq!(wd_iso, data_dir.join(".sleep_sandbox").join("neon"));
        assert!(is_sb);
        assert!(!is_shared);

        let shared_cfg = SleepSection {
            sandbox_dir: Some("/var/tmp/dream-root".to_string()),
            shared_workspace: true,
            ..Default::default()
        };
        let (wd_shared, is_sb2, is_shared2) =
            shared_cfg.resolve_agent_workdir(&data_dir, "opus", None);
        assert_eq!(wd_shared, PathBuf::from("/var/tmp/dream-root/shared"));
        assert!(is_sb2);
        assert!(is_shared2);

        // Explicit agent.workdir overrides both per-lineage and shared_workspace
        let (wd_explicit, is_sb3, is_shared3) =
            shared_cfg.resolve_agent_workdir(&data_dir, "opus", Some("~/Projects/lab"));
        assert_eq!(wd_explicit, home_dir().join("Projects/lab"));
        assert!(!is_sb3);
        assert!(!is_shared3);

        // 4. Malicious agent_id path traversal sanitization
        for bad in ["..", ".", "/", "\\", "../../../", "   ", "---", "___"] {
            assert_eq!(
                SleepSection::sanitize_sandbox_segment(bad),
                "default",
                "expected fallback default for {bad:?}"
            );
        }
        let trav = SleepSection::sanitize_sandbox_segment("../../etc/passwd");
        assert!(!trav.contains('/'));
        assert!(!trav.contains('\\'));
        assert!(!trav.contains(".."));
        assert_eq!(trav, "etc-passwd");
        let trav_dir = def.resolve_agent_sandbox_dir(&data_dir, "../../etc/passwd");
        assert_eq!(
            trav_dir.parent(),
            Some(data_dir.join(".sleep_sandbox").as_path())
        );
        assert_eq!(
            SleepSection::sanitize_sandbox_segment("Opus 4.5 / Dreamer_1"),
            "opus-4-5-dreamer_1"
        );
    }

    #[test]
    fn test_sleep_timeout_mode_and_pass1_pass2_precedence() {
        assert_eq!(SleepTimeoutMode::default(), SleepTimeoutMode::Soft);
        assert_eq!(SleepTimeoutMode::Soft.as_str(), "soft");
        assert_eq!(SleepTimeoutMode::Hard.as_str(), "hard");
        assert_eq!(
            SleepTimeoutMode::parse_str(" SOFT ").unwrap(),
            SleepTimeoutMode::Soft
        );
        assert_eq!(
            SleepTimeoutMode::parse_str("Hard").unwrap(),
            SleepTimeoutMode::Hard
        );
        assert!(SleepTimeoutMode::parse_str("invalid").is_err());

        // Defaults: Soft, 300s Pass 1, 300s Pass 2 fallback, 300s grace
        let def = SleepSection::default();
        assert_eq!(def.timeout_secs, 300);
        assert_eq!(def.timeout_mode, SleepTimeoutMode::Soft);
        assert_eq!(def.pass2_timeout_secs, None);
        assert_eq!(def.pass2_timeout_mode, None);
        assert_eq!(def.soft_grace_secs, 300);
        assert_eq!(def.startup_stall_secs, 300);
        assert_eq!(def.effective_pass2_timeout_secs(), 300);
        assert_eq!(def.effective_pass2_timeout_mode(), SleepTimeoutMode::Soft);

        // Global Pass 2 overrides
        let sleep_global = SleepSection {
            timeout_secs: 420,
            timeout_mode: SleepTimeoutMode::Hard,
            pass2_timeout_secs: Some(900),
            pass2_timeout_mode: Some(SleepTimeoutMode::Soft),
            soft_grace_secs: 0,
            ..Default::default()
        };
        assert_eq!(sleep_global.effective_pass2_timeout_secs(), 900);
        assert_eq!(
            sleep_global.effective_pass2_timeout_mode(),
            SleepTimeoutMode::Soft
        );

        // Agent with no overrides inherits global Pass 1 and global Pass 2 separately
        let plain_agent = SleepAgentConfig {
            agent_id: "neon".into(),
            harness: "claude".into(),
            ..Default::default()
        };
        assert_eq!(
            plain_agent.effective_pass1_limit(&sleep_global),
            (420, SleepTimeoutMode::Hard)
        );
        assert_eq!(
            plain_agent.effective_pass2_limit(&sleep_global),
            (900, SleepTimeoutMode::Soft)
        );

        // When sleep.pass2_* is None, agent.timeout_* flows into Pass 2 fallback
        let sleep_no_p2 = SleepSection {
            timeout_secs: 300,
            timeout_mode: SleepTimeoutMode::Soft,
            pass2_timeout_secs: None,
            pass2_timeout_mode: None,
            ..Default::default()
        };
        let p1_override_agent = SleepAgentConfig {
            agent_id: "opus".into(),
            harness: "claude".into(),
            timeout_secs: Some(600),
            timeout_mode: Some(SleepTimeoutMode::Hard),
            ..Default::default()
        };
        assert_eq!(
            p1_override_agent.effective_pass1_limit(&sleep_no_p2),
            (600, SleepTimeoutMode::Hard)
        );
        assert_eq!(
            p1_override_agent.effective_pass2_limit(&sleep_no_p2),
            (600, SleepTimeoutMode::Hard)
        );
        // When sleep.pass2_* IS set, it takes precedence over agent.timeout_* for Pass 2
        assert_eq!(
            p1_override_agent.effective_pass2_limit(&sleep_global),
            (900, SleepTimeoutMode::Soft)
        );

        // Explicit agent.pass2_* overrides everything and clamps to [30, 86_400]
        let full_override_agent = SleepAgentConfig {
            agent_id: "mythos".into(),
            harness: "claude".into(),
            timeout_secs: Some(10),
            timeout_mode: Some(SleepTimeoutMode::Soft),
            pass2_timeout_secs: Some(999_999),
            pass2_timeout_mode: Some(SleepTimeoutMode::Hard),
            ..Default::default()
        };
        assert_eq!(
            full_override_agent.effective_pass1_limit(&sleep_global),
            (30, SleepTimeoutMode::Soft)
        );
        assert_eq!(
            full_override_agent.effective_pass2_limit(&sleep_global),
            (86_400, SleepTimeoutMode::Hard)
        );

        // TOML roundtrip with snake_case timeout_mode / pass2_timeout_mode
        let parsed: FileConfig = toml::from_str(
            r#"
[sleep]
enabled = true
timeout_secs = 360
timeout_mode = "hard"
pass2_timeout_secs = 1200
pass2_timeout_mode = "soft"
soft_grace_secs = 0

[[sleep.agents]]
agent_id = "neon"
harness = "agy"
timeout_mode = "soft"
pass2_timeout_secs = 1800
pass2_timeout_mode = "hard"
"#,
        )
        .expect("parse sleep timeout config");
        assert_eq!(parsed.sleep.timeout_secs, 360);
        assert_eq!(parsed.sleep.timeout_mode, SleepTimeoutMode::Hard);
        assert_eq!(parsed.sleep.pass2_timeout_secs, Some(1200));
        assert_eq!(
            parsed.sleep.pass2_timeout_mode,
            Some(SleepTimeoutMode::Soft)
        );
        assert_eq!(parsed.sleep.soft_grace_secs, 0);
        assert_eq!(
            parsed.sleep.agents[0].effective_pass1_limit(&parsed.sleep),
            (360, SleepTimeoutMode::Soft)
        );
        assert_eq!(
            parsed.sleep.agents[0].effective_pass2_limit(&parsed.sleep),
            (1800, SleepTimeoutMode::Hard)
        );
    }
}

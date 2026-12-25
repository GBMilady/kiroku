//! Read-only SQLite & redacted config data provider for Kiroku Desktop.
//!
//! Strictly opens `chronicle.db` with `SQLITE_OPEN_READ_ONLY` so the live chronicle
//! is never mutated or write-locked.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
use rusqlite::functions::FunctionFlags;
use rusqlite::types::{Value, ValueRef};
use rusqlite::{Connection, OpenFlags, params, params_from_iter};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineageCount {
    pub agent_id: String,
    pub display_name: String,
    pub episodes: i64,
    pub chapters: i64,
    pub pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverviewStats {
    pub db_path: String,
    pub db_size_mb: f64,
    pub episodes: i64,
    pub chapters: i64,
    pub facts_active: i64,
    pub facts_total: i64,
    pub raw_turns: i64,
    pub causal_links: i64,
    pub core_sections: i64,
    pub chain_scopes: i64,
    pub latest_chain_head: String,
    pub latest_chain_algo: String,
    pub latest_occurred_at: String,
    pub lineages: Vec<LineageCount>,
    pub rss_mb: f64,
    pub has_rigor_schema: bool,
    pub rigor_tagged_count: i64,
    pub rigor_open_cues: i64,
    pub known_categories: Vec<String>,
    pub known_projects: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpisodeRow {
    pub id: String,
    pub occurred_at: String,
    pub local_date: String,
    pub title: String,
    pub narrative: String,
    pub snippet: String,
    pub author_agent: String,
    pub category: String,
    pub significance: String,
    pub mood: Option<String>,
    pub pinned: bool,
    pub tags: Vec<String>,
    pub people: Vec<String>,
    pub projects: Vec<String>,
    pub link_count: i64,
    pub epistemic_status: Option<String>,
    pub investigation_status: Option<String>,
    pub evidence_basis: Option<String>,
    pub evidence_ref: Option<String>,
    pub rival_refutation: Option<String>,
    pub reconsider_if: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CausalEdge {
    pub src_id: String,
    pub target_id: String,
    pub rel_type: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNode {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub author_agent: String,
    pub date: String,
    pub category: String,
    pub hop: u8,
    pub snippet: String,
    pub epistemic_status: Option<String>,
    pub investigation_status: Option<String>,
    pub evidence_basis: Option<String>,
    pub evidence_ref: Option<String>,
    pub rival_refutation: Option<String>,
    pub reconsider_if: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CausalGraph {
    pub center_id: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<CausalEdge>,
    pub has_rigor_data: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvidenceEdgeRow {
    pub rel_type: String,
    pub peer_id: String,
    pub peer_title: String,
    pub peer_kind: String,
    pub direction: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpistemicTransitionRow {
    pub id: i64,
    pub scope: String,
    pub item_type: String,
    pub item_id: String,
    pub actor_agent: String,
    pub from_epistemic_status: Option<String>,
    pub to_epistemic_status: Option<String>,
    pub from_investigation_status: Option<String>,
    pub to_investigation_status: Option<String>,
    pub evidence_ref: Option<String>,
    pub rival_refutation: Option<String>,
    pub reconsider_if: Option<String>,
    pub reason: String,
    pub transitioned_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemEvidenceDetails {
    pub edges: Vec<EvidenceEdgeRow>,
    pub transitions: Vec<EpistemicTransitionRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigorCueRow {
    pub id: String,
    pub agent_id: String,
    pub cue_kind: String,
    pub item_type: Option<String>,
    pub item_id: Option<String>,
    pub trigger_item_id: Option<String>,
    pub summary: String,
    pub status: String,
    pub created_at: String,
    pub resolved_at: Option<String>,
    pub resolved_by: Option<String>,
    pub resolution_note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagEntropySummary {
    pub total_tagged: i64,
    pub confirmed: i64,
    pub inferred: i64,
    pub speculation: i64,
    pub refuted: i64,
    pub parked: i64,
    pub reopened: i64,
    pub closed: i64,
    pub normalized_entropy: f64,
    pub dominant_tag: Option<String>,
    pub dominant_share: f64,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TailscaleStatus {
    pub installed: bool,
    pub running: bool,
    pub ipv4: Option<String>,
    pub dns_name: Option<String>,
    pub tailnet_name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HttpTokenCopyResult {
    pub copied: bool,
    pub clear_after_secs: u64,
    pub token_path_display: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HmacProvisionRequest {
    pub key_path: Option<String>,
    #[serde(default)]
    pub use_existing: bool,
    #[serde(default = "default_true_flag")]
    pub run_reseal: bool,
    pub expected_config_sha256: Option<String>,
}

fn default_true_flag() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HmacProvisionResult {
    pub key_path: String,
    pub key_path_display: String,
    pub created_new: bool,
    pub config_updated: bool,
    pub backup_summary: Option<String>,
    pub reseal_ok: bool,
    pub reseal_detail: Option<String>,
    pub verified_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigorSnapshot {
    pub has_schema: bool,
    pub mode: String,
    pub tagged_episodes: i64,
    pub tagged_facts: i64,
    pub evidence_links: i64,
    pub transitions_count: i64,
    pub open_cues_count: i64,
    pub eureka_open: i64,
    pub drift_open: i64,
    pub cues: Vec<RigorCueRow>,
    pub entropy: TagEntropySummary,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreSectionRow {
    pub scope: String,
    pub section: String,
    pub content: String,
    pub version: i64,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FactRow {
    pub id: String,
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub scope: String,
    pub author_agent: String,
    pub confidence: f64,
    pub valid_from: String,
    pub valid_to: Option<String>,
    pub superseded_by: Option<String>,
    pub source_episode_id: Option<String>,
    pub notes: String,
    pub is_active: bool,
    pub epistemic_status: Option<String>,
    pub investigation_status: Option<String>,
    pub evidence_basis: Option<String>,
    pub evidence_ref: Option<String>,
    pub rival_refutation: Option<String>,
    pub reconsider_if: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrityHeadRow {
    pub scope: String,
    pub head_seq: i64,
    pub head_hash: String,
    pub algo: String,
    pub updated_at: String,
    #[serde(default)]
    pub pending_sessions: i64,
    #[serde(default)]
    pub unconsolidated_episodes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HubNode {
    pub id: String,
    pub title: String,
    pub author_agent: String,
    pub date: String,
    pub degree: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarnessProbe {
    pub name: String,
    pub slug: String,
    pub kind: String,
    pub detected: bool,
    pub mcp_wired: bool,
    pub config_path: String,
    pub sample_snippet: String,
    pub default_brief_budget: i64,
    pub max_brief_budget: i64,
    pub wired_brief_budget: Option<i64>,
    pub wired_agent_id: Option<String>,
    pub agent_budgets: HashMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityDay {
    pub date: String,
    pub total: i64,
    pub by_lineage: HashMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawTurnRow {
    pub id: String,
    pub conversation_id: String,
    pub step_index: i64,
    pub role: String,
    pub local_date: String,
    pub occurred_at: String,
    pub thread_title: String,
    pub workspace: String,
    pub author_agent: String,
    pub model_name: String,
    pub thread_kind: String,
    pub snippet: String,
    pub char_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotlightHit {
    /// `episode` | `chapter` | `fact` | `core` | `raw`
    pub kind: String,
    /// Row id; core sections have none, so theirs is `scope:section`.
    pub id: String,
    pub title: String,
    pub excerpt: String,
    pub author_agent: String,
    pub date: String,
    pub occurred_at: String,
    pub meta: String,
    pub score: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotlightResponse {
    pub query: String,
    /// Every match across all five kinds, regardless of the `kind` filter or `limit`.
    pub total: usize,
    pub counts: HashMap<String, usize>,
    pub hits: Vec<SpotlightHit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterDetail {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub author_agent: String,
    pub level: String,
    pub start_date: String,
    pub end_date: String,
    pub tags: Vec<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentIdentity {
    pub agent_id: String,
    pub display_name: Option<String>,
    pub harness: Option<String>,
    pub profile: Option<String>,
    pub avatar_data_uri: Option<String>,
    pub avatar_source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SleepAgentPreview {
    pub agent_id: String,
    pub harness: String,
    pub model: String,
    pub profile: Option<String>,
    pub tool_policy: String,
    pub allow_web: bool,
    pub allow_unrestricted_tools: bool,
    pub single_pass: bool,
    pub dream_on_idle: bool,
    pub workdir: Option<String>,
    pub agenda: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedderModelSpecInfo {
    pub preset: String,
    pub model_id: String,
    pub hf_repo: String,
    pub dir_slug: String,
    pub license: String,
    pub dims: usize,
    pub native_dims: usize,
    pub mrl_dims: Vec<usize>,
    pub min_similarity: f64,
    pub approx_disk_mb: u64,
    pub approx_daemon_rss_mb: u64,
    pub summary: String,
    pub init_command: String,
    pub installed: bool,
    pub disk_bytes: u64,
    pub recommended_en: bool,
    pub recommended_cjk: bool,
    pub feasible: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProbeSummary {
    pub os: String,
    pub arch: String,
    pub logical_cores: usize,
    pub perf_cores: usize,
    pub total_ram_mb: Option<u64>,
    pub available_ram_mb: Option<u64>,
    pub wired_ram_mb: Option<u64>,
    pub disk_free_mb: Option<u64>,
    pub gpu_hint: Option<String>,
    pub simd: Vec<String>,
    pub local_llm_processes: Vec<String>,
    pub local_http_endpoints: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionProviderOption {
    pub id: String,
    pub label: String,
    pub ort_name: String,
    pub accelerator_kind: String,
    pub os_targets: Vec<String>,
    pub hardware_detected: bool,
    pub compiled_in_ort: bool,
    pub selectable: bool,
    pub install_hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionProviderCatalog {
    pub os: String,
    pub arch: String,
    pub configured: String,
    pub auto_resolved: String,
    pub active: Option<String>,
    pub ort_available_providers: Vec<String>,
    pub providers: Vec<ExecutionProviderOption>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomEmbedderModelInfo {
    pub id: String,
    pub path: String,
    pub onnx_file: String,
    pub dims_hint: Option<usize>,
    pub disk_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedderCatalogSnapshot {
    pub hardware: HardwareProbeSummary,
    pub recommended_en: String,
    pub recommended_cjk: String,
    pub heavy_feasible: bool,
    pub http_available: bool,
    pub rationale: String,
    pub kiroku_bin: Option<String>,
    pub models_dir: String,
    pub models: Vec<EmbedderModelSpecInfo>,
    pub custom_models: Vec<CustomEmbedderModelInfo>,
    pub execution_providers: ExecutionProviderCatalog,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedderDownloadResult {
    pub preset: String,
    pub model_id: String,
    pub installed: bool,
    pub daemon_reloaded: bool,
    pub needs_reembed: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDownloadProgress {
    pub preset: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: f64,
    pub speed_bps: f64,
    pub eta_secs: Option<u64>,
    pub phase: String, // "downloading" | "verifying"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupDestPreview {
    pub path: String,
    pub mounted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackfillPromptItem {
    pub lineage: String,
    pub prompt_path: String,
    pub digest_path: Option<String>,
    pub prompt_text: String,
    pub turns: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupStatusSnapshot {
    pub db_exists: bool,
    pub config_exists: bool,
    pub data_dir: String,
    pub kiroku_bin: Option<String>,
    pub os_username: Option<String>,
    pub episodes: i64,
    pub raw_turns: i64,
    pub needs_onboarding: bool,
    pub existing_prompts: Vec<BackfillPromptItem>,
    pub bootstrap_md: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitRequest {
    pub agent_id: String,
    pub embed_model: String,
    pub user_aliases: Vec<String>,
    pub timezone: Option<String>,
    pub watcher_enabled: bool,
    pub watcher_interval_secs: i64,
    pub force_config: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitResult {
    pub initialized: bool,
    pub data_dir: String,
    pub config_path: String,
    pub embed_model: String,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredModelRow {
    pub model_name: String,
    pub resolved_lineage: String,
    pub is_fallback: bool,
    pub sessions: usize,
    pub turns: usize,
    pub workspaces: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackfillDiscoverSnapshot {
    pub total_turns: usize,
    pub sleep_excluded: usize,
    pub default_agent_id: String,
    pub harnesses: Vec<(String, usize)>,
    pub by_agent: Vec<(String, usize)>,
    pub models_discovered: Vec<DiscoveredModelRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackfillRunRequest {
    pub mode: String,
    pub target_agent: Option<String>,
    pub embed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackfillRunResult {
    pub mode: String,
    pub total_turns_extracted: usize,
    pub indexed_new: usize,
    pub prompts: Vec<BackfillPromptItem>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomMcpApplyRequest {
    pub config_path: Option<String>,
    pub container_key: String,
    pub agent_id: String,
    pub budget: i64,
    pub extra_transcript_dir: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CliActionResult {
    pub ok: bool,
    pub summary: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainVerifyResult {
    pub ok: bool,
    pub skip_raw: bool,
    pub scopes_verified: usize,
    pub anomaly_count: usize,
    pub anomalies: Vec<String>,
    pub forensic_diff: Option<String>,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonControlResult {
    pub ok: bool,
    pub action: String,
    pub running: bool,
    pub pid: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveEvent {
    pub kind: String,
    pub rev: u64,
    pub source: String,
    pub daemon_online: bool,
    pub daemon_pid: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AvatarSaveResult {
    pub agent_id: String,
    pub path: String,
    pub data_uri: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PickedAvatarImage {
    pub file_name: String,
    pub data_uri: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexScopeProgress {
    pub scope: String,
    pub label: String,
    pub embedded: i64,
    pub total: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexProgressSnapshot {
    pub embeddings_enabled: bool,
    pub backend: String,
    pub model: String,
    pub embed_lock_active: bool,
    pub total_items: i64,
    pub embedded_items: i64,
    pub missing_items: i64,
    pub percent: f64,
    pub active: bool,
    pub scopes: Vec<IndexScopeProgress>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub sha256_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppUpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub tag_name: Option<String>,
    pub update_available: bool,
    #[serde(default)]
    pub is_dev_ahead: bool,
    pub release_name: Option<String>,
    pub published_at: Option<String>,
    pub changelog_md: Option<String>,
    pub release_url: Option<String>,
    pub installer_asset: Option<UpdateAssetInfo>,
    pub cli_version: Option<String>,
    pub check_enabled: bool,
    pub from_cache: bool,
    pub checked_at: String,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReconcileStep {
    pub id: String,
    pub label: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppUpdateInstallResult {
    pub ok: bool,
    pub tag: String,
    pub downloaded_path: Option<String>,
    pub sha256_verified: bool,
    pub installer_launched: bool,
    pub opened_release_page: bool,
    pub steps: Vec<ReconcileStep>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostUpdateState {
    pub needs_reconcile: bool,
    pub reason: Option<String>,
    pub from_version: Option<String>,
    pub to_version: String,
    pub cli_version: Option<String>,
    pub changelog_md: Option<String>,
    pub release_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostUpdateReconcileResult {
    pub ok: bool,
    pub from_version: Option<String>,
    pub to_version: String,
    pub steps: Vec<ReconcileStep>,
    pub forensic_diff: Option<String>,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigChange {
    pub section: String,
    pub key: String,
    pub value: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSaveRequest {
    pub expected_sha256: String,
    pub changes: Vec<ConfigChange>,
    pub sleep_agents: Option<Vec<SleepAgentPreview>>,
    pub reload_daemon: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConfigSaveResult {
    pub config_path: String,
    pub new_sha256: String,
    pub backup_path: Option<String>,
    pub applied_changes: usize,
    pub daemon_reloaded: bool,
    pub daemon_pid: Option<String>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactedConfigSnapshot {
    pub config_path: String,
    #[serde(default)]
    pub config_path_display: String,
    pub exists: bool,
    pub config_sha256: String,
    pub config_error: Option<String>,
    pub default_agent_id: String,
    pub timezone: String,
    pub user_aliases: Vec<String>,
    pub aliases: Vec<(String, String)>,
    pub workspace_aliases: Vec<(String, String)>,
    pub avatars: Vec<(String, String)>,
    pub watcher_enabled: bool,
    pub watcher_interval_secs: i64,
    pub watcher_embed_new_turns: bool,
    pub embedder_backend: String,
    pub embedder_model: String,
    pub embedder_execution_provider: String,
    pub embedder_device_id: i64,
    pub embedder_http_url: Option<String>,
    pub embedder_http_api_key_set: bool,
    pub embedder_dims: Option<i64>,
    pub embedder_min_similarity: Option<f64>,
    pub embedder_chunk_chars: Option<i64>,
    pub embedder_chunk_overlap_chars: Option<i64>,
    pub embedder_query_prefix: Option<String>,
    pub embedder_doc_prefix: Option<String>,
    pub embedder_model_sha256: Option<String>,
    pub embedder_ort_sha256: Option<String>,
    pub embedder_storage_quant: String,
    pub vector_cache_quant: String,
    pub recency_weight: f64,
    pub recency_half_life_days: f64,
    pub boot_brief_budget_bytes: i64,
    pub sleep_enabled: bool,
    pub sleep_interval_hours: i64,
    pub sleep_idle_mins: i64,
    pub sleep_timeout_secs: i64,
    pub sleep_agents: Vec<SleepAgentPreview>,
    pub markdown_enabled: bool,
    pub markdown_include_private_episodes: bool,
    pub markdown_include_self_core: bool,
    pub markdown_include_private_facts: bool,
    pub backup_enabled: bool,
    pub backup_interval_hours: i64,
    pub backup_keep_daily: i64,
    pub backup_keep_weekly: i64,
    pub backup_keep_full_snapshots: i64,
    pub backup_compression: String,
    pub backup_pre_migration_retention_days: i64,
    pub backup_include_slim: bool,
    pub backup_include_transcripts: bool,
    pub backup_include_markdown: bool,
    pub backup_restrict_permissions: bool,
    pub backup_dests: Vec<BackupDestPreview>,
    pub backup_dests_configured: Vec<String>,
    pub backup_transcript_dests: Vec<String>,
    pub backup_vault_dir: Option<String>,
    pub backup_vault_push: bool,
    pub backup_vault_replays: bool,
    pub backup_vault_keep_commits: i64,
    pub paths_antigravity_dirs: Vec<String>,
    pub paths_t3_userdata_dir: Option<String>,
    pub paths_claude_projects_dir: Option<String>,
    pub paths_opencode_db_path: Option<String>,
    pub paths_hermes_state_db: Option<String>,
    pub paths_hermes_sources: Option<Vec<String>>,
    pub paths_hermes_profiles: Vec<String>,
    pub paths_grok_sessions_dir: Option<String>,
    pub paths_codex_sessions_dir: Option<String>,
    pub paths_cursor_dir: Option<String>,
    pub paths_pi_omp_dirs: Vec<String>,
    pub paths_extra_transcript_dirs: Vec<String>,
    pub updates_check_enabled: bool,
    pub updates_check_interval_hours: i64,
    pub updates_repo: String,
    pub updates_auto_sync_harnesses: bool,
    pub http_enabled: bool,
    pub http_bind: String,
    pub http_token_file: Option<String>,
    pub http_allowed_origins: Vec<String>,
    pub integrity_hmac_configured: bool,
    pub integrity_key_file: Option<String>,
    pub recommended_hmac_key_path: String,
    pub core_shared_writers: Vec<String>,
    pub core_confirm_major_rewrites: bool,
    pub reranker_enabled: bool,
    pub reranker_url: Option<String>,
    pub reranker_model: Option<String>,
    pub reranker_api_key_set: bool,
    pub reranker_candidates: i64,
    pub reranker_max_doc_chars: i64,
    pub reranker_timeout_secs: i64,
    pub rigor_mode: String,
    pub rigor_categories: Vec<String>,
    pub rigor_projects: Vec<String>,
    pub rigor_fact_scope: String,
    pub rigor_prior_art_on_write: bool,
    pub rigor_prior_art_top_k: i64,
    pub rigor_gate_pinned_unverified: bool,
    pub rigor_gate_core_speculation: bool,
    pub rigor_sleep_drift_audit: bool,
    pub rigor_sleep_eureka_sweep: bool,
    pub rigor_eureka_wake_sleep: bool,
    pub rigor_entropy_min_samples: i64,
    pub rigor_entropy_min_normalized: f64,
    pub rigor_entropy_max_dominant_share: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpsSnapshot {
    pub integrity_heads: Vec<IntegrityHeadRow>,
    pub schema_version: i64,
    pub harnesses: Vec<HarnessProbe>,
    pub daemon_socket_present: bool,
    pub daemon_pid: Option<String>,
    pub pending_sessions_hint: i64,
    pub unconsolidated_episodes_hint: i64,
    #[serde(default)]
    pub db_path_display: String,
    pub rss_mb: f64,
    pub activity_30d: Vec<ActivityDay>,
}

pub fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|s| !s.is_empty()))
        .map(PathBuf::from)
}

fn expand_tilde_path(raw: &str, home: Option<&Path>) -> PathBuf {
    if let Some(h) = home
        && let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\"))
    {
        return h.join(rest);
    }
    PathBuf::from(raw)
}

pub fn resolve_db_path() -> PathBuf {
    if let Ok(p) = std::env::var("KIROKU_DESKTOP_DB") {
        let pb = PathBuf::from(p.trim());
        if pb.exists() {
            return pb;
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(dd) = std::env::var("KIROKU_DATA_DIR") {
        let d = PathBuf::from(dd.trim());
        if !d.as_os_str().is_empty() {
            candidates.push(d.join("chronicle.db"));
            candidates.push(d.join("kiroku.db"));
        }
    }
    if let Some(home) = user_home_dir() {
        candidates.push(home.join("Kiroku").join("data").join("chronicle.db"));
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
            && !xdg.trim().is_empty()
        {
            candidates.push(
                PathBuf::from(xdg.trim())
                    .join("kiroku")
                    .join("chronicle.db"),
            );
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA")
            && !local_app.trim().is_empty()
        {
            candidates.push(
                PathBuf::from(local_app.trim())
                    .join("kiroku")
                    .join("chronicle.db"),
            );
        }
        candidates.push(
            home.join(".local")
                .join("share")
                .join("kiroku")
                .join("chronicle.db"),
        );
        candidates.push(
            home.join(".local")
                .join("share")
                .join("kiroku")
                .join("kiroku.db"),
        );
    }
    for c in &candidates {
        if c.exists() {
            return c.clone();
        }
    }
    candidates
        .into_iter()
        .next()
        .unwrap_or_else(|| PathBuf::from("chronicle.db"))
}

pub fn current_rss_mb() -> f64 {
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            && let Ok(s) = String::from_utf8(out.stdout)
            && let Ok(kb) = s.trim().parse::<f64>()
        {
            return (kb / 1024.0 * 10.0).round() / 10.0;
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Ok(status) = std::fs::read_to_string("/proc/self/status") {
            for line in status.lines() {
                if let Some(rest) = line.strip_prefix("VmRSS:")
                    && let Some(kb_str) = rest.split_whitespace().next()
                    && let Ok(kb) = kb_str.parse::<f64>()
                {
                    return (kb / 1024.0 * 10.0).round() / 10.0;
                }
            }
        }
    }
    0.0
}

pub struct DesktopStore {
    path: PathBuf,
}

impl DesktopStore {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn db_path(&self) -> &Path {
        &self.path
    }

    pub fn data_dir(&self) -> &Path {
        self.path.parent().unwrap_or_else(|| Path::new("."))
    }

    pub fn probe_daemon_status(&self) -> (bool, Option<String>) {
        probe_daemon_live(self.data_dir())
    }

    pub fn resolve_kiroku_binary(&self) -> Option<PathBuf> {
        locate_kiroku_binary(self.data_dir())
    }

    pub fn open_default() -> Self {
        Self::new(resolve_db_path())
    }

    fn conn(&self) -> Result<Connection> {
        let conn = Connection::open_with_flags(
            &self.path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| {
            format!(
                "failed to open read-only SQLite DB at {}",
                self.path.display()
            )
        })?;
        let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
        register_raw_content_scalar(&conn)?;
        Ok(conn)
    }

    pub fn overview(&self) -> Result<OverviewStats> {
        let conn = self.conn()?;
        let episodes: i64 =
            conn.query_row("SELECT count(*) FROM episodes WHERE archived=0", [], |r| {
                r.get(0)
            })?;
        let chapters: i64 =
            conn.query_row("SELECT count(*) FROM chapters WHERE archived=0", [], |r| {
                r.get(0)
            })?;
        let facts_total: i64 = conn.query_row("SELECT count(*) FROM facts", [], |r| r.get(0))?;
        let facts_active: i64 = conn.query_row(
            "SELECT count(*) FROM facts WHERE valid_to IS NULL AND superseded_by IS NULL",
            [],
            |r| r.get(0),
        )?;
        let raw_turns: i64 = conn.query_row("SELECT count(*) FROM raw_index", [], |r| r.get(0))?;
        let causal_links: i64 =
            conn.query_row("SELECT count(*) FROM causal_links", [], |r| r.get(0))?;
        let core_sections: i64 =
            conn.query_row("SELECT count(*) FROM core_memory", [], |r| r.get(0))?;
        let chain_scopes: i64 =
            conn.query_row("SELECT count(*) FROM integrity_heads", [], |r| r.get(0))?;

        let (latest_chain_head, latest_chain_algo): (String, String) = conn
            .query_row(
                "SELECT substr(head_hash, 1, 10), algo FROM integrity_heads ORDER BY updated_at DESC, head_seq DESC LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or_else(|_| ("unsealed".into(), "sha256".into()));

        let latest_occurred_at: String = conn
            .query_row(
                "SELECT occurred_at FROM episodes WHERE archived=0 ORDER BY occurred_at DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .unwrap_or_default();

        let mut agent_names: HashMap<String, String> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT agent_id, display_name FROM agents") {
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)));
            if let Ok(iter) = rows {
                for (id, name) in iter.flatten() {
                    agent_names.insert(id, name);
                }
            }
        }

        let mut ch_counts: HashMap<String, i64> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT author_agent, count(*) FROM chapters WHERE archived=0 GROUP BY author_agent",
        ) {
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)));
            if let Ok(iter) = rows {
                for (a, c) in iter.flatten() {
                    ch_counts.insert(a, c);
                }
            }
        }

        let mut stmt = conn.prepare(
            "SELECT author_agent, count(*) FROM episodes WHERE archived=0 GROUP BY author_agent ORDER BY count(*) DESC",
        )?;
        let ep_total_f = (episodes.max(1)) as f64;
        let lineages: Vec<LineageCount> = stmt
            .query_map([], |r| {
                let agent_id: String = r.get(0)?;
                let count: i64 = r.get(1)?;
                let display_name = agent_names
                    .get(&agent_id)
                    .cloned()
                    .unwrap_or_else(|| agent_id.clone());
                let ch = *ch_counts.get(&agent_id).unwrap_or(&0);
                Ok(LineageCount {
                    agent_id,
                    display_name,
                    episodes: count,
                    chapters: ch,
                    pct: ((count as f64 / ep_total_f) * 1000.0).round() / 10.0,
                })
            })?
            .flatten()
            .collect();

        let db_size_mb = std::fs::metadata(&self.path)
            .map(|m| ((m.len() as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0)
            .unwrap_or(0.0);

        let has_rigor_schema = has_column(&conn, "episodes", "epistemic_status");
        let rigor_tagged_count: i64 = if has_rigor_schema {
            let ep_t: i64 = conn
                .query_row(
                    "SELECT count(*) FROM episodes WHERE archived=0 AND (epistemic_status IS NOT NULL OR investigation_status IS NOT NULL)",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let f_t: i64 = if has_column(&conn, "facts", "epistemic_status") {
                conn.query_row(
                    "SELECT count(*) FROM facts WHERE valid_to IS NULL AND superseded_by IS NULL AND (epistemic_status IS NOT NULL OR investigation_status IS NOT NULL)",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0)
            } else {
                0
            };
            ep_t + f_t
        } else {
            0
        };
        let rigor_open_cues: i64 = if has_table(&conn, "rigor_cues") {
            conn.query_row(
                "SELECT count(*) FROM rigor_cues WHERE status = 'open'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0)
        } else {
            0
        };

        let mut categories: BTreeSet<String> =
            STOCK_CATEGORIES.iter().map(|c| c.to_string()).collect();
        let mut stmt =
            conn.prepare("SELECT DISTINCT trim(category) FROM episodes WHERE archived = 0")?;
        for c in stmt.query_map([], |r| r.get::<_, String>(0))?.flatten() {
            if !c.is_empty() {
                categories.insert(c);
            }
        }
        let mut projects: BTreeSet<String> = BTreeSet::new();
        let mut stmt =
            conn.prepare("SELECT DISTINCT projects_json FROM episodes WHERE archived = 0")?;
        for raw in stmt.query_map([], |r| r.get::<_, String>(0))?.flatten() {
            for p in serde_json::from_str::<Vec<String>>(&raw).unwrap_or_default() {
                let p = p.trim();
                if !p.is_empty() {
                    projects.insert(p.to_string());
                }
            }
        }

        Ok(OverviewStats {
            db_path: self.path.display().to_string(),
            db_size_mb,
            episodes,
            chapters,
            facts_active,
            facts_total,
            raw_turns,
            causal_links,
            core_sections,
            chain_scopes,
            latest_chain_head,
            latest_chain_algo,
            latest_occurred_at,
            lineages,
            rss_mb: current_rss_mb(),
            has_rigor_schema,
            rigor_tagged_count,
            rigor_open_cues,
            known_categories: categories.into_iter().collect(),
            known_projects: projects.into_iter().collect(),
        })
    }

    pub fn get_index_progress(&self) -> Result<IndexProgressSnapshot> {
        let data_dir = self.data_dir();
        let embed_lock_active = is_embed_lock_active(data_dir);
        let (backend, raw_model, expected_dims) = read_embedder_progress_config(data_dir);
        let embeddings_enabled = !matches!(
            backend.trim().to_ascii_lowercase().as_str(),
            "none" | "disabled" | "off" | "fts"
        );
        let model = resolve_canonical_embedder_model(&raw_model);

        let conn = self.conn()?;
        let has_embeddings = has_table(&conn, "embeddings");
        let has_chunk_ix = has_embeddings && has_column(&conn, "embeddings", "chunk_ix");

        let scope_defs = [
            ("episodes", "EPISODES", "episodes"),
            ("chapters", "CHAPTERS", "chapters"),
            ("facts", "FACTS", "facts"),
            ("raw_index", "RAW", "raw_index"),
        ];

        let mut scopes = Vec::with_capacity(scope_defs.len());
        let mut total_items: i64 = 0;
        let mut embedded_items: i64 = 0;

        for (scope, label, tbl) in scope_defs {
            if !has_table(&conn, tbl) {
                scopes.push(IndexScopeProgress {
                    scope: scope.into(),
                    label: label.into(),
                    embedded: 0,
                    total: 0,
                });
                continue;
            }
            let total: i64 = conn
                .query_row(&format!("SELECT COUNT(*) FROM {tbl}"), [], |r| r.get(0))
                .unwrap_or(0)
                .max(0);

            let embedded: i64 = if !embeddings_enabled || !has_embeddings || total == 0 {
                0
            } else if has_chunk_ix {
                let sql = format!(
                    "SELECT COUNT(*) FROM {tbl} t \
                     INNER JOIN embeddings e \
                       ON e.item_type = ?1 AND e.item_id = t.id AND e.chunk_ix = 0 \
                     WHERE e.model = ?2 AND (?3 = 0 OR e.dims = ?3)"
                );
                conn.query_row(&sql, params![scope, model, expected_dims], |r| r.get(0))
                    .unwrap_or(0)
                    .clamp(0, total)
            } else {
                let sql = format!(
                    "SELECT COUNT(DISTINCT e.item_id) FROM {tbl} t \
                     INNER JOIN embeddings e \
                       ON e.item_type = ?1 AND e.item_id = t.id \
                     WHERE e.model = ?2 AND (?3 = 0 OR e.dims = ?3)"
                );
                conn.query_row(&sql, params![scope, model, expected_dims], |r| r.get(0))
                    .unwrap_or(0)
                    .clamp(0, total)
            };

            total_items += total;
            embedded_items += embedded;
            scopes.push(IndexScopeProgress {
                scope: scope.into(),
                label: label.into(),
                embedded,
                total,
            });
        }

        let missing_items = if embeddings_enabled {
            (total_items - embedded_items).max(0)
        } else {
            0
        };
        let percent = if !embeddings_enabled || total_items == 0 {
            100.0
        } else {
            ((embedded_items as f64) * 100.0 / (total_items as f64)).clamp(0.0, 100.0)
        };
        let active = embed_lock_active || (embeddings_enabled && missing_items > 0);

        Ok(IndexProgressSnapshot {
            embeddings_enabled,
            backend,
            model,
            embed_lock_active,
            total_items,
            embedded_items,
            missing_items,
            percent,
            active,
            scopes,
        })
    }

    pub fn list_episodes(
        &self,
        query: Option<&str>,
        author: Option<&str>,
        category: Option<&str>,
        epistemic_status: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<EpisodeRow>> {
        let conn = self.conn()?;
        let q = query.map(str::trim).filter(|s| !s.is_empty());
        let author = author
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all");
        let category = category
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all");
        let ep_status = epistemic_status
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all");
        let lim = limit.clamp(1, 250) as i64;
        let off = offset as i64;

        let link_counts = self.load_link_counts(&conn);
        let has_rigor = has_column(&conn, "episodes", "epistemic_status");
        if ep_status.is_some() && !has_rigor {
            return Ok(Vec::new());
        }
        let rigor_cols = if has_rigor {
            "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };
        let status_clause = if has_rigor {
            "AND (?3 IS NULL OR epistemic_status = ?3 OR investigation_status = ?3)"
        } else {
            ""
        };

        let mut args = SqlArgs::default();
        args.bind(author.map(str::to_string));
        args.bind(category.map(str::to_string));
        args.bind(ep_status.map(str::to_string));
        args.bind(lim);
        args.bind(off);
        // Same predicate as `spotlight_search`, so the feed and Spotlight never disagree.
        let (match_clause, rank) = match q.and_then(SearchQuery::parse) {
            Some(sq) => (
                format!("AND {}", EPISODE_SOURCE.match_sql(&sq, &mut args)),
                format!("{} DESC,", EPISODE_SOURCE.rank_sql(&sq, &mut args)),
            ),
            None => (String::new(), String::new()),
        };
        let sql = format!(
            "SELECT id, occurred_at, local_date, title, narrative,
                    author_agent, category, significance, mood, pinned,
                    tags_json, people_json, projects_json,
                    {rigor_cols}
             FROM episodes
             WHERE archived = 0
               AND (?1 IS NULL OR author_agent = ?1)
               AND (?2 IS NULL OR category = ?2)
               {status_clause}
               {match_clause}
             ORDER BY {rank} occurred_at DESC, id
             LIMIT ?4 OFFSET ?5"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(args.0), |r| {
                parse_episode_row(r, &link_counts)
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    pub fn list_chapters(
        &self,
        author: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ChapterDetail>> {
        let conn = self.conn()?;
        if !has_table(&conn, "chapters") {
            return Ok(Vec::new());
        }
        let author = author
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "all");
        let lim = limit.clamp(1, 250) as i64;
        let off = offset as i64;
        let mut stmt = conn.prepare(
            "SELECT id, title, summary, author_agent, level, start_date, end_date,
                    tags_json, created_at
             FROM chapters
             WHERE (?1 IS NULL OR author_agent = ?1)
             ORDER BY end_date DESC, start_date DESC, created_at DESC, id
             LIMIT ?2 OFFSET ?3",
        )?;
        let rows = stmt
            .query_map(params![author, lim, off], |r| {
                let tags_json: String = r.get(7)?;
                Ok(ChapterDetail {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    summary: r.get(2)?,
                    author_agent: r.get(3)?,
                    level: r.get(4)?,
                    start_date: r.get(5)?,
                    end_date: r.get(6)?,
                    tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                    created_at: r.get(8)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows)
    }

    /// Search episodes, chapters, facts, core memory, and raw turns with one literal,
    /// case-insensitive predicate: every whitespace token must occur somewhere in the row.
    pub fn spotlight_search(
        &self,
        query: &str,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<SpotlightResponse> {
        let kind = kind
            .map(str::trim)
            .filter(|k| SEARCH_SOURCES.iter().any(|s| s.kind == *k));
        let mut counts: HashMap<String, usize> = SEARCH_SOURCES
            .iter()
            .map(|s| (s.kind.to_string(), 0))
            .collect();
        let Some(sq) = SearchQuery::parse(query) else {
            return Ok(SpotlightResponse {
                query: query.trim().to_string(),
                total: 0,
                counts,
                hits: Vec::new(),
            });
        };

        let conn = self.conn()?;
        // One read snapshot, so counts and hits agree while the daemon is writing.
        let tx = conn.unchecked_transaction()?;
        let mut found: Vec<SearchCandidate> = Vec::new();
        for src in SEARCH_SOURCES {
            let wanted = kind.is_none_or(|k| k == src.kind);
            let ids = src.matching_rowids(&tx, &sq)?;
            counts.insert(src.kind.to_string(), ids.len());
            if wanted {
                src.load_candidates(&tx, &sq, &ids, &mut found)?;
            }
        }

        found.sort_by(|a, b| {
            b.hit
                .score
                .cmp(&a.hit.score)
                .then_with(|| b.hit.occurred_at.cmp(&a.hit.occurred_at))
                .then_with(|| a.hit.kind.cmp(&b.hit.kind))
                .then_with(|| a.hit.id.cmp(&b.hit.id))
        });
        found.truncate(limit.clamp(1, 150));

        Ok(SpotlightResponse {
            query: query.trim().to_string(),
            total: counts.values().sum(),
            counts,
            hits: found.into_iter().map(|c| c.into_hit(&sq)).collect(),
        })
    }

    pub fn chapter_detail(&self, id: &str) -> Result<ChapterDetail> {
        let conn = self.conn()?;
        conn.query_row(
            "SELECT id, title, summary, author_agent, level, start_date, end_date,
                    tags_json, created_at
             FROM chapters WHERE id = ?1",
            params![id],
            |r| {
                let tags_json: String = r.get(7)?;
                Ok(ChapterDetail {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    summary: r.get(2)?,
                    author_agent: r.get(3)?,
                    level: r.get(4)?,
                    start_date: r.get(5)?,
                    end_date: r.get(6)?,
                    tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                    created_at: r.get(8)?,
                })
            },
        )
        .with_context(|| format!("chapter not found: {id}"))
    }

    pub fn top_hubs(&self, limit: usize) -> Result<Vec<HubNode>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "WITH deg AS (
                SELECT src_id AS nid FROM causal_links
                UNION ALL
                SELECT target_id AS nid FROM causal_links
             ),
             counts AS (
                SELECT nid, count(*) AS c FROM deg GROUP BY nid
             )
             SELECT c.nid,
                    COALESCE(e.title, ch.title, c.nid) AS title,
                    COALESCE(e.author_agent, ch.author_agent, 'group') AS author,
                    COALESCE(e.local_date, ch.end_date, '') AS dt,
                    c.c
             FROM counts c
             LEFT JOIN episodes e ON e.id = c.nid
             LEFT JOIN chapters ch ON ch.id = c.nid
             ORDER BY c.c DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![limit as i64], |r| {
                Ok(HubNode {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    author_agent: r.get(2)?,
                    date: r.get(3)?,
                    degree: r.get(4)?,
                })
            })?
            .flatten()
            .collect();
        Ok(rows)
    }

    pub fn causal_graph(&self, center_id: Option<&str>) -> Result<CausalGraph> {
        let conn = self.conn()?;
        let start_id = match center_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => id.to_string(),
            None => self
                .top_hubs(1)?
                .into_iter()
                .next()
                .map(|h| h.id)
                .unwrap_or_default(),
        };

        if start_id.is_empty() {
            return Ok(CausalGraph {
                center_id: String::new(),
                nodes: Vec::new(),
                edges: Vec::new(),
                has_rigor_data: false,
            });
        }

        // Load all causal edges (only ~302 rows, instant in RAM)
        let mut stmt = conn.prepare("SELECT src_id, target_id, rel_type FROM causal_links")?;
        let all_edges: Vec<CausalEdge> = stmt
            .query_map([], |r| {
                Ok(CausalEdge {
                    src_id: r.get(0)?,
                    target_id: r.get(1)?,
                    rel_type: r.get(2)?,
                })
            })?
            .flatten()
            .collect();

        // 2-hop BFS
        let mut hops: HashMap<String, u8> = HashMap::new();
        let mut q: VecDeque<(String, u8)> = VecDeque::new();
        hops.insert(start_id.clone(), 0);
        q.push_back((start_id.clone(), 0));

        let mut kept_edges: Vec<CausalEdge> = Vec::new();
        let mut seen_edges: HashSet<(String, String, String)> = HashSet::new();

        while let Some((curr, dist)) = q.pop_front() {
            if dist >= 2 {
                continue;
            }
            for e in &all_edges {
                let neighbor = if e.src_id == curr {
                    Some(e.target_id.clone())
                } else if e.target_id == curr {
                    Some(e.src_id.clone())
                } else {
                    None
                };
                if let Some(nb) = neighbor {
                    let key = (e.src_id.clone(), e.target_id.clone(), e.rel_type.clone());
                    if seen_edges.insert(key) {
                        kept_edges.push(e.clone());
                    }
                    if !hops.contains_key(&nb) && hops.len() < 26 {
                        hops.insert(nb.clone(), dist + 1);
                        q.push_back((nb, dist + 1));
                    }
                }
            }
        }

        // Filter edges to kept nodes
        kept_edges.retain(|e| hops.contains_key(&e.src_id) && hops.contains_key(&e.target_id));

        let has_rigor = has_column(&conn, "episodes", "epistemic_status");
        let mut nodes: Vec<GraphNode> = Vec::with_capacity(hops.len());
        for (nid, hop) in hops {
            nodes.push(self.lookup_node(&conn, &nid, hop, has_rigor));
        }
        nodes.sort_by(|a, b| a.hop.cmp(&b.hop).then_with(|| a.id.cmp(&b.id)));
        let has_rigor_data = graph_has_rigor_data(&nodes, &kept_edges);

        Ok(CausalGraph {
            center_id: start_id,
            nodes,
            edges: kept_edges,
            has_rigor_data,
        })
    }

    /// Return EVERY active episode and chapter plus ALL causal_links for the full 3D constellation view!
    pub fn full_constellation(&self) -> Result<CausalGraph> {
        let conn = self.conn()?;
        let has_rigor = has_column(&conn, "episodes", "epistemic_status");
        let mut stmt = conn.prepare("SELECT src_id, target_id, rel_type FROM causal_links")?;
        let all_edges: Vec<CausalEdge> = stmt
            .query_map([], |r| {
                Ok(CausalEdge {
                    src_id: r.get(0)?,
                    target_id: r.get(1)?,
                    rel_type: r.get(2)?,
                })
            })?
            .flatten()
            .collect();

        let mut degree: HashMap<String, u32> = HashMap::new();
        for e in &all_edges {
            *degree.entry(e.src_id.clone()).or_insert(0) += 1;
            *degree.entry(e.target_id.clone()).or_insert(0) += 1;
        }

        let mut nodes: Vec<GraphNode> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        // Load all active chapters (hop = 0 if hub else 1)
        let mut ch_stmt = conn.prepare(
            "SELECT id, title, author_agent, end_date, level, summary
             FROM chapters WHERE archived = 0 ORDER BY end_date ASC",
        )?;
        let ch_rows = ch_stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let summary: String = r.get(5)?;
            let deg = *degree.get(&id).unwrap_or(&0);
            Ok(GraphNode {
                id,
                kind: "chapter".to_string(),
                title: r.get(1)?,
                author_agent: r.get(2)?,
                date: r.get(3)?,
                category: r.get(4)?,
                hop: if deg >= 4 { 0 } else { 1 },
                snippet: truncate_chars(&summary, 180),
                epistemic_status: None,
                investigation_status: None,
                evidence_basis: None,
                evidence_ref: None,
                rival_refutation: None,
                reconsider_if: None,
            })
        })?;
        for n in ch_rows.flatten() {
            seen.insert(n.id.clone());
            nodes.push(n);
        }

        // Load all active episodes (hop encodes tier: 0 = hub >=4 links, 1 = linked >=1, 2 = standalone)
        let ep_rigor_cols = if has_rigor {
            "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };
        let ep_sql = format!(
            "SELECT id, title, author_agent, local_date, category, narrative, pinned,
                    {ep_rigor_cols}
             FROM episodes WHERE archived = 0 ORDER BY occurred_at ASC"
        );
        let mut ep_stmt = conn.prepare(&ep_sql)?;
        let ep_rows = ep_stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let nar: String = r.get(5)?;
            let pinned: i64 = r.get(6)?;
            let deg = *degree.get(&id).unwrap_or(&0);
            let tier = if deg >= 4 || pinned != 0 {
                0
            } else if deg >= 1 {
                1
            } else {
                2
            };
            Ok(GraphNode {
                id,
                kind: "episode".to_string(),
                title: r.get(1)?,
                author_agent: r.get(2)?,
                date: r.get(3)?,
                category: r.get(4)?,
                hop: tier,
                snippet: truncate_chars(&nar, 180),
                epistemic_status: r.get(7)?,
                investigation_status: r.get(8)?,
                evidence_basis: r.get(9)?,
                evidence_ref: r.get(10)?,
                rival_refutation: r.get(11)?,
                reconsider_if: r.get(12)?,
            })
        })?;
        for n in ep_rows.flatten() {
            seen.insert(n.id.clone());
            nodes.push(n);
        }

        let kept_edges: Vec<CausalEdge> = all_edges
            .into_iter()
            .filter(|e| seen.contains(&e.src_id) && seen.contains(&e.target_id))
            .collect();

        let center_id = degree
            .into_iter()
            .filter(|(id, _)| seen.contains(id))
            .max_by_key(|(_, d)| *d)
            .map(|(id, _)| id)
            .unwrap_or_default();
        let has_rigor_data = graph_has_rigor_data(&nodes, &kept_edges);

        Ok(CausalGraph {
            center_id,
            nodes,
            edges: kept_edges,
            has_rigor_data,
        })
    }

    pub fn list_core_sections(&self) -> Result<Vec<CoreSectionRow>> {
        let conn = self.conn()?;
        let mut stmt = conn.prepare(
            "SELECT scope, section, content, version, updated_at
             FROM core_memory
             ORDER BY CASE scope WHEN 'group' THEN 0 WHEN 'user' THEN 1 ELSE 2 END, scope, section",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(CoreSectionRow {
                    scope: r.get(0)?,
                    section: r.get(1)?,
                    content: r.get(2)?,
                    version: r.get(3)?,
                    updated_at: r.get(4)?,
                })
            })?
            .flatten()
            .collect();
        Ok(rows)
    }

    pub fn list_facts(
        &self,
        include_retired: bool,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<FactRow>> {
        let conn = self.conn()?;
        let lim = limit.clamp(1, 500) as i64;
        let off = offset as i64;
        let has_rigor = has_column(&conn, "facts", "epistemic_status");
        let rigor_cols = if has_rigor {
            "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };
        let sql = if include_retired {
            format!(
                "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                        valid_from, valid_to, superseded_by, source_episode_id, notes,
                        {rigor_cols}
                 FROM facts
                 ORDER BY (valid_to IS NOT NULL OR superseded_by IS NOT NULL) ASC, recorded_at DESC, id
                 LIMIT ?1 OFFSET ?2"
            )
        } else {
            format!(
                "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                        valid_from, valid_to, superseded_by, source_episode_id, notes,
                        {rigor_cols}
                 FROM facts
                 WHERE valid_to IS NULL AND superseded_by IS NULL
                 ORDER BY recorded_at DESC, id
                 LIMIT ?1 OFFSET ?2"
            )
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![lim, off], |r| {
                let valid_to: Option<String> = r.get(8)?;
                let superseded_by: Option<String> = r.get(9)?;
                let is_active = valid_to.is_none() && superseded_by.is_none();
                Ok(FactRow {
                    id: r.get(0)?,
                    subject: r.get(1)?,
                    predicate: r.get(2)?,
                    object: r.get(3)?,
                    scope: r.get(4)?,
                    author_agent: r.get(5)?,
                    confidence: r.get(6)?,
                    valid_from: r.get(7)?,
                    valid_to,
                    superseded_by,
                    source_episode_id: r.get(10)?,
                    notes: r.get(11)?,
                    is_active,
                    epistemic_status: r.get(12)?,
                    investigation_status: r.get(13)?,
                    evidence_basis: r.get(14)?,
                    evidence_ref: r.get(15)?,
                    rival_refutation: r.get(16)?,
                    reconsider_if: r.get(17)?,
                })
            })?
            .flatten()
            .collect();
        Ok(rows)
    }

    pub fn item_evidence_details(
        &self,
        item_type: &str,
        item_id: &str,
    ) -> Result<ItemEvidenceDetails> {
        let conn = self.conn()?;
        let mut edges: Vec<EvidenceEdgeRow> = Vec::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT rel_type, target_id FROM causal_links
             WHERE src_id = ?1
             ORDER BY created_at DESC",
        ) && let Ok(rows) = stmt.query_map(params![item_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (rel_type, target_id) in rows.flatten() {
                let (peer_kind, peer_title) = lookup_item_label(&conn, &target_id);
                edges.push(EvidenceEdgeRow {
                    rel_type,
                    peer_id: target_id,
                    peer_title,
                    peer_kind,
                    direction: "outgoing".to_string(),
                });
            }
        }
        if let Ok(mut stmt) = conn.prepare(
            "SELECT rel_type, src_id FROM causal_links
             WHERE target_id = ?1
             ORDER BY created_at DESC",
        ) && let Ok(rows) = stmt.query_map(params![item_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        }) {
            for (rel_type, src_id) in rows.flatten() {
                let (peer_kind, peer_title) = lookup_item_label(&conn, &src_id);
                edges.push(EvidenceEdgeRow {
                    rel_type,
                    peer_id: src_id,
                    peer_title,
                    peer_kind,
                    direction: "incoming".to_string(),
                });
            }
        }

        let mut transitions: Vec<EpistemicTransitionRow> = Vec::new();
        if has_table(&conn, "epistemic_transitions")
            && let Ok(mut stmt) = conn.prepare(
                "SELECT id, scope, item_type, item_id, actor_agent,
                        from_epistemic_status, to_epistemic_status,
                        from_investigation_status, to_investigation_status,
                        evidence_ref, rival_refutation, reconsider_if,
                        reason, transitioned_at
                 FROM epistemic_transitions
                 WHERE item_type = ?1 AND item_id = ?2
                 ORDER BY id ASC",
            )
            && let Ok(rows) = stmt.query_map(params![item_type, item_id], |r| {
                Ok(EpistemicTransitionRow {
                    id: r.get(0)?,
                    scope: r.get(1)?,
                    item_type: r.get(2)?,
                    item_id: r.get(3)?,
                    actor_agent: r.get(4)?,
                    from_epistemic_status: r.get(5)?,
                    to_epistemic_status: r.get(6)?,
                    from_investigation_status: r.get(7)?,
                    to_investigation_status: r.get(8)?,
                    evidence_ref: r.get(9)?,
                    rival_refutation: r.get(10)?,
                    reconsider_if: r.get(11)?,
                    reason: r.get(12)?,
                    transitioned_at: r.get(13)?,
                })
            })
        {
            transitions.extend(rows.flatten());
        }

        Ok(ItemEvidenceDetails { edges, transitions })
    }

    pub fn rigor_snapshot(&self) -> Result<RigorSnapshot> {
        let conn = self.conn()?;
        let cfg = self.read_config_redacted()?;
        let has_schema = has_column(&conn, "episodes", "epistemic_status");
        if !has_schema {
            return Ok(RigorSnapshot {
                has_schema: false,
                mode: cfg.rigor_mode,
                tagged_episodes: 0,
                tagged_facts: 0,
                evidence_links: 0,
                transitions_count: 0,
                open_cues_count: 0,
                eureka_open: 0,
                drift_open: 0,
                cues: Vec::new(),
                entropy: TagEntropySummary {
                    total_tagged: 0,
                    confirmed: 0,
                    inferred: 0,
                    speculation: 0,
                    refuted: 0,
                    parked: 0,
                    reopened: 0,
                    closed: 0,
                    normalized_entropy: 0.0,
                    dominant_tag: None,
                    dominant_share: 0.0,
                    collapsed: false,
                },
            });
        }

        let tagged_episodes: i64 = conn
            .query_row(
                "SELECT count(*) FROM episodes WHERE archived=0 AND (epistemic_status IS NOT NULL OR investigation_status IS NOT NULL)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let tagged_facts: i64 = if has_column(&conn, "facts", "epistemic_status") {
            conn.query_row(
                "SELECT count(*) FROM facts WHERE valid_to IS NULL AND superseded_by IS NULL AND (epistemic_status IS NOT NULL OR investigation_status IS NOT NULL)",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0)
        } else {
            0
        };
        let evidence_links: i64 = conn
            .query_row(
                "SELECT count(*) FROM causal_links WHERE rel_type IN ('derived_from','independently_reproduced','contradicts','supersedes')",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let transitions_count: i64 = if has_table(&conn, "epistemic_transitions") {
            conn.query_row("SELECT count(*) FROM epistemic_transitions", [], |r| {
                r.get(0)
            })
            .unwrap_or(0)
        } else {
            0
        };

        let mut confirmed = 0i64;
        let mut inferred = 0i64;
        let mut speculation = 0i64;
        let mut refuted = 0i64;
        let mut parked = 0i64;
        let mut reopened = 0i64;
        let mut closed = 0i64;
        let mut confirmed_with_evidence = 0i64;

        let rigor_ep_in_scope = |category: &str, projects_json: &str| -> bool {
            let cat = category.trim().to_ascii_lowercase();
            if !cfg
                .rigor_categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&cat))
            {
                return false;
            }
            if cfg.rigor_projects.is_empty() {
                return true;
            }
            let projs: Vec<String> = serde_json::from_str(projects_json).unwrap_or_default();
            projs.iter().any(|p| {
                let pt = p.trim();
                !pt.is_empty()
                    && cfg
                        .rigor_projects
                        .iter()
                        .any(|rp| rp.eq_ignore_ascii_case(pt))
            })
        };
        let rigor_fact_in_scope = |scope: &str, subject: &str, predicate: &str| -> bool {
            if cfg.rigor_fact_scope.eq_ignore_ascii_case("off") {
                return false;
            }
            if !scope.trim().eq_ignore_ascii_case("group") {
                return false;
            }
            let subj = subject.trim();
            if subj.is_empty() || predicate.trim().eq_ignore_ascii_case("preference") {
                return false;
            }
            if cfg.rigor_fact_scope.eq_ignore_ascii_case("projects_only")
                || !cfg.rigor_projects.is_empty()
            {
                return cfg
                    .rigor_projects
                    .iter()
                    .any(|rp| rp.eq_ignore_ascii_case(subj));
            }
            true
        };

        const ENTROPY_WINDOW_PER_KIND: usize = 100;

        if let Ok(mut stmt) = conn.prepare(
            "SELECT category, projects_json, epistemic_status, investigation_status, evidence_ref
             FROM episodes
             WHERE archived=0 AND (epistemic_status IS NOT NULL OR investigation_status IS NOT NULL)
             ORDER BY occurred_at DESC, id DESC",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        }) {
            let mut ep_entropy_seen = 0usize;
            for (cat, projs_json, es, is, ev_ref) in rows.flatten() {
                match is.as_deref() {
                    Some("parked") => parked += 1,
                    Some("reopened") => reopened += 1,
                    Some("closed") => closed += 1,
                    _ => {}
                }
                if ep_entropy_seen < ENTROPY_WINDOW_PER_KIND
                    && rigor_ep_in_scope(&cat, &projs_json)
                    && let Some(st) = es.as_deref()
                {
                    match st {
                        "confirmed" => {
                            confirmed += 1;
                            if ev_ref.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                                confirmed_with_evidence += 1;
                            }
                            ep_entropy_seen += 1;
                        }
                        "inferred" => {
                            inferred += 1;
                            ep_entropy_seen += 1;
                        }
                        "speculation" => {
                            speculation += 1;
                            ep_entropy_seen += 1;
                        }
                        "refuted" => {
                            refuted += 1;
                            ep_entropy_seen += 1;
                        }
                        _ => {}
                    }
                }
            }
        }
        if has_column(&conn, "facts", "epistemic_status")
            && let Ok(mut stmt) = conn.prepare(
                "SELECT scope, subject, predicate, epistemic_status, investigation_status, evidence_ref
                 FROM facts
                 WHERE valid_to IS NULL AND superseded_by IS NULL
                   AND (epistemic_status IS NOT NULL OR investigation_status IS NOT NULL)
                 ORDER BY recorded_at DESC, id DESC",
            )
            && let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })
        {
            let mut fact_entropy_seen = 0usize;
            for (scope, subj, pred, es, is, ev_ref) in rows.flatten() {
                match is.as_deref() {
                    Some("parked") => parked += 1,
                    Some("reopened") => reopened += 1,
                    Some("closed") => closed += 1,
                    _ => {}
                }
                if fact_entropy_seen < ENTROPY_WINDOW_PER_KIND
                    && rigor_fact_in_scope(&scope, &subj, &pred)
                    && let Some(st) = es.as_deref()
                {
                    match st {
                        "confirmed" => {
                            confirmed += 1;
                            if ev_ref.as_deref().is_some_and(|s| !s.trim().is_empty()) {
                                confirmed_with_evidence += 1;
                            }
                            fact_entropy_seen += 1;
                        }
                        "inferred" => {
                            inferred += 1;
                            fact_entropy_seen += 1;
                        }
                        "speculation" => {
                            speculation += 1;
                            fact_entropy_seen += 1;
                        }
                        "refuted" => {
                            refuted += 1;
                            fact_entropy_seen += 1;
                        }
                        _ => {}
                    }
                }
            }
        }

        let counts = [
            ("confirmed", confirmed),
            ("inferred", inferred),
            ("speculation", speculation),
            ("refuted", refuted),
        ];
        let total_tagged = confirmed + inferred + speculation + refuted;
        let (normalized_entropy, dominant_tag, dominant_share, dominant_count) = if total_tagged > 0
        {
            let tf = total_tagged as f64;
            let mut h = 0.0f64;
            let mut dom_tag: Option<String> = None;
            let mut dom_cnt = 0i64;
            for (name, c) in counts {
                if c > 0 {
                    let p = c as f64 / tf;
                    h -= p * p.ln();
                    if c > dom_cnt {
                        dom_cnt = c;
                        dom_tag = Some(name.to_string());
                    }
                }
            }
            let norm = ((h / (4.0f64).ln()) * 10_000.0).round() / 10_000.0;
            let share = ((dom_cnt as f64 / tf) * 10_000.0).round() / 10_000.0;
            (norm, dom_tag, share, dom_cnt)
        } else {
            (0.0, None, 0.0, 0)
        };
        let evidenced_confirmed_ratio =
            if dominant_tag.as_deref() == Some("confirmed") && dominant_count > 0 {
                (confirmed_with_evidence as f64) / (dominant_count as f64)
            } else {
                0.0
            };
        let well_evidenced_confirmed =
            dominant_tag.as_deref() == Some("confirmed") && evidenced_confirmed_ratio >= 0.80;
        let collapsed = total_tagged >= cfg.rigor_entropy_min_samples
            && !well_evidenced_confirmed
            && (dominant_share >= cfg.rigor_entropy_max_dominant_share
                || normalized_entropy < cfg.rigor_entropy_min_normalized);

        let mut cues: Vec<RigorCueRow> = Vec::new();
        let mut open_cues_count = 0i64;
        let mut eureka_open = 0i64;
        let mut drift_open = 0i64;
        if has_table(&conn, "rigor_cues")
            && let Ok(mut stmt) = conn.prepare(
                "SELECT id, agent_id, cue_kind, item_type, item_id, trigger_item_id,
                        summary, status, created_at, resolved_at, resolved_by, resolution_note
                 FROM rigor_cues
                 ORDER BY CASE status WHEN 'open' THEN 0 ELSE 1 END, created_at DESC
                 LIMIT 40",
            )
            && let Ok(rows) = stmt.query_map([], |r| {
                Ok(RigorCueRow {
                    id: r.get(0)?,
                    agent_id: r.get(1)?,
                    cue_kind: r.get(2)?,
                    item_type: r.get(3)?,
                    item_id: r.get(4)?,
                    trigger_item_id: r.get(5)?,
                    summary: r.get(6)?,
                    status: r.get(7)?,
                    created_at: r.get(8)?,
                    resolved_at: r.get(9)?,
                    resolved_by: r.get(10)?,
                    resolution_note: r.get(11)?,
                })
            })
        {
            for c in rows.flatten() {
                if c.status == "open" {
                    open_cues_count += 1;
                    if c.cue_kind == "morning_eureka" {
                        eureka_open += 1;
                    } else if c.cue_kind == "drift_review" {
                        drift_open += 1;
                    }
                }
                cues.push(c);
            }
        }

        Ok(RigorSnapshot {
            has_schema: true,
            mode: cfg.rigor_mode,
            tagged_episodes,
            tagged_facts,
            evidence_links,
            transitions_count,
            open_cues_count,
            eureka_open,
            drift_open,
            cues,
            entropy: TagEntropySummary {
                total_tagged,
                confirmed,
                inferred,
                speculation,
                refuted,
                parked,
                reopened,
                closed,
                normalized_entropy,
                dominant_tag,
                dominant_share,
                collapsed,
            },
        })
    }

    pub fn ops_snapshot(&self) -> Result<OpsSnapshot> {
        let conn = self.conn()?;
        let pending_by_agent = compute_pending_by_agent(&conn);
        let mut stmt = conn.prepare(
            "SELECT scope, head_seq, head_hash, algo, updated_at
             FROM integrity_heads
             ORDER BY head_seq DESC",
        )?;
        let integrity_heads: Vec<IntegrityHeadRow> = stmt
            .query_map([], |r| {
                let scope: String = r.get(0)?;
                let key = scope.trim().to_ascii_lowercase();
                let is_sys = matches!(key.as_str(), "raw_index" | "group" | "user");
                let (pending_sessions, unconsolidated_episodes) = if is_sys {
                    (0, 0)
                } else {
                    pending_by_agent.get(&key).copied().unwrap_or((0, 0))
                };
                Ok(IntegrityHeadRow {
                    scope,
                    head_seq: r.get(1)?,
                    head_hash: r.get(2)?,
                    algo: r.get(3)?,
                    updated_at: r.get(4)?,
                    pending_sessions,
                    unconsolidated_episodes,
                })
            })?
            .flatten()
            .collect();

        let schema_version: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version), 1) FROM schema_migrations",
                [],
                |r| r.get(0),
            )
            .unwrap_or(1);

        let home = user_home_dir().unwrap_or_default();
        let agy_cfg = {
            let primary = home.join(".gemini").join("config").join("mcp_config.json");
            let fallback = home
                .join(".gemini")
                .join("antigravity")
                .join("mcp_config.json");
            if primary.exists() || !fallback.exists() {
                primary
            } else {
                fallback
            }
        };
        let opencode_cfg = {
            let primary = home.join(".config").join("opencode").join("opencode.jsonc");
            let fallback = home.join(".config").join("opencode").join("opencode.json");
            if primary.exists() || !fallback.exists() {
                primary
            } else {
                fallback
            }
        };
        let t3_userdata = {
            let cfg_opt = self
                .read_config_redacted()
                .ok()
                .and_then(|c| c.paths_t3_userdata_dir);
            if let Some(raw) = cfg_opt {
                expand_tilde_path(&raw, Some(&home))
            } else {
                home.join(".t3").join("userdata")
            }
        };
        let t3_agy_dir = t3_userdata.join("providers").join("antigravity");
        let agy_standalone_dir = home.join(".gemini").join("antigravity");
        let agy_detected = !home.as_os_str().is_empty()
            && (agy_standalone_dir.exists() || agy_cfg.exists() || t3_agy_dir.exists());

        let harness_defs: [(&str, &str, bool, PathBuf, &str); 8] = [
            (
                "Claude Code",
                "claude",
                !home.as_os_str().is_empty()
                    && (home.join(".claude").exists() || home.join(".claude.json").exists()),
                home.join(".claude.json"),
                "kiroku install-mcp --harness claude --agent-id opus --apply",
            ),
            (
                "Antigravity",
                "antigravity",
                agy_detected,
                agy_cfg,
                "kiroku install-mcp --harness antigravity --agent-id neon --apply",
            ),
            (
                "Codex CLI",
                "codex",
                !home.as_os_str().is_empty()
                    && (home.join(".codex").exists()
                        || home.join(".codex").join("config.toml").exists()),
                home.join(".codex").join("config.toml"),
                "kiroku install-mcp --harness codex --agent-id astra",
            ),
            (
                "Cursor IDE",
                "cursor",
                !home.as_os_str().is_empty()
                    && (home.join(".cursor").exists()
                        || home.join(".cursor").join("mcp.json").exists()),
                home.join(".cursor").join("mcp.json"),
                "kiroku install-mcp --harness cursor --agent-id default --apply",
            ),
            (
                "OpenCode",
                "opencode",
                !home.as_os_str().is_empty()
                    && (home.join(".config").join("opencode").exists() || opencode_cfg.exists()),
                opencode_cfg,
                "kiroku install-mcp --harness opencode --agent-id default",
            ),
            (
                "Hermes Agent",
                "hermes",
                !home.as_os_str().is_empty()
                    && (home.join(".hermes").exists()
                        || home.join(".hermes").join("config.yaml").exists()),
                home.join(".hermes").join("config.yaml"),
                "kiroku install-hermes-plugin --all-profiles --apply",
            ),
            (
                "Grok CLI",
                "grok",
                !home.as_os_str().is_empty()
                    && (home.join(".grok").exists()
                        || home.join(".grok").join("config.toml").exists()),
                home.join(".grok").join("config.toml"),
                "kiroku install-mcp --harness grok --agent-id grok",
            ),
            (
                "Pi / Oh My Pi",
                "omp",
                !home.as_os_str().is_empty()
                    && (home.join(".omp").exists()
                        || home.join(".omp").join("agent").join("mcp.json").exists()),
                home.join(".omp").join("agent").join("mcp.json"),
                "kiroku install-mcp --harness omp --agent-id default --apply",
            ),
        ];
        let mut harnesses: Vec<HarnessProbe> = harness_defs
            .into_iter()
            .map(|(name, slug, detected, cfg_p, cmd)| {
                let mcp_wired = detected && is_kiroku_mcp_wired(slug, &cfg_p);
                let (default_brief_budget, max_brief_budget) = harness_budget_defaults(slug);
                let (wired_brief_budget, wired_agent_id, agent_budgets) = if detected {
                    inspect_harness_live_config(slug, &cfg_p, &home)
                } else {
                    (None, None, HashMap::new())
                };
                HarnessProbe {
                    name: name.to_string(),
                    slug: slug.to_string(),
                    kind: "harness".to_string(),
                    detected,
                    mcp_wired,
                    config_path: cfg_p.display().to_string(),
                    sample_snippet: cmd.to_string(),
                    default_brief_budget,
                    max_brief_budget,
                    wired_brief_budget,
                    wired_agent_id,
                    agent_budgets,
                }
            })
            .collect();

        let any_harness_wired = harnesses.iter().any(|h| h.mcp_wired);
        let t3_detected = !home.as_os_str().is_empty()
            && (t3_userdata.exists()
                || t3_userdata.join("statev2.sqlite").is_file()
                || home.join(".t3").exists());
        harnesses.push(HarnessProbe {
            name: "T3 Code".to_string(),
            slug: "t3".to_string(),
            kind: "orchestrator".to_string(),
            detected: t3_detected,
            mcp_wired: t3_detected && any_harness_wired,
            config_path: t3_userdata.display().to_string(),
            sample_snippet: "kiroku sync-harnesses --apply".to_string(),
            default_brief_budget: 16384,
            max_brief_budget: 49152,
            wired_brief_budget: None,
            wired_agent_id: None,
            agent_budgets: HashMap::new(),
        });

        let herdr_dir = if home.join(".config").join("herdr").exists() {
            home.join(".config").join("herdr")
        } else {
            home.join(".herdr")
        };
        let herdr_bin = ["hc", "herdr", "herdr-core"]
            .into_iter()
            .find_map(find_in_path);
        let herdr_detected =
            !home.as_os_str().is_empty() && (herdr_dir.exists() || herdr_bin.is_some());
        harnesses.push(HarnessProbe {
            name: "Herdr".to_string(),
            slug: "herdr".to_string(),
            kind: "orchestrator".to_string(),
            detected: herdr_detected,
            mcp_wired: herdr_detected && any_harness_wired,
            config_path: herdr_bin
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_else(|| herdr_dir.display().to_string()),
            sample_snippet: "KIROKU_AGENT_ID=opus hc".to_string(),
            default_brief_budget: 16384,
            max_brief_budget: 49152,
            wired_brief_budget: None,
            wired_agent_id: None,
            agent_budgets: HashMap::new(),
        });

        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let (daemon_socket_present, daemon_pid) = probe_daemon_live(data_dir);
        let (pending_sessions_hint, unconsolidated_episodes_hint) = compute_pending_counts(&conn);

        let activity_30d = self.load_activity_days(&conn, 30);

        Ok(OpsSnapshot {
            integrity_heads,
            schema_version,
            harnesses,
            daemon_socket_present,
            daemon_pid,
            pending_sessions_hint,
            unconsolidated_episodes_hint,
            db_path_display: format_config_path_display(&self.path),
            rss_mb: current_rss_mb(),
            activity_30d,
        })
    }

    pub fn list_raw_turns(
        &self,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<RawTurnRow>> {
        let conn = self.conn()?;
        let lim = limit.clamp(1, 200);
        let q = query.map(str::trim).filter(|s| !s.is_empty());
        let mut args = SqlArgs::default();
        let match_clause = match q.and_then(SearchQuery::parse) {
            Some(sq) => format!("WHERE {}", RAW_SOURCE.match_sql(&sq, &mut args)),
            None => String::new(),
        };
        let sql = format!(
            "SELECT id, conversation_id, step_index, role, local_date, occurred_at,
                    thread_title, workspace, author_agent, model_name, thread_kind,
                    kiroku_raw_text(content), char_count
             FROM raw_index
             {match_clause}
             ORDER BY occurred_at DESC, rowid DESC"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut raw_rows = stmt.query(params_from_iter(args.0))?;
        let mut seen: HashSet<(String, String, String, String)> = HashSet::new();
        let mut skipped: usize = 0;
        let mut out: Vec<RawTurnRow> = Vec::with_capacity(lim);
        while let Some(r) = raw_rows.next()? {
            let conversation_id: String = r.get(1)?;
            let role: String = r.get(3)?;
            let occurred_at: String = r.get(5)?;
            let content: String = r.get(11)?;
            if !seen.insert((
                conversation_id.clone(),
                occurred_at.clone(),
                role.clone(),
                content.clone(),
            )) {
                continue;
            }
            if skipped < offset {
                skipped += 1;
                continue;
            }
            let workspace_raw: String = r.get(7)?;
            let workspace = if workspace_raw.trim().eq_ignore_ascii_case("unknown") {
                String::new()
            } else {
                workspace_raw
            };
            out.push(RawTurnRow {
                id: r.get(0)?,
                conversation_id,
                step_index: r.get(2)?,
                role,
                local_date: r.get(4)?,
                occurred_at,
                thread_title: r.get(6)?,
                workspace,
                author_agent: r.get(8)?,
                model_name: r.get(9)?,
                thread_kind: r.get(10)?,
                snippet: truncate_chars(strip_raw_boilerplate(&content), 260),
                char_count: r.get(12)?,
            });
            if out.len() >= lim {
                break;
            }
        }
        Ok(out)
    }

    pub fn raw_turn_content(&self, id: &str) -> Result<String> {
        let conn = self.conn()?;
        let content: String = conn.query_row(
            "SELECT kiroku_raw_text(content) FROM raw_index WHERE id = ?1",
            params![id],
            |r| r.get(0),
        )?;
        Ok(content)
    }

    pub fn read_config_redacted(&self) -> Result<RedactedConfigSnapshot> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let cfg_path = data_dir.join("config.toml");
        let exists = cfg_path.exists();
        let mut config_error: Option<String> = None;
        let mut config_sha256 = String::new();
        let val: toml::Value = if exists {
            match std::fs::read(&cfg_path) {
                Ok(bytes) => {
                    config_sha256 = sha256_hex(&bytes);
                    match std::str::from_utf8(&bytes) {
                        Ok(raw) => match toml::from_str(raw) {
                            Ok(v) => v,
                            Err(e) => {
                                config_error = Some(format!("config.toml parse error: {e}"));
                                toml::Value::Table(toml::map::Map::new())
                            }
                        },
                        Err(e) => {
                            config_error = Some(format!("config.toml is not valid UTF-8: {e}"));
                            toml::Value::Table(toml::map::Map::new())
                        }
                    }
                }
                Err(e) => {
                    config_error = Some(format!("failed to read config.toml: {e}"));
                    toml::Value::Table(toml::map::Map::new())
                }
            }
        } else {
            toml::Value::Table(toml::map::Map::new())
        };

        let get_tbl = |name: &str| val.get(name).and_then(|v| v.as_table());
        let get_str = |sec: &str, key: &str, def: &str| -> String {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .unwrap_or_else(|| def.to_string())
        };
        let get_bool = |sec: &str, key: &str, def: bool| -> bool {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_bool())
                .unwrap_or(def)
        };
        let get_i64 = |sec: &str, key: &str, def: i64| -> i64 {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_integer())
                .unwrap_or(def)
        };
        let get_f64 = |sec: &str, key: &str, def: f64| -> f64 {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
                .unwrap_or(def)
        };
        let get_str_vec = |sec: &str, key: &str| -> Vec<String> {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default()
        };

        let mut aliases: Vec<(String, String)> = get_tbl("aliases")
            .map(|t| {
                t.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        aliases.sort_by(|a, b| a.0.cmp(&b.0));

        let mut workspace_aliases: Vec<(String, String)> = get_tbl("workspace_aliases")
            .map(|t| {
                t.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        workspace_aliases.sort_by(|a, b| a.0.cmp(&b.0));

        let mut avatars: Vec<(String, String)> = get_tbl("avatars")
            .map(|t| {
                t.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        avatars.sort_by(|a, b| a.0.cmp(&b.0));

        let get_opt_str = |sec: &str, key: &str| -> Option<String> {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_str())
                .map(str::to_string)
        };
        let get_opt_i64 = |sec: &str, key: &str| -> Option<i64> {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_integer())
        };
        let get_opt_f64 = |sec: &str, key: &str| -> Option<f64> {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
        };
        let get_opt_str_vec = |sec: &str, key: &str| -> Option<Vec<String>> {
            get_tbl(sec)
                .and_then(|t| t.get(key))
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
        };

        let sleep_agents: Vec<SleepAgentPreview> = get_tbl("sleep")
            .and_then(|t| t.get("agents"))
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.as_table())
                    .map(|t| SleepAgentPreview {
                        agent_id: t
                            .get("agent_id")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        harness: t
                            .get("harness")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        model: t
                            .get("model")
                            .and_then(|v| v.as_str())
                            .unwrap_or("default")
                            .to_string(),
                        profile: t
                            .get("profile")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        tool_policy: t
                            .get("tool_policy")
                            .and_then(|v| v.as_str())
                            .unwrap_or("kiroku_only")
                            .to_string(),
                        allow_web: t
                            .get("allow_web")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        allow_unrestricted_tools: t
                            .get("allow_unrestricted_tools")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        single_pass: t
                            .get("single_pass")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        dream_on_idle: t
                            .get("dream_on_idle")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        workdir: t
                            .get("workdir")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        agenda: t.get("agenda").and_then(|v| v.as_str()).map(str::to_string),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let home = user_home_dir();

        let raw_dests = get_str_vec("backup", "dest");
        let backup_dests_configured = raw_dests.clone();
        let backup_dests = if raw_dests.is_empty() {
            let def_p = data_dir.join("backups");
            vec![BackupDestPreview {
                mounted: is_mount_available(&def_p),
                path: def_p.display().to_string(),
            }]
        } else {
            raw_dests
                .into_iter()
                .map(|p| {
                    let ep = expand_tilde_path(&p, home.as_deref());
                    let mounted = is_mount_available(&ep);
                    BackupDestPreview { path: p, mounted }
                })
                .collect()
        };

        let integrity_key_file = get_opt_str("integrity", "key_file")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let integrity_hmac_configured =
            integrity_key_file.is_some() || std::env::var("KIROKU_INTEGRITY_KEY").is_ok();
        let embedder_http_api_key_set = get_opt_str("embedder", "http_api_key")
            .is_some_and(|s| !s.trim().is_empty())
            || std::env::var("KIROKU_EMBED_HTTP_KEY").is_ok();
        let reranker_api_key_set = get_opt_str("reranker", "api_key")
            .is_some_and(|s| !s.trim().is_empty())
            || std::env::var("KIROKU_RERANK_HTTP_KEY").is_ok();

        let raw_rigor_cats = get_str_vec("rigor", "categories");
        let rigor_categories = if raw_rigor_cats.is_empty() {
            vec!["engineering".to_string(), "research".to_string()]
        } else {
            raw_rigor_cats
        };

        Ok(RedactedConfigSnapshot {
            config_path: cfg_path.display().to_string(),
            config_path_display: format_config_path_display(&cfg_path),
            exists,
            config_sha256,
            config_error,
            default_agent_id: get_str("defaults", "agent_id", "default"),
            timezone: get_str("defaults", "timezone", "UTC"),
            user_aliases: get_str_vec("user", "aliases"),
            aliases,
            workspace_aliases,
            avatars,
            watcher_enabled: get_bool("watcher", "enabled", true),
            watcher_interval_secs: get_i64("watcher", "interval_secs", 120),
            watcher_embed_new_turns: get_bool("watcher", "embed_new_turns", true),
            embedder_backend: get_str("embedder", "backend", "onnx"),
            embedder_model: get_str("embedder", "model", "BAAI/bge-base-en-v1.5"),
            embedder_execution_provider: normalize_execution_provider_lossy(&get_str(
                "embedder",
                "execution_provider",
                "cpu",
            )),
            embedder_device_id: get_i64("embedder", "device_id", 0).clamp(0, 64),
            embedder_http_url: get_opt_str("embedder", "http_url")
                .map(|u| sanitize_url_credentials(&u)),
            embedder_http_api_key_set,
            embedder_dims: get_opt_i64("embedder", "dims"),
            embedder_min_similarity: get_opt_f64("embedder", "min_similarity"),
            embedder_chunk_chars: get_opt_i64("embedder", "chunk_chars"),
            embedder_chunk_overlap_chars: get_opt_i64("embedder", "chunk_overlap_chars"),
            embedder_query_prefix: get_opt_str("embedder", "query_prefix"),
            embedder_doc_prefix: get_opt_str("embedder", "doc_prefix"),
            embedder_model_sha256: get_opt_str("embedder", "model_sha256"),
            embedder_ort_sha256: get_opt_str("embedder", "ort_sha256"),
            embedder_storage_quant: {
                let raw = get_str("embedder", "storage_quant", "auto");
                match raw.trim().to_ascii_lowercase().as_str() {
                    "i8" | "int8" | "q8" => "i8".into(),
                    "f16" | "fp16" | "half" => "f16".into(),
                    "f32" | "fp32" | "float32" | "off" | "none" => "f32".into(),
                    _ => "auto".into(),
                }
            },
            vector_cache_quant: get_str("search", "vector_cache_quant", "auto"),
            recency_weight: get_f64("search", "recency_weight", 0.0),
            recency_half_life_days: get_f64("search", "recency_half_life_days", 45.0),
            boot_brief_budget_bytes: get_i64("boot", "brief_budget_bytes", 8192),
            sleep_enabled: get_bool("sleep", "enabled", false),
            sleep_interval_hours: get_i64("sleep", "interval_hours", 12),
            sleep_idle_mins: get_i64("sleep", "idle_mins", 15),
            sleep_timeout_secs: get_i64("sleep", "timeout_secs", 300),
            sleep_agents,
            markdown_enabled: get_bool("markdown", "enabled", true),
            markdown_include_private_episodes: get_bool(
                "markdown",
                "include_private_episodes",
                false,
            ),
            markdown_include_self_core: get_bool("markdown", "include_self_core", false),
            markdown_include_private_facts: get_bool("markdown", "include_private_facts", false),
            backup_enabled: get_bool("backup", "enabled", false),
            backup_interval_hours: get_i64("backup", "interval_hours", 6),
            backup_keep_daily: get_i64("backup", "keep_daily", 14),
            backup_keep_weekly: get_i64("backup", "keep_weekly", 4),
            backup_keep_full_snapshots: get_i64("backup", "keep_full_snapshots", 2).clamp(-1, 365),
            backup_compression: {
                let raw = get_str("backup", "compression", "gzip");
                match raw.trim().to_ascii_lowercase().as_str() {
                    "zstd" | "zst" => "zstd".into(),
                    _ => "gzip".into(),
                }
            },
            backup_pre_migration_retention_days: get_i64(
                "backup",
                "pre_migration_retention_days",
                3,
            )
            .clamp(0, 365),
            backup_include_slim: get_bool("backup", "include_slim", false),
            backup_include_transcripts: get_bool("backup", "include_transcripts", false),
            backup_include_markdown: get_bool("backup", "include_markdown", true),
            backup_restrict_permissions: get_bool("backup", "restrict_permissions", true),
            backup_dests,
            backup_dests_configured,
            backup_transcript_dests: get_str_vec("backup", "transcript_dest"),
            backup_vault_dir: get_opt_str("backup", "vault_dir"),
            backup_vault_push: get_bool("backup", "vault_push", true),
            backup_vault_replays: get_bool("backup", "vault_replays", true),
            backup_vault_keep_commits: get_i64("backup", "vault_keep_commits", 3).clamp(0, 500),
            paths_antigravity_dirs: get_str_vec("paths", "antigravity_dirs"),
            paths_t3_userdata_dir: get_opt_str("paths", "t3_userdata_dir"),
            paths_claude_projects_dir: get_opt_str("paths", "claude_projects_dir"),
            paths_opencode_db_path: get_opt_str("paths", "opencode_db_path"),
            paths_hermes_state_db: get_opt_str("paths", "hermes_state_db"),
            paths_hermes_sources: get_opt_str_vec("paths", "hermes_sources"),
            paths_hermes_profiles: get_str_vec("paths", "hermes_profiles"),
            paths_grok_sessions_dir: get_opt_str("paths", "grok_sessions_dir"),
            paths_codex_sessions_dir: get_opt_str("paths", "codex_sessions_dir"),
            paths_cursor_dir: get_opt_str("paths", "cursor_dir"),
            paths_pi_omp_dirs: get_str_vec("paths", "pi_omp_dirs"),
            paths_extra_transcript_dirs: get_str_vec("paths", "extra_transcript_dirs"),
            updates_check_enabled: get_bool("updates", "check_enabled", true),
            updates_check_interval_hours: get_i64("updates", "check_interval_hours", 24),
            updates_repo: get_str("updates", "repo", "GBMilady/kiroku"),
            updates_auto_sync_harnesses: get_bool("updates", "auto_sync_harnesses", true),
            http_enabled: get_bool("http", "enabled", false),
            http_bind: get_str("http", "bind", "127.0.0.1:47717"),
            http_token_file: get_opt_str("http", "token_file"),
            http_allowed_origins: get_str_vec("http", "allowed_origins"),
            integrity_hmac_configured,
            integrity_key_file,
            recommended_hmac_key_path: default_hmac_key_path_display(),
            core_shared_writers: normalize_core_shared_writers(get_str_vec(
                "core",
                "shared_writers",
            )),
            core_confirm_major_rewrites: get_bool("core", "confirm_major_rewrites", true),
            reranker_enabled: get_bool("reranker", "enabled", false),
            reranker_url: get_opt_str("reranker", "url").map(|u| sanitize_url_credentials(&u)),
            reranker_model: get_opt_str("reranker", "model"),
            reranker_api_key_set,
            reranker_candidates: get_i64("reranker", "candidates", 50),
            reranker_max_doc_chars: get_i64("reranker", "max_doc_chars", 1500),
            reranker_timeout_secs: get_i64("reranker", "timeout_secs", 20),
            rigor_mode: get_str("rigor", "mode", "off"),
            rigor_categories,
            rigor_projects: get_str_vec("rigor", "projects"),
            rigor_fact_scope: get_str("rigor", "fact_scope", "non_user_group"),
            rigor_prior_art_on_write: get_bool("rigor", "prior_art_on_write", true),
            rigor_prior_art_top_k: get_i64("rigor", "prior_art_top_k", 3),
            rigor_gate_pinned_unverified: get_bool("rigor", "gate_pinned_unverified", true),
            rigor_gate_core_speculation: get_bool("rigor", "gate_core_speculation", true),
            rigor_sleep_drift_audit: get_bool("rigor", "sleep_drift_audit", true),
            rigor_sleep_eureka_sweep: get_bool("rigor", "sleep_eureka_sweep", true),
            rigor_eureka_wake_sleep: get_bool("rigor", "eureka_wake_sleep", false),
            rigor_entropy_min_samples: get_i64("rigor", "entropy_min_samples", 10),
            rigor_entropy_min_normalized: get_f64("rigor", "entropy_min_normalized", 0.35),
            rigor_entropy_max_dominant_share: get_f64("rigor", "entropy_max_dominant_share", 0.85),
        })
    }

    fn load_activity_days(&self, conn: &Connection, limit_days: usize) -> Vec<ActivityDay> {
        let mut by_date: HashMap<String, HashMap<String, i64>> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT local_date, author_agent, count(*)
             FROM episodes
             WHERE archived = 0 AND local_date != ''
             GROUP BY local_date, author_agent
             ORDER BY local_date DESC",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
            ))
        }) {
            for (dt, ag, cnt) in rows.flatten() {
                *by_date.entry(dt).or_default().entry(ag).or_insert(0) += cnt;
            }
        }
        let mut days: Vec<ActivityDay> = by_date
            .into_iter()
            .map(|(date, by_lineage)| {
                let total = by_lineage.values().sum();
                ActivityDay {
                    date,
                    total,
                    by_lineage,
                }
            })
            .collect();
        days.sort_by(|a, b| a.date.cmp(&b.date));
        if days.len() > limit_days {
            days = days.split_off(days.len() - limit_days);
        }
        days
    }

    fn load_link_counts(&self, conn: &Connection) -> HashMap<String, i64> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT nid, count(*) FROM (
                SELECT src_id AS nid FROM causal_links
                UNION ALL
                SELECT target_id AS nid FROM causal_links
             ) GROUP BY nid",
        ) && let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
            for (id, c) in rows.flatten() {
                map.insert(id, c);
            }
        }
        map
    }

    pub fn agent_identities(&self) -> Result<Vec<AgentIdentity>> {
        let conn = self.conn()?;
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let cfg_path = data_dir.join("config.toml");
        let cfg_val: toml::Value = if cfg_path.exists() {
            let raw = std::fs::read_to_string(&cfg_path).unwrap_or_default();
            toml::from_str(&raw).unwrap_or(toml::Value::Table(toml::map::Map::new()))
        } else {
            toml::Value::Table(toml::map::Map::new())
        };

        let home = user_home_dir().unwrap_or_default();
        let expand_path = |p: &str| -> PathBuf { expand_tilde_path(p, Some(&home)) };

        // 1. Collect all known lineages from DB + config
        let mut agent_ids: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for sql in [
            "SELECT DISTINCT author_agent FROM episodes WHERE author_agent != ''",
            "SELECT DISTINCT scope FROM core_memory WHERE scope != ''",
            "SELECT DISTINCT scope FROM integrity_heads WHERE scope != ''",
            "SELECT DISTINCT author_agent FROM raw_index WHERE author_agent != ''",
        ] {
            if let Ok(mut stmt) = conn.prepare(sql)
                && let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0))
            {
                for id in rows.flatten() {
                    let norm = id.trim().to_ascii_lowercase();
                    if !norm.is_empty() {
                        agent_ids.insert(norm);
                    }
                }
            }
        }

        // 2. Config overrides: [[sleep.agents]] harness/profile + optional [avatars] map
        let mut harness_map: HashMap<String, String> = HashMap::new();
        let mut profile_map: HashMap<String, String> = HashMap::new();
        if let Some(agents) = cfg_val
            .get("sleep")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("agents"))
            .and_then(|v| v.as_array())
        {
            for item in agents {
                let Some(tbl) = item.as_table() else { continue };
                let Some(aid) = tbl.get("agent_id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let norm = aid.trim().to_ascii_lowercase();
                if norm.is_empty() {
                    continue;
                }
                agent_ids.insert(norm.clone());
                if let Some(h) = tbl.get("harness").and_then(|v| v.as_str()) {
                    let hn = normalize_harness(h);
                    if !hn.is_empty() {
                        harness_map.insert(norm.clone(), hn);
                    }
                }
                if let Some(p) = tbl.get("profile").and_then(|v| v.as_str()) {
                    let pn = p.trim();
                    if !pn.is_empty() {
                        profile_map.insert(norm.clone(), pn.to_string());
                    }
                }
            }
        }

        let mut config_avatars: HashMap<String, PathBuf> = HashMap::new();
        if let Some(tbl) = cfg_val.get("avatars").and_then(|v| v.as_table()) {
            for (k, v) in tbl {
                if let Some(p) = v.as_str() {
                    let norm = k.trim().to_ascii_lowercase();
                    if !norm.is_empty() {
                        agent_ids.insert(norm.clone());
                        config_avatars.insert(norm, expand_path(p.trim()));
                    }
                }
            }
        }

        // 3. Infer dominant harness & Hermes profile from raw_index for lineages without explicit config
        let mut raw_harness_counts: HashMap<String, HashMap<String, i64>> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT author_agent, conversation_id, model_name
             FROM raw_index
             WHERE author_agent != ''
             ORDER BY occurred_at DESC
             LIMIT 2500",
        ) && let Ok(rows) = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        }) {
            for (ag, cid, model) in rows.flatten() {
                let norm = ag.trim().to_ascii_lowercase();
                if norm.is_empty() {
                    continue;
                }
                if let Some(rest) = cid.strip_prefix("hermes:") {
                    if let Some(prof) = rest.split(':').next()
                        && !prof.is_empty()
                        && prof != "default"
                    {
                        profile_map
                            .entry(norm.clone())
                            .or_insert_with(|| prof.to_string());
                    }
                    *raw_harness_counts
                        .entry(norm)
                        .or_default()
                        .entry("hermes".to_string())
                        .or_insert(0) += 1;
                    continue;
                }
                if let Some(h) = infer_harness_from_raw(&cid, &model) {
                    *raw_harness_counts
                        .entry(norm)
                        .or_default()
                        .entry(h.to_string())
                        .or_insert(0) += 1;
                }
            }
        }

        for (ag, counts) in raw_harness_counts {
            if !harness_map.contains_key(&ag)
                && let Some((best_h, _)) = counts.into_iter().max_by_key(|(_, c)| *c)
            {
                harness_map.insert(ag, best_h);
            }
        }

        // 4. Resolve avatar PFP + display name + default harness for every lineage
        let hermes_root = home.join(".hermes");
        let kiroku_avatars_dir = data_dir.join("avatars");
        let mut out = Vec::with_capacity(agent_ids.len());

        for aid in agent_ids {
            let mut harness = harness_map
                .get(&aid)
                .cloned()
                .or_else(|| default_harness_for_agent(&aid).map(str::to_string));
            let profile = profile_map.get(&aid).cloned();

            let mut avatar_data_uri: Option<String> = None;
            let mut avatar_source: Option<String> = None;
            let mut display_name: Option<String> = None;

            // Priority 1: explicit [avatars] config path
            if let Some(p) = config_avatars.get(&aid)
                && let Some(uri) = read_avatar_data_uri(p)
            {
                avatar_data_uri = Some(uri);
                avatar_source = Some("config".to_string());
            }

            // Priority 2: <data_dir>/avatars/<agent_id>.{png,jpg,jpeg,webp,svg}
            if avatar_data_uri.is_none()
                && let Some(uri) = find_avatar_in_dir(&kiroku_avatars_dir, &aid)
            {
                avatar_data_uri = Some(uri);
                avatar_source = Some("kiroku_avatars".to_string());
            }

            // Priority 3: Hermes profile avatar (~/.hermes/profiles/<profile|agent_id>/assets/avatar.*)
            let hermes_prof_candidate = profile.as_deref().unwrap_or(&aid);
            let hermes_prof_dir = hermes_root.join("profiles").join(hermes_prof_candidate);
            if hermes_prof_dir.is_dir() {
                if display_name.is_none() {
                    display_name = read_hermes_profile_title(&hermes_prof_dir);
                }
                if avatar_data_uri.is_none()
                    && let Some(uri) = find_avatar_in_dir(&hermes_prof_dir.join("assets"), "avatar")
                {
                    avatar_data_uri = Some(uri);
                    avatar_source = Some("hermes_profile".to_string());
                    if harness.is_none() {
                        harness = Some("hermes".to_string());
                    }
                }
            }

            // Priority 4: Hermes root default avatar for agent_id == "hermes"
            if avatar_data_uri.is_none()
                && aid == "hermes"
                && let Some(uri) = find_avatar_in_dir(&hermes_root.join("assets"), "avatar")
            {
                avatar_data_uri = Some(uri);
                avatar_source = Some("hermes_default".to_string());
                harness = Some("hermes".to_string());
            }

            out.push(AgentIdentity {
                agent_id: aid,
                display_name,
                harness,
                profile,
                avatar_data_uri,
                avatar_source,
            });
        }

        Ok(out)
    }

    pub fn save_agent_avatar(&self, agent_id: &str, png_base64: &str) -> Result<AvatarSaveResult> {
        let aid = validate_avatar_agent_id(agent_id)?;
        let raw_b64 = png_base64
            .trim()
            .strip_prefix("data:image/png;base64,")
            .unwrap_or(png_base64.trim());
        let bytes = decode_base64_strict(raw_b64)?;
        if bytes.is_empty() || bytes.len() > 1_048_576 {
            anyhow::bail!("Avatar PNG must be between 1 byte and 1 MiB");
        }
        if detect_image_mime(&bytes) != Some("image/png") {
            anyhow::bail!("Avatar payload is not a valid PNG image");
        }

        let avatars_dir = self.data_dir().join("avatars");
        std::fs::create_dir_all(&avatars_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&avatars_dir, std::fs::Permissions::from_mode(0o700));
        }

        let target = avatars_dir.join(format!("{aid}.png"));
        let tmp = avatars_dir.join(format!(".{aid}.png.tmp.{}", std::process::id()));
        std::fs::write(&tmp, &bytes)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        std::fs::rename(&tmp, &target)?;

        // Clean up any older non-PNG extension for this lineage so the newly cropped PNG wins cleanly.
        for ext in ["jpg", "jpeg", "webp", "svg", "gif"] {
            let old = avatars_dir.join(format!("{aid}.{ext}"));
            if old.is_file() {
                let _ = std::fs::remove_file(old);
            }
        }

        let data_uri = format!("data:image/png;base64,{}", encode_base64(&bytes));
        Ok(AvatarSaveResult {
            agent_id: aid,
            path: target.display().to_string(),
            data_uri,
        })
    }

    pub fn remove_agent_avatar(&self, agent_id: &str) -> Result<bool> {
        let aid = validate_avatar_agent_id(agent_id)?;
        let avatars_dir = self.data_dir().join("avatars");
        let mut removed = false;
        for ext in ["png", "jpg", "jpeg", "webp", "svg", "gif"] {
            let candidate = avatars_dir.join(format!("{aid}.{ext}"));
            if candidate.is_file() && std::fs::remove_file(&candidate).is_ok() {
                removed = true;
            }
        }
        Ok(removed)
    }

    fn lookup_node(&self, conn: &Connection, id: &str, hop: u8, has_rigor: bool) -> GraphNode {
        let ep_sql = if has_rigor {
            "SELECT title, author_agent, local_date, category, narrative,
                    epistemic_status, investigation_status, evidence_basis,
                    evidence_ref, rival_refutation, reconsider_if
             FROM episodes WHERE id = ?1"
        } else {
            "SELECT title, author_agent, local_date, category, narrative,
                    NULL, NULL, NULL, NULL, NULL, NULL
             FROM episodes WHERE id = ?1"
        };
        if let Ok(node) = conn.query_row(ep_sql, params![id], |r| {
            let nar: String = r.get(4)?;
            Ok(GraphNode {
                id: id.to_string(),
                kind: "episode".to_string(),
                title: r.get(0)?,
                author_agent: r.get(1)?,
                date: r.get(2)?,
                category: r.get(3)?,
                hop,
                snippet: truncate_chars(&nar, 180),
                epistemic_status: r.get(5)?,
                investigation_status: r.get(6)?,
                evidence_basis: r.get(7)?,
                evidence_ref: r.get(8)?,
                rival_refutation: r.get(9)?,
                reconsider_if: r.get(10)?,
            })
        }) {
            return node;
        }
        if let Ok(node) = conn.query_row(
            "SELECT title, author_agent, end_date, level, summary FROM chapters WHERE id = ?1",
            params![id],
            |r| {
                let sum: String = r.get(4)?;
                Ok(GraphNode {
                    id: id.to_string(),
                    kind: "chapter".to_string(),
                    title: r.get(0)?,
                    author_agent: r.get(1)?,
                    date: r.get(2)?,
                    category: r.get(3)?,
                    hop,
                    snippet: truncate_chars(&sum, 180),
                    epistemic_status: None,
                    investigation_status: None,
                    evidence_basis: None,
                    evidence_ref: None,
                    rival_refutation: None,
                    reconsider_if: None,
                })
            },
        ) {
            return node;
        }
        let fact_sql = if has_column(conn, "facts", "epistemic_status") {
            "SELECT subject, predicate, object, author_agent, valid_from, scope,
                    epistemic_status, investigation_status, evidence_basis,
                    evidence_ref, rival_refutation, reconsider_if
             FROM facts WHERE id = ?1"
        } else {
            "SELECT subject, predicate, object, author_agent, valid_from, scope,
                    NULL, NULL, NULL, NULL, NULL, NULL
             FROM facts WHERE id = ?1"
        };
        if let Ok(node) = conn.query_row(fact_sql, params![id], |r| {
            let subj: String = r.get(0)?;
            let pred: String = r.get(1)?;
            let obj: String = r.get(2)?;
            let vf: String = r.get(4)?;
            Ok(GraphNode {
                id: id.to_string(),
                kind: "fact".to_string(),
                title: format!("{subj}.{pred}"),
                author_agent: r.get(3)?,
                date: vf.chars().take(10).collect(),
                category: r.get(5)?,
                hop,
                snippet: truncate_chars(&obj, 180),
                epistemic_status: r.get(6)?,
                investigation_status: r.get(7)?,
                evidence_basis: r.get(8)?,
                evidence_ref: r.get(9)?,
                rival_refutation: r.get(10)?,
                reconsider_if: r.get(11)?,
            })
        }) {
            return node;
        }
        GraphNode {
            id: id.to_string(),
            kind: "ref".to_string(),
            title: id.to_string(),
            author_agent: "group".to_string(),
            date: String::new(),
            category: "ref".to_string(),
            hop,
            snippet: String::new(),
            epistemic_status: None,
            investigation_status: None,
            evidence_basis: None,
            evidence_ref: None,
            rival_refutation: None,
            reconsider_if: None,
        }
    }

    /// Return the curated ONNX embedding model catalog enriched with live hardware-probe
    /// recommendations (delegated to `kiroku init --recommend` when installed, with graceful
    /// offline fallback) and exact on-disk model installation state.
    pub fn embedder_catalog(&self) -> Result<EmbedderCatalogSnapshot> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let kiroku_bin = locate_kiroku_binary(data_dir);
        let probe: Option<serde_json::Value> = kiroku_bin.as_ref().and_then(|bin| {
            let out = std::process::Command::new(bin)
                .arg("--data-dir")
                .arg(data_dir)
                .args(["init", "--recommend"])
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            serde_json::from_slice(&out.stdout).ok()
        });

        let hw_val = probe.as_ref().and_then(|v| v.get("hardware"));
        let rec_val = probe.as_ref().and_then(|v| v.get("recommendation"));
        let cat_val = probe
            .as_ref()
            .and_then(|v| v.get("catalog"))
            .and_then(|v| v.as_array());

        let logical_cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1);
        let hardware = HardwareProbeSummary {
            os: hw_val
                .and_then(|h| h.get("os"))
                .and_then(|v| v.as_str())
                .unwrap_or(std::env::consts::OS)
                .to_string(),
            arch: hw_val
                .and_then(|h| h.get("arch"))
                .and_then(|v| v.as_str())
                .unwrap_or(std::env::consts::ARCH)
                .to_string(),
            logical_cores: hw_val
                .and_then(|h| h.get("logical_cores"))
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(logical_cores),
            perf_cores: hw_val
                .and_then(|h| h.get("perf_cores"))
                .and_then(|v| v.as_u64())
                .map(|n| n as usize)
                .unwrap_or(logical_cores),
            total_ram_mb: hw_val
                .and_then(|h| h.get("total_ram_mb"))
                .and_then(|v| v.as_u64()),
            available_ram_mb: hw_val
                .and_then(|h| h.get("available_ram_mb"))
                .and_then(|v| v.as_u64()),
            wired_ram_mb: hw_val
                .and_then(|h| h.get("wired_ram_mb"))
                .and_then(|v| v.as_u64()),
            disk_free_mb: hw_val
                .and_then(|h| h.get("disk_free_mb"))
                .and_then(|v| v.as_u64()),
            gpu_hint: hw_val
                .and_then(|h| h.get("gpu_hint"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            simd: hw_val
                .and_then(|h| h.get("simd"))
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            local_llm_processes: hw_val
                .and_then(|h| h.get("local_llm_processes"))
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default(),
            local_http_endpoints: hw_val
                .and_then(|h| h.get("local_http_endpoints"))
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|x| {
                            x.get("embeddings_url")
                                .and_then(|u| u.as_str())
                                .or_else(|| x.as_str())
                                .map(str::to_string)
                        })
                        .collect()
                })
                .unwrap_or_default(),
        };

        let recommended_en = rec_val
            .and_then(|r| r.get("english_primary"))
            .and_then(|v| v.as_str())
            .unwrap_or("balanced")
            .to_string();
        let recommended_cjk = rec_val
            .and_then(|r| r.get("multilingual_or_cjk"))
            .and_then(|v| v.as_str())
            .unwrap_or("multilingual")
            .to_string();
        let heavy_feasible = rec_val
            .and_then(|r| r.get("heavy_feasible"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let http_available = rec_val
            .and_then(|r| r.get("http_available"))
            .and_then(|v| v.as_bool())
            .unwrap_or(!hardware.local_http_endpoints.is_empty());
        let rationale = rec_val
            .and_then(|r| r.get("rationale"))
            .and_then(|v| v.as_str())
            .unwrap_or("Default desktop profile: `balanced` (bge-base int8, 110 MB disk, ~420 MB RSS) for English-primary stores, or `multilingual` (Arctic v2 @ MRL 256D) for Japanese/CJK stores.")
            .to_string();

        let models_root = data_dir.join("models");
        let models = BUILTIN_ONNX_MODELS
            .iter()
            .map(|spec| {
                let probed = cat_val.and_then(|arr| {
                    arr.iter().find(|entry| {
                        entry
                            .get("preset")
                            .and_then(|v| v.as_str())
                            .is_some_and(|p| p.eq_ignore_ascii_case(spec.preset))
                    })
                });
                let mdir = models_root.join(spec.dir_slug);
                let installed = mdir.join(spec.onnx_local_name).is_file()
                    && mdir.join("tokenizer.json").is_file();
                let disk_bytes = if installed { dir_size_bytes(&mdir) } else { 0 };
                let feasible = match spec.preset {
                    "heavy" => heavy_feasible,
                    "multilingual" => {
                        recommended_cjk == "multilingual"
                            || hardware.available_ram_mb.is_none_or(|a| a >= 2048)
                    }
                    _ => true,
                };
                EmbedderModelSpecInfo {
                    preset: spec.preset.to_string(),
                    model_id: probed
                        .and_then(|p| p.get("model_id"))
                        .and_then(|v| v.as_str())
                        .unwrap_or(spec.model_id)
                        .to_string(),
                    hf_repo: probed
                        .and_then(|p| p.get("hf_repo"))
                        .and_then(|v| v.as_str())
                        .unwrap_or(spec.hf_repo)
                        .to_string(),
                    dir_slug: spec.dir_slug.to_string(),
                    license: probed
                        .and_then(|p| p.get("license"))
                        .and_then(|v| v.as_str())
                        .unwrap_or(spec.license)
                        .to_string(),
                    dims: probed
                        .and_then(|p| p.get("dims"))
                        .and_then(|v| v.as_u64())
                        .map(|n| n as usize)
                        .unwrap_or(spec.dims),
                    native_dims: probed
                        .and_then(|p| p.get("native_dims"))
                        .and_then(|v| v.as_u64())
                        .map(|n| n as usize)
                        .unwrap_or(spec.native_dims),
                    mrl_dims: probed
                        .and_then(|p| p.get("mrl_dims"))
                        .and_then(|v| v.as_array())
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_u64().map(|n| n as usize))
                                .collect()
                        })
                        .unwrap_or_else(|| spec.mrl_dims.to_vec()),
                    min_similarity: probed
                        .and_then(|p| p.get("min_similarity"))
                        .and_then(|v| v.as_f64())
                        .unwrap_or(spec.min_similarity),
                    approx_disk_mb: probed
                        .and_then(|p| p.get("approx_disk_mb"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(spec.approx_disk_mb),
                    approx_daemon_rss_mb: probed
                        .and_then(|p| p.get("approx_daemon_rss_mb"))
                        .and_then(|v| v.as_u64())
                        .unwrap_or(spec.approx_daemon_rss_mb),
                    summary: probed
                        .and_then(|p| p.get("summary"))
                        .and_then(|v| v.as_str())
                        .unwrap_or(spec.summary)
                        .to_string(),
                    init_command: format!("kiroku init --embed-model {}", spec.preset),
                    installed,
                    disk_bytes,
                    recommended_en: recommended_en.eq_ignore_ascii_case(spec.preset),
                    recommended_cjk: recommended_cjk.eq_ignore_ascii_case(spec.preset),
                    feasible,
                }
            })
            .collect();

        let ep_val = probe
            .as_ref()
            .and_then(|v| v.get("execution_providers"))
            .or_else(|| hw_val.and_then(|h| h.get("execution_providers")));
        let cfg_ep = self
            .read_config_redacted()
            .map(|c| c.embedder_execution_provider)
            .unwrap_or_else(|_| "cpu".to_string());
        let execution_providers =
            parse_execution_provider_catalog(ep_val, &cfg_ep, &hardware.os, &hardware.arch);

        let custom_models = scan_custom_onnx_models(&models_root);

        Ok(EmbedderCatalogSnapshot {
            hardware,
            recommended_en,
            recommended_cjk,
            heavy_feasible,
            http_available,
            rationale,
            kiroku_bin: kiroku_bin.map(|p| p.to_string_lossy().into_owned()),
            models_dir: models_root.display().to_string(),
            models,
            custom_models,
            execution_providers,
        })
    }

    /// Download a canonical ONNX embedding model preset into `<data_dir>/models/<slug>` via
    /// the installed `kiroku` CLI (preserving SHA-256 verification) WITHOUT mutating `config.toml`
    /// or disrupting the active daemon — selection happens explicitly in the Active Model dropdown.
    pub fn download_embedder_model(&self, preset: &str) -> Result<EmbedderDownloadResult> {
        self.download_embedder_model_with_progress(preset, |_| {})
    }

    /// Same as [`Self::download_embedder_model`], emitting real-time disk byte progress,
    /// transfer speed (`B/s`), and ETA to `on_progress` while the staged download runs.
    pub fn download_embedder_model_with_progress<F>(
        &self,
        preset: &str,
        on_progress: F,
    ) -> Result<EmbedderDownloadResult>
    where
        F: FnMut(ModelDownloadProgress) + Send + 'static,
    {
        let norm = preset.trim().to_ascii_lowercase();
        let spec = BUILTIN_ONNX_MODELS
            .iter()
            .find(|m| m.preset == norm)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Unsupported embedder preset {preset:?}. Allowed: balanced, fast, multilingual, heavy"
                )
            })?;
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = locate_kiroku_binary(data_dir).ok_or_else(|| {
            anyhow::anyhow!(
                "kiroku server binary not found; run `kiroku init --embed-model {}` in a terminal to download {}",
                spec.preset,
                spec.model_id
            )
        })?;
        let stage_dir = data_dir.join(format!(
            ".model-stage-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&stage_dir)
            .with_context(|| format!("failed to create staging dir {}", stage_dir.display()))?;

        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--data-dir")
            .arg(&stage_dir)
            .args(["init", "--embed-model", spec.preset, "--no-watcher"])
            .env("KIROKU_NO_DAEMON", "1")
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let existing_ort = find_existing_ort_dylib(data_dir);
        if let Some(ort) = &existing_ort {
            cmd.env("ORT_DYLIB_PATH", ort);
        }

        let stop_poll = Arc::new(AtomicBool::new(false));
        let stop_poll_bg = Arc::clone(&stop_poll);
        let stage_models_bg = stage_dir.join("models");
        let preset_bg = spec.preset.to_string();
        let expected_bytes = spec.approx_disk_mb.max(1) * 1024 * 1024;
        let mut cb = on_progress;
        let poll_handle = std::thread::spawn(move || {
            let t_start = std::time::Instant::now();
            let mut last_bytes = 0u64;
            let mut last_t = t_start;
            let mut ema_bps = 0.0f64;
            let mut stalled_ticks = 0u32;
            while !stop_poll_bg.load(Ordering::SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(250));
                if stop_poll_bg.load(Ordering::SeqCst) {
                    break;
                }
                let now = std::time::Instant::now();
                let bytes = dir_size_bytes(&stage_models_bg);
                let dt = now.duration_since(last_t).as_secs_f64().max(0.05);
                let delta = bytes.saturating_sub(last_bytes);
                if delta > 0 {
                    let inst = delta as f64 / dt;
                    ema_bps = if ema_bps <= 0.0 {
                        inst
                    } else {
                        ema_bps * 0.65 + inst * 0.35
                    };
                    stalled_ticks = 0;
                } else if bytes > 0 {
                    stalled_ticks = stalled_ticks.saturating_add(1);
                }
                last_bytes = bytes;
                last_t = now;

                let total = expected_bytes.max(bytes);
                let pct = ((bytes as f64 / total as f64) * 100.0).clamp(0.0, 99.5);
                let phase = if bytes > 0 && pct >= 97.5 && stalled_ticks >= 3 {
                    "verifying"
                } else {
                    "downloading"
                };
                let rem = total.saturating_sub(bytes);
                let eta_secs = if phase == "downloading" && ema_bps > 1024.0 && rem > 0 {
                    Some((rem as f64 / ema_bps).ceil() as u64)
                } else {
                    None
                };
                cb(ModelDownloadProgress {
                    preset: preset_bg.clone(),
                    downloaded_bytes: bytes,
                    total_bytes: total,
                    percent: pct,
                    speed_bps: ema_bps,
                    eta_secs,
                    phase: phase.to_string(),
                });
            }
        });

        let out = cmd
            .spawn()
            .with_context(|| format!("failed to launch {}", bin.display()))
            .and_then(|child| child.wait_with_output().map_err(Into::into));
        stop_poll.store(true, Ordering::SeqCst);
        let _ = poll_handle.join();

        let res = (|| -> Result<EmbedderDownloadResult> {
            let out = out?;
            if !out.status.success() {
                let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
                let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let detail = if !stderr.is_empty() { stderr } else { stdout };
                anyhow::bail!("kiroku init --embed-model {} failed: {detail}", spec.preset);
            }
            let staged_model = stage_dir.join("models").join(spec.dir_slug);
            let dest_models_root = data_dir.join("models");
            let dest_model = dest_models_root.join(spec.dir_slug);
            if !staged_model.join(spec.onnx_local_name).is_file()
                || !staged_model.join("tokenizer.json").is_file()
            {
                anyhow::bail!(
                    "downloaded preset {} is missing expected ONNX/tokenizer files",
                    spec.preset
                );
            }
            std::fs::create_dir_all(&dest_models_root)?;
            if dest_model.exists() {
                std::fs::remove_dir_all(&dest_model)?;
            }
            std::fs::rename(&staged_model, &dest_model)?;

            // Also move ORT runtime into <data_dir>/lib if none was present before.
            let staged_lib = stage_dir.join("lib");
            if existing_ort.is_none() && staged_lib.is_dir() {
                let dest_lib = data_dir.join("lib");
                std::fs::create_dir_all(&dest_lib)?;
                if let Ok(entries) = std::fs::read_dir(&staged_lib) {
                    for entry in entries.flatten() {
                        let target = dest_lib.join(entry.file_name());
                        if !target.exists() {
                            let _ = std::fs::rename(entry.path(), target);
                        }
                    }
                }
            }

            let installed = dest_model.join(spec.onnx_local_name).is_file()
                && dest_model.join("tokenizer.json").is_file();
            Ok(EmbedderDownloadResult {
                preset: spec.preset.to_string(),
                model_id: spec.model_id.to_string(),
                installed,
                daemon_reloaded: false,
                needs_reembed: false,
                summary: format!(
                    "{} downloaded. Select it in Active Embedding Model to switch.",
                    spec.model_id
                ),
            })
        })();

        let _ = std::fs::remove_dir_all(&stage_dir);
        res
    }

    /// Remove a downloaded stock ONNX model preset from `<data_dir>/models/<slug>`.
    /// Refuses to uninstall the model currently configured as active in `config.toml`.
    pub fn uninstall_embedder_model(&self, preset: &str) -> Result<CliActionResult> {
        let norm = preset.trim().to_ascii_lowercase();
        let spec = BUILTIN_ONNX_MODELS
            .iter()
            .find(|m| m.preset == norm)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Unsupported embedder preset {preset:?}. Allowed: balanced, fast, multilingual, heavy"
                )
            })?;
        if let Ok(cfg) = self.read_config_redacted()
            && cfg.embedder_backend.eq_ignore_ascii_case("onnx")
            && cfg.embedder_model.eq_ignore_ascii_case(spec.model_id)
        {
            anyhow::bail!(
                "Cannot uninstall active embedding model {}; switch to another model first",
                spec.model_id
            );
        }
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let target = data_dir.join("models").join(spec.dir_slug);
        if !target.exists() {
            return Ok(CliActionResult {
                ok: true,
                summary: format!("{} is already uninstalled.", spec.model_id),
                detail: None,
            });
        }
        std::fs::remove_dir_all(&target)
            .with_context(|| format!("failed to remove {}", target.display()))?;
        Ok(CliActionResult {
            ok: true,
            summary: format!("Uninstalled {}.", spec.model_id),
            detail: Some(target.display().to_string()),
        })
    }

    /// Atomically apply an allowlisted, comment-preserving `toml_edit` patch to `config.toml`
    /// with SHA-256 optimistic concurrency, symlink preservation, `0600` temp+fsync+rename,
    /// backup creation, and optional graceful daemon reload.
    pub fn save_config_patch(&self, req: &ConfigSaveRequest) -> Result<ConfigSaveResult> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(data_dir)
            .with_context(|| format!("failed to ensure data dir {}", data_dir.display()))?;
        let raw_cfg_path = data_dir.join("config.toml");
        // Resolve symlinks when config.toml exists so atomic rename updates the real target
        // rather than clobbering the user's symlink.
        let target_path = if raw_cfg_path.exists() {
            std::fs::canonicalize(&raw_cfg_path).unwrap_or_else(|_| raw_cfg_path.clone())
        } else {
            raw_cfg_path.clone()
        };

        let existing_bytes = if target_path.exists() {
            Some(
                std::fs::read(&target_path)
                    .with_context(|| format!("failed to read {}", target_path.display()))?,
            )
        } else {
            None
        };
        let actual_sha = existing_bytes
            .as_deref()
            .map(sha256_hex)
            .unwrap_or_default();
        if actual_sha != req.expected_sha256 {
            anyhow::bail!(
                "config.toml changed on disk since it was loaded (expected {}, found {}); refresh Settings before saving",
                short_sha(&req.expected_sha256),
                short_sha(&actual_sha),
            );
        }

        let existing_text = match existing_bytes.as_deref() {
            Some(b) => std::str::from_utf8(b)
                .context("existing config.toml is not valid UTF-8; refusing to overwrite")?
                .to_string(),
            None => String::new(),
        };
        let mut doc: toml_edit::DocumentMut = existing_text
            .parse()
            .context("existing config.toml has a TOML syntax error; fix it before saving")?;

        let mut applied = 0usize;
        for ch in &req.changes {
            apply_validated_config_change(&mut doc, ch)?;
            applied += 1;
        }
        if let Some(agents) = &req.sleep_agents {
            apply_sleep_agents_patch(&mut doc, agents)?;
            applied += 1;
        }
        if applied == 0 {
            return Ok(ConfigSaveResult {
                config_path: target_path.display().to_string(),
                new_sha256: actual_sha,
                backup_path: None,
                applied_changes: 0,
                daemon_reloaded: false,
                daemon_pid: None,
                warning: None,
            });
        }

        let mut rendered = doc.to_string();
        if !rendered.ends_with('\n') {
            rendered.push('\n');
        }
        // Final parse check against strict `toml` crate before touching disk.
        let _: toml::Value = toml::from_str(&rendered)
            .context("patched config.toml failed TOML validation; aborted without writing")?;

        let backup_path = if let Some(prev) = &existing_bytes {
            let bak = target_path.with_extension("toml.bak");
            write_private_atomic(&bak, prev)?;
            Some(bak.display().to_string())
        } else {
            None
        };

        write_private_atomic(&target_path, rendered.as_bytes())?;
        let new_sha256 = sha256_hex(rendered.as_bytes());

        let (daemon_reloaded, daemon_pid, warning) = if req.reload_daemon {
            reload_daemon_after_config_save(data_dir)
        } else {
            (false, None, None)
        };

        Ok(ConfigSaveResult {
            config_path: target_path.display().to_string(),
            new_sha256,
            backup_path,
            applied_changes: applied,
            daemon_reloaded,
            daemon_pid,
            warning,
        })
    }

    /// Read-only onboarding & backfill readiness snapshot (works even before `chronicle.db` exists).
    pub fn setup_status(&self) -> Result<SetupStatusSnapshot> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let db_exists = self.path.is_file();
        let config_exists = data_dir.join("config.toml").is_file();
        let kiroku_bin = locate_kiroku_binary(data_dir).map(|p| p.to_string_lossy().into_owned());
        let os_username = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (episodes, raw_turns) = if db_exists {
            match self.conn() {
                Ok(conn) => {
                    let ep: i64 = conn
                        .query_row("SELECT count(*) FROM episodes WHERE archived=0", [], |r| {
                            r.get(0)
                        })
                        .unwrap_or(0);
                    let raw: i64 = conn
                        .query_row("SELECT count(*) FROM raw_index", [], |r| r.get(0))
                        .unwrap_or(0);
                    (ep, raw)
                }
                Err(_) => (0, 0),
            }
        } else {
            (0, 0)
        };

        let existing_prompts = load_existing_backfill_prompts(data_dir);
        let needs_onboarding = !db_exists || !config_exists;
        Ok(SetupStatusSnapshot {
            db_exists,
            config_exists,
            data_dir: data_dir.display().to_string(),
            kiroku_bin,
            os_username,
            episodes,
            raw_turns,
            needs_onboarding,
            existing_prompts,
            bootstrap_md: include_str!("../../../BOOTSTRAP.md").to_string(),
        })
    }

    /// Bootstrap Kiroku via `kiroku init` with allowlisted embed model & options.
    pub fn run_kiroku_init(&self, req: &InitRequest) -> Result<InitResult> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = require_kiroku_binary(data_dir)?;

        let agent = req.agent_id.trim();
        if !is_safe_slug(agent) {
            anyhow::bail!("invalid default lineage id {agent:?}");
        }
        let embed_preset = req.embed_model.trim().to_ascii_lowercase();
        if !matches!(
            embed_preset.as_str(),
            "balanced" | "fast" | "multilingual" | "heavy" | "http" | "none"
        ) {
            anyhow::bail!("unsupported embed model preset {embed_preset:?}");
        }
        let interval = req.watcher_interval_secs.clamp(10, 3600);

        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--data-dir")
            .arg(data_dir)
            .arg("init")
            .args(["--agent", agent])
            .args(["--embed-model", &embed_preset])
            .args(["--watcher-interval", &interval.to_string()]);
        if !req.watcher_enabled {
            cmd.arg("--no-watcher");
        }
        if req.force_config {
            cmd.arg("--force-config");
        }
        let aliases: Vec<String> = req
            .user_aliases
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if !aliases.is_empty() {
            cmd.args(["--user-aliases", &aliases.join(",")]);
        }

        let out = cmd
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("kiroku init failed: {}", cli_error_detail(&out));
        }

        // Apply optional explicit timezone override cleanly via toml_edit.
        if let Some(tz) = req
            .timezone
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            && let Ok(snap) = self.read_config_redacted()
            && snap.config_error.is_none()
            && snap.timezone != tz
        {
            let _ = self.save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256,
                changes: vec![ConfigChange {
                    section: "defaults".into(),
                    key: "timezone".into(),
                    value: Some(serde_json::json!(tz)),
                }],
                sleep_agents: None,
                reload_daemon: false,
            });
        }

        let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let embed_model = parsed
            .get("embed_model")
            .and_then(|v| v.as_str())
            .unwrap_or(&embed_preset)
            .to_string();
        let config_path = parsed
            .get("config_toml")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| data_dir.join("config.toml").display().to_string());

        Ok(InitResult {
            initialized: true,
            data_dir: data_dir.display().to_string(),
            config_path,
            embed_model: embed_model.clone(),
            summary: format!("Kiroku initialized ({embed_model})"),
        })
    }

    /// Wire MCP config & auto-allow rules for a specific harness (or `all`) via `kiroku install-mcp --apply`.
    /// For `hermes`, uses Kiroku's native Hermes `MemoryProvider` plugin route (`kiroku install-hermes-plugin --apply`).
    pub fn apply_harness_mcp(
        &self,
        harness: &str,
        agent_id: &str,
        budget: i64,
    ) -> Result<CliActionResult> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = require_kiroku_binary(data_dir)?;
        let harness_lc = harness.trim().to_ascii_lowercase();
        let h_norm = match harness_lc.as_str() {
            "agy" => "antigravity",
            other => other,
        };
        if !matches!(
            h_norm,
            "all"
                | "claude"
                | "codex"
                | "cursor"
                | "opencode"
                | "grok"
                | "antigravity"
                | "gemini"
                | "omp"
                | "pi"
                | "hermes"
        ) {
            anyhow::bail!("unsupported harness {harness:?}");
        }
        let ag = agent_id.trim();
        if !is_safe_slug(ag) {
            anyhow::bail!("invalid agent_id {agent_id:?}");
        }
        let budget_clamped = budget.clamp(2048, 49_152);

        if h_norm == "hermes" {
            let cfg = self.read_config_redacted().ok();
            let configured_profiles: Vec<String> = cfg
                .as_ref()
                .map(|c| c.paths_hermes_profiles.clone())
                .unwrap_or_default();
            let mut details = Vec::new();
            if !configured_profiles.is_empty() {
                for prof in &configured_profiles {
                    let p = prof.trim();
                    if p.is_empty() || !is_safe_slug(p) {
                        continue;
                    }
                    let out = std::process::Command::new(&bin)
                        .arg("--data-dir")
                        .arg(data_dir)
                        .args([
                            "install-hermes-plugin",
                            "--profile",
                            p,
                            "--budget",
                            &budget_clamped.to_string(),
                            "--apply",
                        ])
                        .output()
                        .with_context(|| format!("failed to launch {}", bin.display()))?;
                    if !out.status.success() {
                        anyhow::bail!(
                            "install-hermes-plugin (--profile {p}) failed: {}",
                            cli_error_detail(&out)
                        );
                    }
                    details.push(String::from_utf8_lossy(&out.stdout).trim().to_string());
                }
                return Ok(CliActionResult {
                    ok: true,
                    summary: format!(
                        "Installed native Hermes MemoryProvider plugin for profile(s): {}",
                        configured_profiles.join(", ")
                    ),
                    detail: Some(details.join("\n")),
                });
            }
            let out = std::process::Command::new(&bin)
                .arg("--data-dir")
                .arg(data_dir)
                .args([
                    "install-hermes-plugin",
                    "--all-profiles",
                    "--budget",
                    &budget_clamped.to_string(),
                    "--apply",
                ])
                .output()
                .with_context(|| format!("failed to launch {}", bin.display()))?;
            if !out.status.success() {
                anyhow::bail!("install-hermes-plugin failed: {}", cli_error_detail(&out));
            }
            let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
            return Ok(CliActionResult {
                ok: true,
                summary: "Installed native Hermes MemoryProvider plugin".to_string(),
                detail: (!detail.is_empty()).then_some(detail),
            });
        }

        let out = std::process::Command::new(&bin)
            .arg("--data-dir")
            .arg(data_dir)
            .args([
                "install-mcp",
                "--harness",
                h_norm,
                "--agent-id",
                ag,
                "--budget",
                &budget_clamped.to_string(),
                "--apply",
            ])
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("install-mcp failed: {}", cli_error_detail(&out));
        }
        let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(CliActionResult {
            ok: true,
            summary: format!("Wired MCP for {h_norm} (agent={ag})"),
            detail: (!detail.is_empty()).then_some(detail),
        })
    }

    /// Sync embedded `SKILL.md`, Hermes `MemoryProvider`, and fenced protocol blocks across harnesses.
    pub fn run_sync_harnesses(&self, init_markers: bool) -> Result<CliActionResult> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = require_kiroku_binary(data_dir)?;
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--data-dir")
            .arg(data_dir)
            .args(["sync-harnesses", "--apply"]);
        if init_markers {
            cmd.arg("--init-markers");
        }
        let out = cmd
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("sync-harnesses failed: {}", cli_error_detail(&out));
        }
        let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(CliActionResult {
            ok: true,
            summary: "Synced Kiroku skills, Hermes plugin & protocol blocks".to_string(),
            detail: (!detail.is_empty()).then_some(detail),
        })
    }

    /// Read-only pre-flight transcript discovery across all configured harnesses (`backfill-prepare --discover`).
    pub fn discover_backfill(&self) -> Result<BackfillDiscoverSnapshot> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = require_kiroku_binary(data_dir)?;
        let out = std::process::Command::new(&bin)
            .arg("--data-dir")
            .arg(data_dir)
            .args(["backfill-prepare", "--discover"])
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("backfill discovery failed: {}", cli_error_detail(&out));
        }
        let val: serde_json::Value =
            serde_json::from_slice(&out.stdout).context("invalid JSON from backfill-prepare")?;
        let mut harnesses: Vec<(String, usize)> = val
            .get("harnesses")
            .and_then(|v| v.as_object())
            .map(|obj| {
                obj.iter()
                    .filter(|(k, _)| k.as_str() != "total" && k.as_str() != "sleep_excluded")
                    .filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n as usize)))
                    .filter(|(_, n)| *n > 0)
                    .collect()
            })
            .unwrap_or_default();
        harnesses.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut by_agent: Vec<(String, usize)> = val
            .get("by_agent")
            .and_then(|v| v.as_object())
            .map(|obj| {
                obj.iter()
                    .filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n as usize)))
                    .collect()
            })
            .unwrap_or_default();
        by_agent.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let mut merged_models: std::collections::BTreeMap<(String, String), DiscoveredModelRow> =
            std::collections::BTreeMap::new();
        if let Some(arr) = val.get("models_discovered").and_then(|v| v.as_array()) {
            for m in arr {
                let raw_name = m
                    .get("model_name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let base_name = if raw_name.is_empty() || raw_name == "(untagged)" {
                    raw_name.to_string()
                } else {
                    strip_thinking_effort_suffix(raw_name).to_string()
                };
                let lineage = m
                    .get("resolved_lineage")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let is_fallback = m
                    .get("is_fallback")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let sessions = m.get("sessions").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let turns = m.get("turns").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
                let workspaces: Vec<String> = m
                    .get("workspaces")
                    .and_then(|v| v.as_array())
                    .map(|ws| {
                        ws.iter()
                            .filter_map(|x| x.as_str().map(str::to_string))
                            .collect()
                    })
                    .unwrap_or_default();

                let entry = merged_models
                    .entry((base_name.to_ascii_lowercase(), lineage.clone()))
                    .or_insert_with(|| DiscoveredModelRow {
                        model_name: base_name.clone(),
                        resolved_lineage: lineage.clone(),
                        is_fallback,
                        sessions: 0,
                        turns: 0,
                        workspaces: Vec::new(),
                    });
                entry.sessions += sessions;
                entry.turns += turns;
                entry.is_fallback = entry.is_fallback || is_fallback;
                for w in workspaces {
                    if !entry.workspaces.contains(&w) {
                        entry.workspaces.push(w);
                    }
                }
            }
        }
        let mut models_discovered: Vec<DiscoveredModelRow> = merged_models.into_values().collect();
        models_discovered.sort_by(|a, b| {
            b.turns
                .cmp(&a.turns)
                .then_with(|| a.model_name.cmp(&b.model_name))
        });

        Ok(BackfillDiscoverSnapshot {
            total_turns: val
                .get("harnesses")
                .and_then(|h| h.get("total"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize,
            sleep_excluded: val
                .get("harnesses")
                .and_then(|h| h.get("sleep_excluded"))
                .and_then(|v| v.as_u64())
                .unwrap_or(0) as usize,
            default_agent_id: val
                .get("default_agent_id")
                .and_then(|v| v.as_str())
                .unwrap_or("default")
                .to_string(),
            harnesses,
            by_agent,
            models_discovered,
        })
    }

    /// Run historical transcript extraction & generate self-authoring backfill prompts (`backfill-prepare`).
    pub fn run_backfill_prepare(&self, req: &BackfillRunRequest) -> Result<BackfillRunResult> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = require_kiroku_binary(data_dir)?;
        let mode = match req.mode.trim().to_ascii_lowercase().as_str() {
            "single" => "single",
            "multi-lineage" | "multi" => "multi-lineage",
            other => anyhow::bail!("unsupported backfill mode {other:?}"),
        };
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--data-dir")
            .arg(data_dir)
            .args(["backfill-prepare", "--mode", mode]);
        if let Some(target) = req
            .target_agent
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            if !is_safe_slug(target) {
                anyhow::bail!("invalid target_agent {target:?}");
            }
            cmd.args(["--target-agent", target]);
        }
        if req.embed {
            cmd.arg("--embed");
        }
        let out = cmd
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("backfill-prepare failed: {}", cli_error_detail(&out));
        }
        let val: serde_json::Value =
            serde_json::from_slice(&out.stdout).context("invalid JSON from backfill-prepare")?;
        let total_turns_extracted = val
            .get("total_turns_extracted")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let indexed_new = val
            .get("raw_index")
            .and_then(|r| r.get("inserted").or_else(|| r.get("indexed")))
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let by_agent: HashMap<String, usize> = val
            .get("by_agent")
            .and_then(|v| v.as_object())
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n as usize)))
                    .collect()
            })
            .unwrap_or_default();
        let digests: HashMap<String, String> = val
            .get("digests")
            .and_then(|v| v.as_object())
            .map(|o| {
                o.iter()
                    .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                    .collect()
            })
            .unwrap_or_default();

        let mut prompts: Vec<BackfillPromptItem> = val
            .get("backfill_prompts")
            .and_then(|v| v.as_object())
            .map(|o| {
                o.iter()
                    .filter_map(|(lineage, path_v)| {
                        let p = path_v.as_str()?;
                        let text = std::fs::read_to_string(p).unwrap_or_default();
                        Some(BackfillPromptItem {
                            lineage: lineage.clone(),
                            prompt_path: p.to_string(),
                            digest_path: digests.get(lineage).cloned(),
                            prompt_text: text,
                            turns: *by_agent.get(lineage).unwrap_or(&0),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        prompts.sort_by(|a, b| {
            b.turns
                .cmp(&a.turns)
                .then_with(|| a.lineage.cmp(&b.lineage))
        });

        Ok(BackfillRunResult {
            mode: mode.to_string(),
            total_turns_extracted,
            indexed_new,
            summary: format!(
                "Extracted {total_turns_extracted} turns · generated {} self-authoring brief{}",
                prompts.len(),
                if prompts.len() == 1 { "" } else { "s" }
            ),
            prompts,
        })
    }

    /// Run real cryptographic integrity verification via `kiroku verify` (never reseals!).
    pub fn run_chain_verify(&self, skip_raw: bool) -> Result<ChainVerifyResult> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = require_kiroku_binary(data_dir)?;
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--data-dir").arg(data_dir).arg("verify");
        if skip_raw {
            cmd.arg("--skip-raw");
        }
        let out = cmd
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        // Exit code 0 = verified clean, exit code 2 = tampering detected (still valid JSON).
        let val: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| {
            anyhow::anyhow!(
                "kiroku verify failed (exit {:?}): {} ({e})",
                out.status.code(),
                cli_error_detail(&out)
            )
        })?;
        let anomaly_count = val
            .get("anomaly_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as usize;
        let scopes_verified = val
            .get("heads")
            .and_then(|v| v.as_object())
            .map(|o| o.len())
            .unwrap_or(0);
        let anomalies: Vec<String> = val
            .get("anomalies")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .take(25)
                    .map(|a| {
                        a.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| a.to_string())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let ok = out.status.success() && anomaly_count == 0;
        // When tampering or seal anomalies are detected, fetch a read-only forensic diff
        // (`kiroku verify --diff`, never resealing!).
        let forensic_diff = if !ok {
            let mut dcmd = std::process::Command::new(&bin);
            dcmd.arg("--data-dir")
                .arg(data_dir)
                .arg("verify")
                .arg("--diff");
            if skip_raw {
                dcmd.arg("--skip-raw");
            }
            dcmd.output().ok().and_then(|dout| {
                let txt = String::from_utf8_lossy(&dout.stdout).trim().to_string();
                let err = String::from_utf8_lossy(&dout.stderr).trim().to_string();
                let combined = if !txt.is_empty() { txt } else { err };
                (!combined.is_empty()).then_some(combined)
            })
        } else {
            None
        };
        let now_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Ok(ChainVerifyResult {
            ok,
            skip_raw,
            scopes_verified,
            anomaly_count,
            anomalies,
            forensic_diff,
            checked_at: format!("{now_secs}"),
        })
    }

    /// Detect whether Tailscale is installed and running (read-only, zero privileges).
    pub fn detect_tailscale(&self) -> TailscaleStatus {
        detect_tailscale_status()
    }

    /// Copy the HTTP bearer token directly to the OS clipboard in Rust and auto-clear after 30s.
    /// Token bytes never cross IPC into the WebView.
    pub fn copy_http_token_ephemeral(&self) -> Result<HttpTokenCopyResult> {
        let data_dir = self.data_dir();
        let cfg = self.read_config_redacted()?;
        let home = user_home_dir();
        let token_path = match cfg.http_token_file.as_deref().map(str::trim) {
            Some(p) if !p.is_empty() => {
                let exp = expand_tilde_path(p, home.as_deref());
                if exp.is_absolute() {
                    exp
                } else {
                    data_dir.join(exp)
                }
            }
            _ => data_dir.join(".http_token"),
        };
        if !token_path.is_file() {
            anyhow::bail!(
                "HTTP bearer token file not found at {} (start the daemon with http.enabled = true to auto-generate it).",
                format_config_path_display(&token_path)
            );
        }
        let raw = std::fs::read_to_string(&token_path)
            .with_context(|| format!("failed to read {}", token_path.display()))?;
        let token = raw.trim().to_string();
        if token.is_empty() {
            anyhow::bail!(
                "HTTP bearer token file {} is empty",
                format_config_path_display(&token_path)
            );
        }
        copy_secret_to_os_clipboard(&token)?;
        let expected = token;
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(30));
            clear_os_clipboard_if_matches(&expected);
        });
        Ok(HttpTokenCopyResult {
            copied: true,
            clear_after_secs: 30,
            token_path_display: format_config_path_display(&token_path),
        })
    }

    /// OPSEC-hardened Tier 1 external HMAC-SHA256 key provisioning & optional safe reseal.
    /// Rejects paths inside `<data_dir>`, backup/vault roots, or any Git repository,
    /// writes atomically with `0600` (`O_CREAT | O_EXCL`), and never returns key bytes over IPC.
    pub fn provision_hmac_key(&self, req: &HmacProvisionRequest) -> Result<HmacProvisionResult> {
        let data_dir = self.data_dir();
        let cfg = self.read_config_redacted()?;
        let home = user_home_dir();
        let raw_target = req
            .key_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(default_hmac_key_path_display);
        let expanded = expand_tilde_path(&raw_target, home.as_deref());
        if !expanded.is_absolute() {
            anyhow::bail!(
                "HMAC key path must be an absolute path (e.g. ~/.config/kiroku/hmac.key)"
            );
        }
        let resolved = resolve_lexical_canonical(&expanded)?;
        validate_safe_hmac_key_path(&resolved, data_dir, &cfg, home.as_deref())?;

        let created_new = if resolved.exists() {
            if !req.use_existing {
                anyhow::bail!(
                    "Refusing to overwrite existing key file at {} — choose a new path or select 'Use existing key file'.",
                    format_config_path_display(&resolved)
                );
            }
            let existing = std::fs::read_to_string(&resolved).with_context(|| {
                format!("failed to read existing key file {}", resolved.display())
            })?;
            if existing.trim().len() < 16 {
                anyhow::bail!("Existing key file is empty or too short (need at least 16 chars)");
            }
            enforce_restricted_key_perms(&resolved)?;
            false
        } else {
            if req.use_existing {
                anyhow::bail!(
                    "Existing key file not found at {}",
                    format_config_path_display(&resolved)
                );
            }
            if let Some(parent) = resolved.parent() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create {}", parent.display()))?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ =
                        std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
                }
            }
            let mut key_bytes = [0u8; 32];
            getrandom::getrandom(&mut key_bytes)
                .map_err(|e| anyhow::anyhow!("OS CSPRNG failure: {e}"))?;
            let mut hex = String::with_capacity(65);
            for b in &key_bytes {
                hex.push_str(&format!("{b:02x}"));
            }
            hex.push('\n');
            write_new_restricted_key_file(&resolved, hex.as_bytes())?;
            true
        };

        let stored_path = format_config_path_display(&resolved);
        let expected_sha = req
            .expected_config_sha256
            .clone()
            .unwrap_or_else(|| cfg.config_sha256.clone());
        let _ = self.save_config_patch(&ConfigSaveRequest {
            expected_sha256: expected_sha,
            changes: vec![ConfigChange {
                section: "integrity".into(),
                key: "key_file".into(),
                value: Some(serde_json::json!(stored_path)),
            }],
            sleep_agents: None,
            reload_daemon: false,
        })?;

        let mut backup_summary = None;
        let mut reseal_ok = false;
        let mut reseal_detail = None;
        let mut verified_ok = false;

        if req.run_reseal && self.path.is_file() {
            let bin = require_kiroku_binary(data_dir)?;
            if let Ok(bk) = self.run_backup_now() {
                backup_summary = Some(bk.summary);
            }
            let out = std::process::Command::new(&bin)
                .env("KIROKU_DATA_DIR", data_dir)
                .arg("--data-dir")
                .arg(data_dir)
                .args([
                    "verify",
                    "--reseal",
                    "--force-rebuild-chain",
                    "--reason",
                    "Upgrade to Tier 1 keyed HMAC-SHA256 via Kiroku Chronicle",
                ])
                .output()
                .with_context(|| format!("failed to launch {}", bin.display()))?;
            if !out.status.success() {
                anyhow::bail!(
                    "Key was written to {} and saved to config.toml, but `kiroku verify --reseal --force-rebuild-chain` failed: {}",
                    stored_path,
                    cli_error_detail(&out)
                );
            }
            reseal_ok = true;
            let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !detail.is_empty() {
                reseal_detail = Some(detail);
            }
            let _ = self.daemon_control("reload");
            if let Ok(v) = self.run_chain_verify(true) {
                verified_ok = v.ok;
            }
        }

        Ok(HmacProvisionResult {
            key_path: resolved.display().to_string(),
            key_path_display: stored_path,
            created_new,
            config_updated: true,
            backup_summary,
            reseal_ok,
            reseal_detail,
            verified_ok,
        })
    }

    /// Trigger a real WAL-safe online backup via `kiroku backup`.
    pub fn run_backup_now(&self) -> Result<CliActionResult> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let bin = require_kiroku_binary(data_dir)?;
        let out = std::process::Command::new(&bin)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("backup")
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("kiroku backup failed: {}", cli_error_detail(&out));
        }
        let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(CliActionResult {
            ok: true,
            summary: "WAL-safe backup snapshot complete".to_string(),
            detail: (!detail.is_empty()).then_some(detail),
        })
    }

    /// Regenerate and prune `<data_dir>/markdown/` via `kiroku sync-markdown`.
    pub fn run_sync_markdown(&self) -> Result<CliActionResult> {
        let data_dir = self.data_dir();
        let bin = locate_kiroku_binary(data_dir).ok_or_else(|| {
            anyhow::anyhow!(
                "kiroku server binary not found (checked {}/bin, ~/.local/bin, PATH)",
                data_dir.parent().unwrap_or(data_dir).display()
            )
        })?;
        let out = std::process::Command::new(&bin)
            .env("KIROKU_DATA_DIR", data_dir)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("sync-markdown")
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("kiroku sync-markdown failed: {}", cli_error_detail(&out));
        }
        let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let summary = summarize_sync_markdown_output(&detail);
        Ok(CliActionResult {
            ok: true,
            summary,
            detail: (!detail.is_empty()).then_some(detail),
        })
    }

    pub fn run_embed_missing(&self, rechunk: bool) -> Result<CliActionResult> {
        let data_dir = self.data_dir();
        let bin = locate_kiroku_binary(data_dir).ok_or_else(|| {
            anyhow::anyhow!(
                "kiroku server binary not found (checked {}/bin, ~/.local/bin, PATH)",
                data_dir.parent().unwrap_or(data_dir).display()
            )
        })?;
        let mut cmd = std::process::Command::new(&bin);
        cmd.env("KIROKU_DATA_DIR", data_dir)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("embed-missing");
        if rechunk {
            cmd.arg("--rechunk");
        }
        let out = cmd
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("kiroku embed-missing failed: {}", cli_error_detail(&out));
        }
        let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let summary = serde_json::from_str::<serde_json::Value>(&detail)
            .ok()
            .and_then(|v| {
                v.get("embedded")
                    .or_else(|| v.get("total_embedded"))
                    .and_then(|n| n.as_i64())
            })
            .map(|n| format!("Embedded {n} missing item(s)"))
            .unwrap_or_else(|| "Missing embeddings updated".into());
        Ok(CliActionResult {
            ok: true,
            summary,
            detail: (!detail.is_empty()).then_some(detail),
        })
    }

    /// Explicitly start, stop, or restart the shared Kiroku daemon.
    pub fn daemon_control(&self, action: &str) -> Result<DaemonControlResult> {
        let act = action.trim().to_ascii_lowercase();
        if !matches!(act.as_str(), "start" | "stop" | "restart") {
            anyhow::bail!("unsupported daemon action '{action}'; expected start, stop, or restart");
        }
        let data_dir = self.data_dir();
        match act.as_str() {
            "stop" => {
                let (was_live, _) = probe_daemon_live(data_dir);
                if !was_live {
                    return Ok(DaemonControlResult {
                        ok: true,
                        action: act,
                        running: false,
                        pid: None,
                        detail: "Daemon is already offline.".to_string(),
                    });
                }
                let stopped = stop_running_daemon(data_dir);
                let (still_live, pid) = probe_daemon_live(data_dir);
                Ok(DaemonControlResult {
                    ok: stopped && !still_live,
                    action: act,
                    running: still_live,
                    pid,
                    detail: if !still_live {
                        "Daemon stopped cleanly.".to_string()
                    } else {
                        "Daemon shutdown requested; still draining.".to_string()
                    },
                })
            }
            "start" => {
                let (was_live, pid) = probe_daemon_live(data_dir);
                if was_live {
                    return Ok(DaemonControlResult {
                        ok: true,
                        action: act,
                        running: true,
                        pid: pid.clone(),
                        detail: format!(
                            "Daemon already online{}.",
                            pid.as_deref()
                                .map(|p| format!(" (PID {p})"))
                                .unwrap_or_default()
                        ),
                    });
                }
                let (started, new_pid, warn) = spawn_detached_daemon(data_dir);
                Ok(DaemonControlResult {
                    ok: started,
                    action: act,
                    running: started,
                    pid: new_pid.clone(),
                    detail: warn.unwrap_or_else(|| {
                        format!(
                            "Daemon online{}.",
                            new_pid
                                .as_deref()
                                .map(|p| format!(" (PID {p})"))
                                .unwrap_or_default()
                        )
                    }),
                })
            }
            "restart" => {
                let (reloaded, new_pid, warn) = reload_daemon_after_config_save(data_dir);
                Ok(DaemonControlResult {
                    ok: reloaded,
                    action: act,
                    running: reloaded,
                    pid: new_pid.clone(),
                    detail: warn.unwrap_or_else(|| {
                        format!(
                            "Daemon restarted{}.",
                            new_pid
                                .as_deref()
                                .map(|p| format!(" (PID {p})"))
                                .unwrap_or_default()
                        )
                    }),
                })
            }
            _ => unreachable!(),
        }
    }

    /// Trigger first-person sleep consolidation via `kiroku sleep [--agent <id>] [--dry-run]`.
    pub fn run_sleep_now(&self, agent: Option<&str>, dry_run: bool) -> Result<CliActionResult> {
        let data_dir = self.data_dir();
        let bin = require_kiroku_binary(data_dir)?;
        let mut cmd = std::process::Command::new(&bin);
        cmd.arg("--data-dir").arg(data_dir).arg("sleep");
        let target_label = if let Some(ag) = agent.map(str::trim).filter(|s| !s.is_empty()) {
            if !is_safe_slug(ag) {
                anyhow::bail!("invalid agent id '{ag}'");
            }
            cmd.arg("--agent").arg(ag);
            ag.to_string()
        } else {
            "all configured agents".to_string()
        };
        if dry_run {
            cmd.arg("--dry-run");
        }
        let out = cmd
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let detail = match (stdout.is_empty(), stderr.is_empty()) {
            (false, true) => Some(stdout),
            (true, false) => Some(stderr),
            (false, false) => Some(format!("{stdout}\n{stderr}")),
            (true, true) => None,
        };
        if !out.status.success() {
            anyhow::bail!(
                "kiroku sleep failed: {}",
                detail
                    .clone()
                    .unwrap_or_else(|| format!("exit {:?}", out.status.code()))
            );
        }
        Ok(CliActionResult {
            ok: true,
            summary: if dry_run {
                format!("Sleep dry-run preview for {target_label}")
            } else {
                format!("Sleep consolidation complete for {target_label}")
            },
            detail,
        })
    }

    /// Wire an unlisted MCP-compatible client by atomically merging a `kiroku` server block into
    /// a user-specified JSON config file (`mcpServers` / `context_servers` / `mcp`) and/or adding
    /// an extra transcript directory into `[paths] extra_transcript_dirs`.
    pub fn apply_custom_mcp_json(&self, req: &CustomMcpApplyRequest) -> Result<CliActionResult> {
        let data_dir = self.data_dir();
        let container = req.container_key.trim();
        if !matches!(container, "mcpServers" | "context_servers" | "mcp") {
            anyhow::bail!(
                "unsupported JSON container key '{container}'; expected mcpServers, context_servers, or mcp"
            );
        }
        let agent = req.agent_id.trim();
        if !is_safe_slug(agent) {
            anyhow::bail!("invalid agent_id '{agent}'");
        }
        let budget = req.budget.clamp(2048, 49152);
        let kiroku_bin = locate_kiroku_binary(data_dir)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "kiroku".to_string());

        let mut actions: Vec<String> = Vec::new();

        // 1. Optional safe JSON merge into target MCP client config file
        if let Some(raw_path) = req
            .config_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let home = user_home_dir();
            let target = expand_tilde_path(raw_path, home.as_deref());
            if !target.is_absolute() {
                anyhow::bail!("MCP config path must be absolute or start with ~/");
            }
            if target
                .symlink_metadata()
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(false)
            {
                anyhow::bail!("refusing to write through symlink: {}", target.display());
            }
            let mut doc: serde_json::Value = if target.exists() {
                let raw = std::fs::read_to_string(&target)
                    .with_context(|| format!("failed to read {}", target.display()))?;
                if raw.trim().is_empty() {
                    serde_json::json!({})
                } else {
                    serde_json::from_str(&raw)
                        .with_context(|| format!("{} is not valid JSON", target.display()))?
                }
            } else {
                serde_json::json!({})
            };
            let root = doc.as_object_mut().ok_or_else(|| {
                anyhow::anyhow!("{} root must be a JSON object", target.display())
            })?;

            let entry = if container == "context_servers" {
                // Zed context_servers schema
                serde_json::json!({
                    "command": {
                        "path": kiroku_bin,
                        "args": ["--data-dir", data_dir.to_string_lossy(), "mcp"],
                        "env": {
                            "KIROKU_AGENT_ID": agent,
                            "KIROKU_BRIEF_BUDGET": budget.to_string(),
                        }
                    }
                })
            } else if container == "mcp" {
                // OpenCode-style local MCP schema
                serde_json::json!({
                    "type": "local",
                    "command": [kiroku_bin, "--data-dir", data_dir.to_string_lossy(), "mcp"],
                    "environment": {
                        "KIROKU_AGENT_ID": agent,
                        "KIROKU_BRIEF_BUDGET": budget.to_string(),
                    },
                    "enabled": true,
                })
            } else {
                // Standard MCP JSON schema (Windsurf, Cline, Roo Code, Claude Desktop, Cursor, etc.)
                serde_json::json!({
                    "command": kiroku_bin,
                    "args": ["--data-dir", data_dir.to_string_lossy(), "mcp"],
                    "env": {
                        "KIROKU_AGENT_ID": agent,
                        "KIROKU_BRIEF_BUDGET": budget.to_string(),
                    }
                })
            };

            let servers = root
                .entry(container.to_string())
                .or_insert_with(|| serde_json::json!({}));
            let servers_obj = servers.as_object_mut().ok_or_else(|| {
                anyhow::anyhow!("'{container}' in {} is not a JSON object", target.display())
            })?;
            servers_obj.insert("kiroku".to_string(), entry);

            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            if target.exists() {
                let bak = target.with_extension("json.kiroku.bak");
                let _ = std::fs::copy(&target, &bak);
            }
            let tmp = target.with_extension(format!("kiroku.tmp.{}", std::process::id()));
            std::fs::write(&tmp, serde_json::to_string_pretty(&doc)? + "\n")?;
            std::fs::rename(&tmp, &target)?;
            actions.push(format!("wired {container}.kiroku in {}", target.display()));
        }

        // 2. Optional transcript directory registration in [paths] extra_transcript_dirs
        if let Some(raw_dir) = req
            .extra_transcript_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let cfg = self.read_config_redacted()?;
            let mut dirs = cfg.paths_extra_transcript_dirs;
            if !dirs.iter().any(|d| d == raw_dir) {
                dirs.push(raw_dir.to_string());
                let save_req = ConfigSaveRequest {
                    expected_sha256: cfg.config_sha256,
                    changes: vec![ConfigChange {
                        section: "paths".to_string(),
                        key: "extra_transcript_dirs".to_string(),
                        value: Some(serde_json::json!(dirs)),
                    }],
                    sleep_agents: None,
                    reload_daemon: true,
                };
                self.save_config_patch(&save_req)?;
                actions.push(format!("added {raw_dir} to [paths] extra_transcript_dirs"));
            }
        }

        if actions.is_empty() {
            anyhow::bail!("provide a target MCP JSON path and/or an extra transcript directory");
        }
        Ok(CliActionResult {
            ok: true,
            summary: format!("Custom harness updated: {}", actions.join(" · ")),
            detail: None,
        })
    }

    /// Run `kiroku doctor` (~50ms health diagnostic across DB, ONNX, daemon, socket, backups).
    pub fn run_doctor(&self) -> Result<CliActionResult> {
        let data_dir = self.data_dir();
        let bin = require_kiroku_binary(data_dir)?;
        let out = std::process::Command::new(&bin)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("doctor")
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let combined = match (stdout.is_empty(), stderr.is_empty()) {
            (false, true) => stdout,
            (true, false) => stderr,
            (false, false) => format!("{stdout}\n{stderr}"),
            (true, true) => "No diagnostic output.".to_string(),
        };
        Ok(CliActionResult {
            ok: out.status.success(),
            summary: if out.status.success() {
                "Doctor diagnostic complete".to_string()
            } else {
                "Doctor reported issues".to_string()
            },
            detail: Some(combined),
        })
    }

    /// Check GitHub Releases for a newer Kiroku version via `kiroku check-update --force`.
    pub fn run_check_update(&self) -> Result<CliActionResult> {
        let data_dir = self.data_dir();
        let bin = require_kiroku_binary(data_dir)?;
        let out = std::process::Command::new(&bin)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("check-update")
            .arg("--force")
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let combined = match (stdout.is_empty(), stderr.is_empty()) {
            (false, true) => stdout,
            (true, false) => stderr,
            (false, false) => format!("{stdout}\n{stderr}"),
            (true, true) => "Up to date.".to_string(),
        };
        Ok(CliActionResult {
            ok: out.status.success(),
            summary: combined
                .lines()
                .next()
                .unwrap_or("Update check complete")
                .to_string(),
            detail: Some(combined),
        })
    }

    /// Check GitHub Releases for a newer Kiroku Chronicle release, returning full Markdown
    /// changelog, platform-matched installer asset, and CLI version for the top-right updater UI.
    pub fn check_app_update(&self, force: bool) -> Result<AppUpdateInfo> {
        let data_dir = self.data_dir();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let cli_version = detect_kiroku_cli_version(data_dir);
        let (check_enabled, repo, interval_hours) = read_updates_config(data_dir);
        let now_secs = now_unix_secs();

        if !force && !check_enabled {
            return Ok(AppUpdateInfo {
                current_version: current,
                latest_version: None,
                tag_name: None,
                update_available: false,
                is_dev_ahead: false,
                release_name: None,
                published_at: None,
                changelog_md: None,
                release_url: None,
                installer_asset: None,
                cli_version,
                check_enabled: false,
                from_cache: false,
                checked_at: now_secs.to_string(),
                error: None,
            });
        }

        let cache_path = data_dir.join(".desktop_update_cache.json");
        if !force
            && let Ok(raw) = std::fs::read_to_string(&cache_path)
            && let Ok(mut cached) = serde_json::from_str::<AppUpdateInfo>(&raw)
            && let Ok(ts) = cached.checked_at.parse::<u64>()
            && now_secs.saturating_sub(ts) < interval_hours.saturating_mul(3600)
        {
            cached.current_version = current.clone();
            cached.cli_version = cli_version;
            cached.check_enabled = check_enabled;
            cached.from_cache = true;
            cached.update_available = cached
                .latest_version
                .as_deref()
                .is_some_and(|l| is_newer_semver(l, &current));
            cached.is_dev_ahead = cached
                .latest_version
                .as_deref()
                .is_some_and(|l| is_newer_semver(&current, l));
            return Ok(cached);
        }

        let url = format!("https://api.github.com/repos/{repo}/releases/latest");
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(5))
            .timeout_read(std::time::Duration::from_secs(8))
            .build();
        let info = match agent
            .get(&url)
            .set("User-Agent", &format!("kiroku-chronicle/{current}"))
            .set("Accept", "application/vnd.github+json")
            .call()
        {
            Ok(resp) => match resp.into_json::<serde_json::Value>() {
                Ok(body) => {
                    let parsed = parse_github_release_json(&body, &repo, &current, cli_version);
                    AppUpdateInfo {
                        check_enabled,
                        from_cache: false,
                        checked_at: now_secs.to_string(),
                        ..parsed
                    }
                }
                Err(e) => AppUpdateInfo {
                    current_version: current,
                    latest_version: None,
                    tag_name: None,
                    update_available: false,
                    is_dev_ahead: false,
                    release_name: None,
                    published_at: None,
                    changelog_md: None,
                    release_url: None,
                    installer_asset: None,
                    cli_version,
                    check_enabled,
                    from_cache: false,
                    checked_at: now_secs.to_string(),
                    error: Some(format!("Failed to parse GitHub release JSON: {e}")),
                },
            },
            Err(e) => AppUpdateInfo {
                current_version: current,
                latest_version: None,
                tag_name: None,
                update_available: false,
                is_dev_ahead: false,
                release_name: None,
                published_at: None,
                changelog_md: None,
                release_url: None,
                installer_asset: None,
                cli_version,
                check_enabled,
                from_cache: false,
                checked_at: now_secs.to_string(),
                error: Some(format!("Release check unavailable: {e}")),
            },
        };

        if info.error.is_none()
            && std::fs::create_dir_all(data_dir).is_ok()
            && let Ok(s) = serde_json::to_string_pretty(&info)
        {
            let tmp = cache_path.with_extension(format!("tmp.{}", std::process::id()));
            if std::fs::write(&tmp, s).is_ok() {
                let _ = std::fs::rename(&tmp, &cache_path);
            }
        }
        Ok(info)
    }

    /// Download, SHA-256 verify, backup, cleanly stop daemon, stage post-update handoff marker,
    /// and launch the native OS installer for a GitHub Release tag.
    pub fn install_app_update(&self, tag: &str) -> Result<AppUpdateInstallResult> {
        let clean_ver = sanitize_semver_tag(tag)
            .ok_or_else(|| anyhow::anyhow!("invalid release tag '{tag}'"))?;
        let canonical_tag = format!("v{clean_ver}");
        let data_dir = self.data_dir();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let (_, repo, _) = read_updates_config(data_dir);
        let mut steps: Vec<ReconcileStep> = Vec::new();

        let url = format!("https://api.github.com/repos/{repo}/releases/tags/{canonical_tag}");
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(std::time::Duration::from_secs(6))
            .timeout_read(std::time::Duration::from_secs(30))
            .build();
        let body: serde_json::Value = agent
            .get(&url)
            .set("User-Agent", &format!("kiroku-chronicle/{current}"))
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| anyhow::anyhow!("failed to fetch release {canonical_tag}: {e}"))?
            .into_json()
            .map_err(|e| anyhow::anyhow!("failed to parse release {canonical_tag}: {e}"))?;

        let rel = parse_github_release_json(&body, &repo, &current, None);

        // 1. Pre-update WAL-safe backup (best-effort if backup destinations are configured)
        match self.run_backup_now() {
            Ok(res) => steps.push(ReconcileStep {
                id: "backup".into(),
                label: "Pre-update WAL backup".into(),
                status: "ok".into(),
                detail: res.summary,
            }),
            Err(e) => steps.push(ReconcileStep {
                id: "backup".into(),
                label: "Pre-update WAL backup".into(),
                status: "skipped".into(),
                detail: format!("Skipped (DB still auto-snapshots before schema migrations): {e}"),
            }),
        }

        // If no desktop installer asset is attached to this release, open verified GitHub release page.
        let Some(asset) = rel.installer_asset.clone() else {
            let release_url = rel.release_url.clone().unwrap_or_else(|| {
                format!("https://github.com/{repo}/releases/tag/{canonical_tag}")
            });
            let opened = open_verified_github_url(&release_url).is_ok();
            steps.push(ReconcileStep {
                id: "release_page".into(),
                label: "Release installer package".into(),
                status: "warn".into(),
                detail: format!(
                    "No desktop installer asset attached to {canonical_tag} for this OS/arch yet; opened release page."
                ),
            });
            return Ok(AppUpdateInstallResult {
                ok: true,
                tag: canonical_tag,
                downloaded_path: None,
                sha256_verified: false,
                installer_launched: false,
                opened_release_page: opened,
                steps,
                summary: format!(
                    "Opened release page for v{clean_ver} (no native installer asset attached yet)."
                ),
            });
        };

        if !is_trusted_release_download_url(&asset.download_url, &repo, &canonical_tag, &asset.name)
        {
            anyhow::bail!(
                "refusing untrusted installer asset URL: {}",
                asset.download_url
            );
        }

        // 2. Download installer asset into <data_dir>/updates/<tag>/<asset.name>
        let updates_dir = data_dir.join("updates").join(&canonical_tag);
        std::fs::create_dir_all(&updates_dir)?;
        let safe_name = Path::new(&asset.name)
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| anyhow::anyhow!("invalid installer asset filename"))?;
        let dest = updates_dir.join(safe_name);
        let tmp = updates_dir.join(format!("{safe_name}.part"));

        let resp = agent
            .get(&asset.download_url)
            .set("User-Agent", &format!("kiroku-chronicle/{current}"))
            .call()
            .map_err(|e| anyhow::anyhow!("download failed for {safe_name}: {e}"))?;
        if !is_trusted_final_asset_url(resp.get_url(), &repo, &canonical_tag) {
            anyhow::bail!(
                "refusing installer redirect to untrusted host: {}",
                resp.get_url()
            );
        }
        let mut reader = resp.into_reader();
        let mut out_file = std::fs::File::create(&tmp)?;
        std::io::copy(&mut reader, &mut out_file)?;
        out_file.sync_all()?;
        drop(out_file);

        // 3. Fail-closed SHA-256 verification against the release SHA256SUMS manifest (CLI parity)
        let actual_sha = sha256_hex(&std::fs::read(&tmp)?);
        let Some(ref sums_url) = asset.sha256_url else {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!(
                "refusing to install {safe_name}: release {canonical_tag} is missing SHA256SUMS manifest"
            );
        };
        let sums_name = sums_url.rsplit('/').next().unwrap_or("");
        if !is_trusted_release_download_url(sums_url, &repo, &canonical_tag, sums_name) {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!("refusing untrusted SHA256SUMS URL: {sums_url}");
        }
        let sums_resp = agent
            .get(sums_url)
            .set("User-Agent", &format!("kiroku-chronicle/{current}"))
            .call()
            .map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                anyhow::anyhow!("failed to download SHA256SUMS: {e}")
            })?;
        if !is_trusted_final_asset_url(sums_resp.get_url(), &repo, &canonical_tag) {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!(
                "refusing SHA256SUMS redirect to untrusted host: {}",
                sums_resp.get_url()
            );
        }
        let sums_txt = sums_resp.into_string().map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            anyhow::anyhow!("invalid SHA256SUMS encoding: {e}")
        })?;
        let Some(expected) = find_expected_sha256(&sums_txt, safe_name) else {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!("SHA256SUMS manifest does not contain an entry for {safe_name}");
        };
        if !expected.eq_ignore_ascii_case(&actual_sha) {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!(
                "SHA-256 mismatch for {safe_name} (expected {expected}, got {actual_sha})"
            );
        }
        let sha_verified = true;
        std::fs::rename(&tmp, &dest)?;
        steps.push(ReconcileStep {
            id: "download".into(),
            label: format!("Download {safe_name}"),
            status: "ok".into(),
            detail: format!("SHA-256 verified ({}…)", &actual_sha[..12]),
        });

        // 4. Clean daemon stop + stage post-update handoff marker so next boot runs reconciliation
        if probe_daemon_live(data_dir).0 {
            let stopped = stop_running_daemon(data_dir);
            steps.push(ReconcileStep {
                id: "daemon_stop".into(),
                label: "Drain & stop daemon".into(),
                status: if stopped { "ok" } else { "warn" }.into(),
                detail: if stopped {
                    "Shared daemon drained and stopped cleanly.".into()
                } else {
                    "Shutdown sent; daemon finishing active work.".into()
                },
            });
        }

        let pending = serde_json::json!({
            "from_version": current,
            "to_version": clean_ver,
            "changelog_md": rel.changelog_md,
            "release_url": rel.release_url,
            "staged_at": now_unix_secs(),
        });
        let _ = std::fs::write(
            data_dir.join(".desktop_pending_update.json"),
            serde_json::to_string_pretty(&pending).unwrap_or_default(),
        );

        // 5. Launch native OS installer
        let launched = launch_os_installer(&dest).is_ok();
        steps.push(ReconcileStep {
            id: "launch_installer".into(),
            label: "Launch native installer".into(),
            status: if launched { "ok" } else { "warn" }.into(),
            detail: if launched {
                format!(
                    "Opened {} — complete installation and relaunch Kiroku Chronicle.",
                    dest.display()
                )
            } else {
                format!(
                    "Saved to {} — open manually to complete installation.",
                    dest.display()
                )
            },
        });

        Ok(AppUpdateInstallResult {
            ok: true,
            tag: canonical_tag,
            downloaded_path: Some(dest.to_string_lossy().to_string()),
            sha256_verified: sha_verified,
            installer_launched: launched,
            opened_release_page: false,
            steps,
            summary: format!(
                "Installer ready for v{clean_ver} — relaunch after install for post-update verification."
            ),
        })
    }

    /// Inspect whether Desktop just upgraded (or has a CLI/daemon version skew) and needs
    /// the rigorous post-update reconciliation pipeline.
    pub fn check_post_update_state(&self) -> Result<PostUpdateState> {
        let data_dir = self.data_dir();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let cli_version = detect_kiroku_cli_version(data_dir);
        let state_path = data_dir.join(".desktop_state.json");
        let pending_path = data_dir.join(".desktop_pending_update.json");

        let pending_json: Option<serde_json::Value> = std::fs::read_to_string(&pending_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());
        let state_json: Option<serde_json::Value> = std::fs::read_to_string(&state_path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());

        // Pending update handoff staged by installer & now running on new version
        if let Some(ref p) = pending_json {
            let from_v = p
                .get("from_version")
                .and_then(|v| v.as_str())
                .map(str::to_string);
            let to_v = p
                .get("to_version")
                .and_then(|v| v.as_str())
                .unwrap_or(&current);
            if !is_newer_semver(to_v, &current) {
                return Ok(PostUpdateState {
                    needs_reconcile: true,
                    reason: Some("post_install_upgrade".into()),
                    from_version: from_v,
                    to_version: current,
                    cli_version,
                    changelog_md: p
                        .get("changelog_md")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    release_url: p
                        .get("release_url")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                });
            }
        }

        if let Some(ref st) = state_json {
            let prev = st
                .get("last_reconciled_version")
                .or_else(|| st.get("last_seen_version"))
                .and_then(|v| v.as_str())
                .map(str::to_string);
            if let Some(ref prev_v) = prev
                && is_newer_semver(&current, prev_v)
            {
                let cached_notes =
                    std::fs::read_to_string(data_dir.join(".desktop_update_cache.json"))
                        .ok()
                        .and_then(|s| serde_json::from_str::<AppUpdateInfo>(&s).ok())
                        .filter(|c| c.latest_version.as_deref() == Some(current.as_str()));
                return Ok(PostUpdateState {
                    needs_reconcile: true,
                    reason: Some("version_upgraded".into()),
                    from_version: prev,
                    to_version: current,
                    cli_version,
                    changelog_md: cached_notes.as_ref().and_then(|c| c.changelog_md.clone()),
                    release_url: cached_notes.as_ref().and_then(|c| c.release_url.clone()),
                });
            }
        } else {
            // First-ever launch: seed state silently so new users aren't shown a post-update modal.
            let _ = write_desktop_state(data_dir, &current, false);
        }

        Ok(PostUpdateState {
            needs_reconcile: false,
            reason: None,
            from_version: state_json
                .as_ref()
                .and_then(|s| s.get("last_reconciled_version").and_then(|v| v.as_str()))
                .map(str::to_string),
            to_version: current,
            cli_version,
            changelog_md: None,
            release_url: None,
        })
    }

    /// Execute the full deterministic post-update reconciliation pipeline:
    /// 1. Daemon protocol/binary restart check
    /// 2. Store & schema health check (`kiroku doctor`)
    /// 3. Cryptographic hash-chain verification (`kiroku verify --skip-raw`)
    /// 4. Non-destructive harness skills, Hermes plugins & fenced protocol sync (`sync-harnesses --apply`)
    pub fn run_post_update_reconcile(&self) -> Result<PostUpdateReconcileResult> {
        let data_dir = self.data_dir();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let prev_state = self.check_post_update_state().ok();
        let from_version = prev_state.as_ref().and_then(|s| s.from_version.clone());
        let mut steps: Vec<ReconcileStep> = Vec::new();
        let mut forensic_diff: Option<String> = None;

        // 1. Daemon binary & live socket protocol reconciliation
        let (was_live, _) = probe_daemon_live(data_dir);
        let (reloaded, pid, warn) = reload_daemon_after_config_save(data_dir);
        steps.push(ReconcileStep {
            id: "daemon".into(),
            label: "Daemon binary & live IPC socket".into(),
            status: if reloaded { "ok" } else { "warn" }.into(),
            detail: if reloaded {
                format!(
                    "{} cleanly on latest binary{}.",
                    if was_live { "Restarted" } else { "Started" },
                    pid.as_deref()
                        .map(|p| format!(" (PID {p})"))
                        .unwrap_or_default()
                )
            } else {
                warn.unwrap_or_else(|| "Daemon did not confirm readiness.".into())
            },
        });

        // 2. Store, schema migration & ONNX health (`kiroku doctor`)
        match self.run_doctor() {
            Ok(doc) => steps.push(ReconcileStep {
                id: "doctor".into(),
                label: "Store, schema & ONNX health".into(),
                status: if doc.ok { "ok" } else { "warn" }.into(),
                detail: summarize_doctor_output(doc.detail.as_deref().unwrap_or(&doc.summary)),
            }),
            Err(e) => steps.push(ReconcileStep {
                id: "doctor".into(),
                label: "Store, schema & ONNX health".into(),
                status: "error".into(),
                detail: e.to_string(),
            }),
        }

        // 3. Cryptographic integrity chain verification (strictly read-only!)
        match self.run_chain_verify(true) {
            Ok(v) => {
                if !v.ok {
                    forensic_diff = v.forensic_diff.clone();
                }
                steps.push(ReconcileStep {
                    id: "integrity".into(),
                    label: "Cryptographic seal chains".into(),
                    status: if v.ok { "ok" } else { "error" }.into(),
                    detail: if v.ok {
                        format!(
                            "Verified 0 anomalies across {} sealed scope(s).",
                            v.scopes_verified
                        )
                    } else {
                        format!(
                            "ANOMALY: {} integrity issue(s) across {} scopes — inspect forensic diff!",
                            v.anomaly_count, v.scopes_verified
                        )
                    },
                });
            }
            Err(e) => steps.push(ReconcileStep {
                id: "integrity".into(),
                label: "Cryptographic seal chains".into(),
                status: "error".into(),
                detail: e.to_string(),
            }),
        }

        // 4. Harness skills, Hermes MemoryProvider plugins & fenced protocol blocks
        match self.run_sync_harnesses(true) {
            Ok(sync) => steps.push(ReconcileStep {
                id: "harnesses".into(),
                label: "Harness skills, plugins & protocol".into(),
                status: if sync.ok { "ok" } else { "warn" }.into(),
                detail: summarize_sync_harnesses_output(
                    sync.detail.as_deref().unwrap_or(&sync.summary),
                ),
            }),
            Err(e) => steps.push(ReconcileStep {
                id: "harnesses".into(),
                label: "Harness skills, plugins & protocol".into(),
                status: "warn".into(),
                detail: e.to_string(),
            }),
        }

        let all_ok = steps.iter().all(|s| s.status != "error");
        let _ = write_desktop_state(data_dir, &current, true);
        let _ = std::fs::remove_file(data_dir.join(".desktop_pending_update.json"));

        Ok(PostUpdateReconcileResult {
            ok: all_ok,
            from_version,
            to_version: current.clone(),
            steps,
            forensic_diff,
            summary: if all_ok {
                format!("Post-update reconciliation complete for v{current} ✓")
            } else {
                format!("Post-update reconciliation for v{current} completed with attention items")
            },
        })
    }

    pub fn acknowledge_post_update(&self) -> Result<()> {
        let data_dir = self.data_dir();
        let current = env!("CARGO_PKG_VERSION");
        write_desktop_state(data_dir, current, true)?;
        let _ = std::fs::remove_file(data_dir.join(".desktop_pending_update.json"));
        Ok(())
    }
}

fn summarize_doctor_output(raw: &str) -> String {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.lines().take(3).collect::<Vec<_>>().join(" · ");
    };
    let mut parts: Vec<String> = Vec::new();
    let db_ok = v
        .pointer("/database/integrity_check")
        .and_then(|x| x.as_str())
        .unwrap_or("ok");
    let schema = v
        .pointer("/database/schema_version")
        .or_else(|| v.pointer("/database/binary_supports_schema"))
        .and_then(|x| x.as_u64());
    parts.push(match schema {
        Some(sv) => format!("SQLite {db_ok} (v{sv})"),
        None => format!("SQLite {db_ok}"),
    });
    if let Some(miss) = v
        .pointer("/database/missing_embeddings")
        .and_then(|x| x.as_object())
    {
        let total_miss: u64 = miss.values().filter_map(|x| x.as_u64()).sum();
        parts.push(if total_miss == 0 {
            "embeddings 100%".into()
        } else {
            format!("{total_miss} missing embeddings")
        });
    }
    if let Some(chron) = v.pointer("/backups/chronicle").and_then(|x| x.as_object())
        && !chron.is_empty()
    {
        let mounted = chron
            .values()
            .filter(|b| b.get("currently_mounted").and_then(|x| x.as_bool()) == Some(true))
            .count();
        parts.push(format!("{mounted}/{} backup drives online", chron.len()));
    }
    if let Some(vaults) = v
        .pointer("/backups/offsite_vault")
        .and_then(|x| x.as_object())
        && !vaults.is_empty()
    {
        let ok_v = vaults
            .values()
            .filter(|x| x.get("last_status").and_then(|s| s.as_str()) == Some("ok"))
            .count();
        parts.push(format!("vault {ok_v}/{} ok", vaults.len()));
    }
    if let Some(pid) = v.pointer("/daemon/pid").and_then(|x| x.as_str()) {
        let mode = v
            .pointer("/daemon/socket_mode")
            .and_then(|x| x.as_str())
            .map(|m| format!(" · {m}"))
            .unwrap_or_default();
        parts.push(format!("daemon PID {pid}{mode}"));
    }
    let mut line = parts.join(" · ");
    if let Some(warns) = v.get("warnings").and_then(|x| x.as_array()) {
        let w_items: Vec<&str> = warns.iter().filter_map(|x| x.as_str()).take(3).collect();
        if !w_items.is_empty() {
            line.push_str(&format!("\nWarnings: {}", w_items.join("; ")));
        }
    }
    line
}

fn summarize_sync_harnesses_output(raw: &str) -> String {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(raw) else {
        return raw.lines().take(3).collect::<Vec<_>>().join(" · ");
    };
    let up_to_date = v
        .get("up_to_date_count")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let updated = v.get("updated_count").and_then(|x| x.as_u64()).unwrap_or(0);
    let outdated = v
        .get("outdated_count")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);
    let customized = v
        .get("customized_count")
        .and_then(|x| x.as_u64())
        .unwrap_or(0);

    let mut parts = vec![format!("{up_to_date} up to date")];
    if updated > 0 {
        parts.push(format!("{updated} updated"));
    }
    if outdated > 0 {
        parts.push(format!("{outdated} outdated"));
    }
    if customized > 0 {
        let names: Vec<String> = v
            .get("targets")
            .and_then(|x| x.as_array())
            .map(|arr| {
                arr.iter()
                    .filter(|t| t.get("status").and_then(|s| s.as_str()) == Some("customized"))
                    .filter_map(|t| {
                        t.get("harness")
                            .and_then(|h| h.as_str())
                            .map(str::to_string)
                    })
                    .collect()
            })
            .unwrap_or_default();
        if names.is_empty() {
            parts.push(format!("{customized} customized preserved"));
        } else {
            parts.push(format!(
                "{customized} customized preserved ({})",
                names.join(", ")
            ));
        }
    }
    parts.join(" · ")
}

fn now_unix_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn write_desktop_state(data_dir: &Path, version: &str, reconciled: bool) -> Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join(".desktop_state.json");
    let mut obj = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s).ok())
        .unwrap_or_default();
    obj.insert("last_seen_version".into(), serde_json::json!(version));
    if reconciled {
        obj.insert("last_reconciled_version".into(), serde_json::json!(version));
        obj.insert(
            "last_reconciled_at".into(),
            serde_json::json!(now_unix_secs()),
        );
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(&obj)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn read_updates_config(data_dir: &Path) -> (bool, String, u64) {
    let mut enabled = true;
    let mut repo = "GBMilady/kiroku".to_string();
    let mut interval_hours = 24u64;
    if let Ok(raw) = std::fs::read_to_string(data_dir.join("config.toml"))
        && let Ok(val) = toml::from_str::<toml::Value>(&raw)
        && let Some(u) = val.get("updates").and_then(|v| v.as_table())
    {
        if let Some(b) = u.get("check_enabled").and_then(|v| v.as_bool()) {
            enabled = b;
        }
        if let Some(h) = u.get("check_interval_hours").and_then(|v| v.as_integer()) {
            interval_hours = h.clamp(1, 168) as u64;
        }
        if let Some(r) = u.get("repo").and_then(|v| v.as_str())
            && let Some(clean) = sanitize_github_repo_slug(r)
        {
            repo = clean;
        }
    }
    (enabled, repo, interval_hours)
}

fn sanitize_github_repo_slug(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_matches('/');
    let mut parts = trimmed.split('/');
    let owner = parts.next()?;
    let name = parts.next()?;
    if parts.next().is_some() || !is_safe_slug(owner) || !is_safe_slug(name) {
        return None;
    }
    Some(format!("{owner}/{name}"))
}

fn sanitize_semver_tag(raw: &str) -> Option<String> {
    let s = raw.trim().trim_start_matches(['v', 'V']);
    if s.is_empty() || s.len() > 48 {
        return None;
    }
    if !s
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        return None;
    }
    let core = s.split(['-', '+']).next().unwrap_or("");
    let nums: Vec<u64> = core
        .split('.')
        .map(|p| p.parse::<u64>().ok())
        .collect::<Option<Vec<_>>>()?;
    if nums.len() < 2 {
        return None;
    }
    Some(s.to_string())
}

fn parse_semver_tuple(v: &str) -> Option<(u64, u64, u64, bool)> {
    let clean = v.trim().trim_start_matches(['v', 'V']);
    let (core, has_pre) = match clean.split_once('-') {
        Some((c, _)) => (c, true),
        None => (clean.split('+').next().unwrap_or(clean), false),
    };
    let mut it = core.split('.');
    let maj = it.next()?.parse::<u64>().ok()?;
    let min = it.next()?.parse::<u64>().ok()?;
    let pat = it.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    Some((maj, min, pat, has_pre))
}

fn is_newer_semver(candidate: &str, current: &str) -> bool {
    let (Some((a1, a2, a3, a_pre)), Some((b1, b2, b3, b_pre))) =
        (parse_semver_tuple(candidate), parse_semver_tuple(current))
    else {
        return false;
    };
    if (a1, a2, a3) != (b1, b2, b3) {
        return (a1, a2, a3) > (b1, b2, b3);
    }
    // Stable release (false) beats prerelease (true) of same major.minor.patch
    !a_pre && b_pre
}

fn detect_kiroku_cli_version(data_dir: &Path) -> Option<String> {
    let bin = locate_kiroku_binary(data_dir)?;
    let out = std::process::Command::new(bin)
        .arg("--version")
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    s.split_whitespace().find_map(sanitize_semver_tag)
}

fn is_trusted_github_asset_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn is_trusted_release_download_url(
    url: &str,
    safe_repo: &str,
    tag: &str,
    asset_name: &str,
) -> bool {
    if asset_name.is_empty()
        || asset_name.contains('/')
        || asset_name.contains('\\')
        || asset_name.contains("..")
    {
        return false;
    }
    let expected = format!("https://github.com/{safe_repo}/releases/download/{tag}/{asset_name}");
    url == expected
}

fn is_trusted_final_asset_url(url: &str, safe_repo: &str, tag: &str) -> bool {
    let gh_prefix = format!("https://github.com/{safe_repo}/releases/download/{tag}/");
    url.starts_with(&gh_prefix)
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn find_expected_sha256(sums_text: &str, filename: &str) -> Option<String> {
    for line in sums_text.lines() {
        let mut parts = line.split_whitespace();
        let hash = parts.next()?;
        let name = parts.next()?.trim_start_matches('*');
        if name == filename && hash.len() == 64 && hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn select_platform_installer_asset(assets: &[serde_json::Value]) -> Option<UpdateAssetInfo> {
    let sha_url = assets.iter().find_map(|a| {
        let name = a.get("name")?.as_str()?;
        if name.eq_ignore_ascii_case("SHA256SUMS") || name.eq_ignore_ascii_case("SHA256SUMS.txt") {
            a.get("browser_download_url")
                .and_then(|v| v.as_str())
                .map(str::to_string)
        } else {
            None
        }
    });

    let arch_hints: &[&str] = if cfg!(target_arch = "aarch64") {
        &["aarch64", "arm64", "universal"]
    } else {
        &["x86_64", "x64", "amd64", "universal"]
    };

    let mut best: Option<(i32, UpdateAssetInfo)> = None;
    for a in assets {
        let Some(name) = a.get("name").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(dl) = a.get("browser_download_url").and_then(|v| v.as_str()) else {
            continue;
        };
        if !is_trusted_github_asset_url(dl) {
            continue;
        }
        let lc = name.to_ascii_lowercase();
        let score: Option<i32> = if cfg!(target_os = "macos") {
            if lc.ends_with(".dmg") {
                Some(if arch_hints.iter().any(|h| lc.contains(h)) {
                    100
                } else {
                    70
                })
            } else {
                None
            }
        } else if cfg!(target_os = "windows") {
            if lc.ends_with(".msi") {
                Some(if arch_hints.iter().any(|h| lc.contains(h)) {
                    100
                } else {
                    80
                })
            } else if lc.ends_with("-setup.exe") || lc.ends_with(".exe") {
                Some(if arch_hints.iter().any(|h| lc.contains(h)) {
                    90
                } else {
                    65
                })
            } else {
                None
            }
        } else if cfg!(target_os = "linux") {
            if lc.ends_with(".appimage") {
                Some(if arch_hints.iter().any(|h| lc.contains(h)) {
                    100
                } else {
                    75
                })
            } else if lc.ends_with(".deb") {
                Some(if arch_hints.iter().any(|h| lc.contains(h)) {
                    85
                } else {
                    60
                })
            } else {
                None
            }
        } else {
            None
        };
        if let Some(sc) = score {
            let candidate = UpdateAssetInfo {
                name: name.to_string(),
                download_url: dl.to_string(),
                size_bytes: a.get("size").and_then(|v| v.as_u64()).unwrap_or(0),
                sha256_url: sha_url.clone(),
            };
            if best.as_ref().is_none_or(|(b, _)| sc > *b) {
                best = Some((sc, candidate));
            }
        }
    }
    best.map(|(_, info)| info)
}

fn parse_github_release_json(
    body: &serde_json::Value,
    repo: &str,
    current: &str,
    cli_version: Option<String>,
) -> AppUpdateInfo {
    let raw_tag = body.get("tag_name").and_then(|v| v.as_str()).unwrap_or("");
    let latest = sanitize_semver_tag(raw_tag);
    let tag_name = latest.as_ref().map(|v| format!("v{v}"));
    let release_url = tag_name
        .as_ref()
        .map(|t| format!("https://github.com/{repo}/releases/tag/{t}"));
    let update_available = latest
        .as_deref()
        .is_some_and(|l| is_newer_semver(l, current));
    let is_dev_ahead = latest
        .as_deref()
        .is_some_and(|l| is_newer_semver(current, l));
    let assets = body
        .get("assets")
        .and_then(|v| v.as_array())
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let installer_asset = select_platform_installer_asset(assets);

    AppUpdateInfo {
        current_version: current.to_string(),
        latest_version: latest,
        tag_name,
        update_available,
        is_dev_ahead,
        release_name: body
            .get("name")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        published_at: body
            .get("published_at")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        changelog_md: body
            .get("body")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        release_url,
        installer_asset,
        cli_version,
        check_enabled: true,
        from_cache: false,
        checked_at: now_unix_secs().to_string(),
        error: None,
    }
}

pub fn open_verified_github_url(url: &str) -> Result<()> {
    if !url.starts_with("https://github.com/") {
        anyhow::bail!("refusing to open non-GitHub URL");
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::process::Command::new("xdg-open").arg(url).spawn()?;
    }
    Ok(())
}

fn launch_os_installer(path: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(path).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", ""])
            .arg(path)
            .spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::fs::PermissionsExt;
        if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("appimage"))
        {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755));
        }
        std::process::Command::new("xdg-open").arg(path).spawn()?;
    }
    Ok(())
}

/// Long-running background live event bridge:
/// - On Unix, subscribes directly to the live daemon Unix socket (`daemon/subscribe`) for instant
///   push notifications on every chronicle write, watcher tick, or sleep cycle.
/// - When the daemon is offline (or on Windows without Unix sockets), monitors `chronicle.db` / `-wal`
///   and daemon availability until the socket returns.
pub fn run_live_event_loop<F>(
    data_dir: PathBuf,
    db_path: PathBuf,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    mut on_event: F,
) where
    F: FnMut(LiveEvent),
{
    use std::sync::atomic::Ordering;
    use std::time::{Duration, UNIX_EPOCH};

    let file_sig = |p: &Path| -> (u64, u64) {
        std::fs::metadata(p)
            .map(|m| {
                let mt = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                (mt, m.len())
            })
            .unwrap_or((0, 0))
    };

    let wal_path = PathBuf::from(format!("{}-wal", db_path.display()));
    let mut last_fs_sig = (file_sig(&db_path), file_sig(&wal_path));
    let mut last_online: Option<bool> = None;
    let mut local_rev: u64 = 0;

    while !stop.load(Ordering::SeqCst) {
        #[cfg(unix)]
        {
            use std::io::{BufRead, BufReader, Write};
            use std::os::unix::net::UnixStream;

            let mut connected = false;
            for sock in daemon_socket_candidates(&data_dir) {
                if !sock.exists() {
                    continue;
                }
                if let Ok(mut stream) = UnixStream::connect(&sock) {
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
                    let req = r#"{"default_agent_id":"default","thread_id":null,"request":{"jsonrpc":"2.0","id":0,"method":"daemon/subscribe"}}"#;
                    if stream.write_all(req.as_bytes()).is_ok()
                        && stream.write_all(b"\n").is_ok()
                        && stream.flush().is_ok()
                    {
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).map(|n| n > 0).unwrap_or(false)
                            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&line)
                            && val.get("event").and_then(|v| v.as_str()) == Some("subscribed")
                        {
                            connected = true;
                            let pid = val
                                .get("pid")
                                .and_then(|v| v.as_u64())
                                .map(|p| p.to_string());
                            let rev = val.get("rev").and_then(|v| v.as_u64()).unwrap_or(0);
                            if last_online != Some(true) {
                                last_online = Some(true);
                                on_event(LiveEvent {
                                    kind: "daemon_status".to_string(),
                                    rev,
                                    source: "daemon_socket".to_string(),
                                    daemon_online: true,
                                    daemon_pid: pid.clone(),
                                });
                            }
                            while !stop.load(Ordering::SeqCst) {
                                line.clear();
                                match reader.read_line(&mut line) {
                                    Ok(0) => break,
                                    Ok(_) => {
                                        if let Ok(ev) =
                                            serde_json::from_str::<serde_json::Value>(&line)
                                            && ev.get("event").and_then(|v| v.as_str())
                                                == Some("chronicle_changed")
                                        {
                                            let ev_rev =
                                                ev.get("rev").and_then(|v| v.as_u64()).unwrap_or(0);
                                            let ev_pid = ev
                                                .get("pid")
                                                .and_then(|v| v.as_u64())
                                                .map(|p| p.to_string())
                                                .or_else(|| pid.clone());
                                            last_fs_sig = (file_sig(&db_path), file_sig(&wal_path));
                                            on_event(LiveEvent {
                                                kind: "chronicle_changed".to_string(),
                                                rev: ev_rev,
                                                source: "daemon_socket".to_string(),
                                                daemon_online: true,
                                                daemon_pid: ev_pid,
                                            });
                                        }
                                    }
                                    Err(e)
                                        if matches!(
                                            e.kind(),
                                            std::io::ErrorKind::WouldBlock
                                                | std::io::ErrorKind::TimedOut
                                        ) =>
                                    {
                                        // Heartbeat timeout check: verify daemon is still live
                                        if !probe_daemon_live(&data_dir).0 {
                                            break;
                                        }
                                    }
                                    Err(_) => break,
                                }
                            }
                            break;
                        }
                    }
                }
            }
            if connected {
                // Socket disconnected (daemon restarted/stopped) — brief pause before re-probing.
                std::thread::sleep(Duration::from_millis(600));
                continue;
            }
        }

        // Daemon offline or non-Unix (Windows): emit status transitions + file-level changes.
        let (online, pid) = probe_daemon_live(&data_dir);
        if last_online != Some(online) {
            last_online = Some(online);
            on_event(LiveEvent {
                kind: "daemon_status".to_string(),
                rev: local_rev,
                source: "poll".to_string(),
                daemon_online: online,
                daemon_pid: pid.clone(),
            });
        }
        let cur_sig = (file_sig(&db_path), file_sig(&wal_path));
        if cur_sig != last_fs_sig {
            last_fs_sig = cur_sig;
            local_rev += 1;
            on_event(LiveEvent {
                kind: "chronicle_changed".to_string(),
                rev: local_rev,
                source: "wal_watch".to_string(),
                daemon_online: online,
                daemon_pid: pid,
            });
        }
        for _ in 0..8 {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

fn require_kiroku_binary(data_dir: &Path) -> Result<PathBuf> {
    locate_kiroku_binary(data_dir).ok_or_else(|| {
        anyhow::anyhow!(
            "kiroku server binary not found (checked {}/bin, ~/.local/bin, PATH)",
            data_dir.parent().unwrap_or(data_dir).display()
        )
    })
}

fn is_safe_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn strip_thinking_effort_suffix(model: &str) -> &str {
    const SUFFIXES: &[&str] = &[
        "-xhigh",
        "-high",
        "-medium",
        "-med",
        "-low",
        "-minimal",
        "-max",
        "-thinking",
        ":thinking",
        "-reasoning",
        ":reasoning",
    ];
    let mut cur = model.trim();
    for _ in 0..2 {
        let lc = cur.to_ascii_lowercase();
        let mut stripped = false;
        for suf in SUFFIXES {
            if lc.ends_with(suf) && cur.len() > suf.len() {
                let candidate = cur[..cur.len() - suf.len()].trim_end_matches(['-', ':', ' ']);
                if candidate.chars().any(|c| c.is_ascii_alphanumeric()) {
                    cur = candidate;
                    stripped = true;
                    break;
                }
            }
        }
        if !stripped {
            break;
        }
    }
    cur
}

fn cli_error_detail(out: &std::process::Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !stderr.is_empty() {
        stderr
    } else {
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

fn summarize_sync_markdown_output(stdout: &str) -> String {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(stdout) else {
        return "Markdown mirror synced".to_string();
    };
    let obj = val.get("synced").unwrap_or(&val);
    let disabled = obj.get("enabled").and_then(|v| v.as_bool()) == Some(false)
        || obj.get("disabled").and_then(|v| v.as_bool()) == Some(true);
    let pruned = obj
        .get("pruned")
        .or_else(|| obj.get("pruned_files"))
        .or_else(|| obj.get("removed"))
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_array().map(|a| a.len() as u64))
                .or_else(|| {
                    v.as_object()
                        .map(|m| m.values().filter_map(|x| x.as_u64()).sum())
                })
        });
    if disabled {
        return match pruned {
            Some(p) => format!(
                "Markdown mirror disabled · pruned {p} file{}",
                if p == 1 { "" } else { "s" }
            ),
            None => "Markdown mirror disabled".to_string(),
        };
    }
    let mut parts = Vec::new();
    if let Some(n) = obj.get("episodes").and_then(|v| v.as_u64()) {
        parts.push(format!("{n} episodes"));
    }
    if let Some(n) = obj.get("chapters").and_then(|v| v.as_u64()) {
        parts.push(format!("{n} chapters"));
    }
    if let Some(n) = obj.get("core_scopes").and_then(|v| v.as_u64()) {
        parts.push(format!("{n} core"));
    }
    if let Some(n) = obj.get("facts").and_then(|v| v.as_u64()) {
        parts.push(format!("{n} facts"));
    }
    match (parts.is_empty(), pruned) {
        (false, Some(p)) => format!("Markdown synced: {} · pruned {p}", parts.join(", ")),
        (false, None) => format!("Markdown synced: {}", parts.join(", ")),
        (true, Some(p)) => format!(
            "Markdown mirror synced · pruned {p} file{}",
            if p == 1 { "" } else { "s" }
        ),
        (true, None) => "Markdown mirror synced".to_string(),
    }
}

fn load_existing_backfill_prompts(data_dir: &Path) -> Vec<BackfillPromptItem> {
    let prompts_dir = data_dir.join("extracted").join("backfill_prompts");
    let digests_dir = data_dir.join("extracted").join("backfill_digests");
    let Ok(entries) = std::fs::read_dir(&prompts_dir) else {
        return Vec::new();
    };
    let mut out: Vec<BackfillPromptItem> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?;
            let lineage = name.strip_suffix("_backfill.md")?.to_string();
            let prompt_text = std::fs::read_to_string(&p).ok()?;
            let digest_candidate = digests_dir.join(format!("{lineage}_digest.md"));
            let digest_path = digest_candidate
                .is_file()
                .then(|| digest_candidate.to_string_lossy().into_owned());
            Some(BackfillPromptItem {
                lineage,
                prompt_path: p.to_string_lossy().into_owned(),
                digest_path,
                prompt_text,
                turns: 0,
            })
        })
        .collect();
    out.sort_by(|a, b| a.lineage.cmp(&b.lineage));
    out
}

fn format_config_path_with_home(path: &Path, home: Option<&Path>, is_unix: bool) -> String {
    if is_unix
        && let Some(home_path) = home.filter(|h| !h.as_os_str().is_empty())
        && let Ok(rel) = path.strip_prefix(home_path)
    {
        return if rel.as_os_str().is_empty() {
            "~".to_string()
        } else {
            format!("~/{}", rel.display())
        };
    }
    path.display().to_string()
}

fn format_config_path_display(path: &Path) -> String {
    let home = std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from);
    format_config_path_with_home(path, home.as_deref(), cfg!(unix))
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn short_sha(s: &str) -> &str {
    if s.is_empty() {
        "<absent>"
    } else {
        &s[..s.len().min(12)]
    }
}

fn write_private_atomic(target: &Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write as _;
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let name = target
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("config.toml");
    let tmp = parent.join(format!(".{name}.tmp.{}.{nanos}", std::process::id()));

    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let write_res = (|| -> Result<()> {
        let mut f = opts
            .open(&tmp)
            .with_context(|| format!("failed to create temp file {}", tmp.display()))?;
        f.write_all(bytes)?;
        f.sync_all()?;
        Ok(())
    })();
    if let Err(e) = write_res {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    if let Err(e) = std::fs::rename(&tmp, target) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("failed to replace {}", target.display()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(target, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

fn ensure_table<'a>(
    doc: &'a mut toml_edit::DocumentMut,
    section: &str,
) -> &'a mut toml_edit::Table {
    if !doc.contains_key(section) || !doc[section].is_table() {
        let mut t = toml_edit::Table::new();
        t.set_implicit(false);
        doc[section] = toml_edit::Item::Table(t);
    }
    doc[section]
        .as_table_mut()
        .expect("section table ensured above")
}

fn default_hmac_key_path_display() -> String {
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata)
                .join("kiroku")
                .join("hmac.key")
                .display()
                .to_string();
        }
        "%APPDATA%\\kiroku\\hmac.key".to_string()
    }
    #[cfg(not(windows))]
    {
        "~/.config/kiroku/hmac.key".to_string()
    }
}

fn is_tailscale_cgnat_ipv4(ip: &str) -> bool {
    let Ok(addr) = ip.trim().parse::<std::net::Ipv4Addr>() else {
        return false;
    };
    let o = addr.octets();
    o[0] == 100 && (o[1] & 0xC0) == 64
}

fn parse_tailscale_status_json(raw: &str) -> Option<TailscaleStatus> {
    let val: serde_json::Value = serde_json::from_str(raw).ok()?;
    let state = val
        .get("BackendState")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let running = state.eq_ignore_ascii_case("Running");
    let ipv4 = val
        .pointer("/Self/TailscaleIPs")
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str())
                .find(|ip| is_tailscale_cgnat_ipv4(ip))
                .map(|s| s.to_string())
        });
    let dns_name = val
        .pointer("/Self/DNSName")
        .and_then(|v| v.as_str())
        .map(|s| s.trim_end_matches('.').to_string())
        .filter(|s| !s.is_empty());
    let tailnet_name = val
        .pointer("/CurrentTailnet/Name")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Some(TailscaleStatus {
        installed: true,
        running,
        ipv4,
        dns_name,
        tailnet_name,
    })
}

fn detect_tailscale_status() -> TailscaleStatus {
    let candidates: &[&str] = &[
        "tailscale",
        "/Applications/Tailscale.app/Contents/MacOS/Tailscale",
        "/opt/homebrew/bin/tailscale",
        "/usr/local/bin/tailscale",
    ];
    for bin in candidates {
        let out = std::process::Command::new(bin)
            .args(["status", "--json"])
            .output();
        if let Ok(o) = out {
            if o.status.success() {
                if let Some(st) = parse_tailscale_status_json(&String::from_utf8_lossy(&o.stdout)) {
                    return st;
                }
            } else {
                let ip_out = std::process::Command::new(bin).args(["ip", "-4"]).output();
                if let Ok(io) = ip_out
                    && io.status.success()
                {
                    let ip = String::from_utf8_lossy(&io.stdout)
                        .lines()
                        .map(str::trim)
                        .find(|l| is_tailscale_cgnat_ipv4(l))
                        .map(|s| s.to_string());
                    if ip.is_some() {
                        return TailscaleStatus {
                            installed: true,
                            running: true,
                            ipv4: ip,
                            dns_name: None,
                            tailnet_name: None,
                        };
                    }
                }
                return TailscaleStatus {
                    installed: true,
                    running: false,
                    ipv4: None,
                    dns_name: None,
                    tailnet_name: None,
                };
            }
        }
    }

    #[cfg(unix)]
    if let Ok(o) = std::process::Command::new("ifconfig").output()
        && o.status.success()
    {
        let text = String::from_utf8_lossy(&o.stdout);
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("inet ")
                && let Some(ip) = rest.split_whitespace().next()
                && is_tailscale_cgnat_ipv4(ip)
            {
                return TailscaleStatus {
                    installed: true,
                    running: true,
                    ipv4: Some(ip.to_string()),
                    dns_name: None,
                    tailnet_name: None,
                };
            }
        }
    }

    TailscaleStatus {
        installed: false,
        running: false,
        ipv4: None,
        dns_name: None,
        tailnet_name: None,
    }
}

fn copy_secret_to_os_clipboard(secret: &str) -> Result<()> {
    use std::io::Write;
    use std::process::{Command, Stdio};

    #[cfg(target_os = "macos")]
    let attempts: &[(&str, &[&str])] = &[("pbcopy", &[])];
    #[cfg(target_os = "windows")]
    let attempts: &[(&str, &[&str])] = &[("clip", &[])];
    #[cfg(all(unix, not(target_os = "macos")))]
    let attempts: &[(&str, &[&str])] = &[
        ("wl-copy", &[]),
        ("xclip", &["-selection", "clipboard"]),
        ("xsel", &["--clipboard", "--input"]),
    ];

    for (bin, args) in attempts {
        if let Ok(mut child) = Command::new(bin)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(secret.as_bytes());
            }
            if child.wait().map(|s| s.success()).unwrap_or(false) {
                return Ok(());
            }
        }
    }
    anyhow::bail!("Could not access system clipboard utility")
}

fn clear_os_clipboard_if_matches(expected: &str) {
    #[cfg(unix)]
    use std::process::Command;

    #[cfg(target_os = "macos")]
    let current = Command::new("pbpaste")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string());
    #[cfg(all(unix, not(target_os = "macos")))]
    let current = Command::new("wl-paste")
        .arg("-n")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .or_else(|| {
            Command::new("xclip")
                .args(["-o", "-selection", "clipboard"])
                .output()
                .ok()
                .filter(|o| o.status.success())
        })
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string());
    #[cfg(target_os = "windows")]
    let current: Option<String> = Some(expected.to_string());

    if current.as_deref() == Some(expected) {
        let _ = copy_secret_to_os_clipboard("");
    }
}

fn resolve_lexical_canonical(path: &Path) -> Result<PathBuf> {
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let mut cur = path.to_path_buf();
    loop {
        if cur.exists() {
            let mut base = std::fs::canonicalize(&cur).unwrap_or(cur);
            for part in tail.into_iter().rev() {
                if part == ".." {
                    anyhow::bail!("HMAC key path cannot contain parent traversal (`..`)");
                }
                base.push(part);
            }
            return Ok(base);
        }
        let Some(name) = cur.file_name() else {
            return Ok(path.to_path_buf());
        };
        if name == ".." {
            anyhow::bail!("HMAC key path cannot contain parent traversal (`..`)");
        }
        tail.push(name.to_os_string());
        if !cur.pop() {
            return Ok(path.to_path_buf());
        }
    }
}

fn validate_safe_hmac_key_path(
    resolved_key: &Path,
    data_dir: &Path,
    cfg: &RedactedConfigSnapshot,
    home: Option<&Path>,
) -> Result<()> {
    let check_forbidden_root = |label: &str, raw_root: &Path| -> Result<()> {
        let root = std::fs::canonicalize(raw_root).unwrap_or_else(|_| raw_root.to_path_buf());
        if resolved_key == root || resolved_key.starts_with(&root) {
            anyhow::bail!(
                "Refusing to place HMAC key inside {label} ({}) — key must live outside data, backup, and vault directories.",
                root.display()
            );
        }
        Ok(())
    };

    check_forbidden_root("<data_dir>", data_dir)?;
    for d in &cfg.backup_dests_configured {
        let p = expand_tilde_path(d, home);
        check_forbidden_root("backup destination", &p)?;
    }
    for d in &cfg.backup_transcript_dests {
        let p = expand_tilde_path(d, home);
        check_forbidden_root("transcript backup destination", &p)?;
    }
    if let Some(ref v) = cfg.backup_vault_dir {
        let p = expand_tilde_path(v, home);
        check_forbidden_root("Git vault directory", &p)?;
    }
    for ancestor in resolved_key.ancestors().skip(1) {
        if ancestor.join(".git").exists() {
            anyhow::bail!(
                "Refusing to place HMAC key inside a Git repository ({}) — secret key material must never live inside a git worktree.",
                ancestor.display()
            );
        }
    }
    Ok(())
}

fn write_new_restricted_key_file(path: &Path, content: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("failed to create key file {}", path.display()))?;
    f.write_all(content)
        .with_context(|| format!("failed to write key file {}", path.display()))?;
    f.sync_all()
        .with_context(|| format!("failed to fsync key file {}", path.display()))?;
    enforce_restricted_key_perms(path)?;
    Ok(())
}

fn enforce_restricted_key_perms(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("failed to chmod 0600 {}", path.display()))?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

fn normalize_core_shared_writers(entries: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for raw in entries {
        let norm = raw.trim().to_ascii_lowercase();
        if norm.is_empty() || norm == "group" || norm == "user" {
            continue;
        }
        if seen.insert(norm.clone()) {
            out.push(norm);
        }
    }
    out
}

fn json_to_str_array(val: &serde_json::Value, field: &str) -> Result<toml_edit::Array> {
    let arr = val
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("{field} must be a list of strings"))?;
    let mut out = toml_edit::Array::new();
    for item in arr {
        let s = item
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("{field} entries must be strings"))?;
        out.push(s);
    }
    Ok(out)
}

fn json_as_i64(val: &serde_json::Value, field: &str) -> Result<i64> {
    val.as_i64()
        .ok_or_else(|| anyhow::anyhow!("{field} must be an integer"))
}

fn json_as_f64(val: &serde_json::Value, field: &str) -> Result<f64> {
    val.as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| anyhow::anyhow!("{field} must be a finite number"))
}

fn json_as_bool(val: &serde_json::Value, field: &str) -> Result<bool> {
    val.as_bool()
        .ok_or_else(|| anyhow::anyhow!("{field} must be a boolean"))
}

fn json_as_str<'a>(val: &'a serde_json::Value, field: &str) -> Result<&'a str> {
    val.as_str()
        .ok_or_else(|| anyhow::anyhow!("{field} must be a string"))
}

fn apply_validated_config_change(
    doc: &mut toml_edit::DocumentMut,
    ch: &ConfigChange,
) -> Result<()> {
    let sec = ch.section.trim();
    let key = ch.key.trim();
    if sec.is_empty() || key.is_empty() {
        anyhow::bail!("config change section and key must be non-empty");
    }

    // Dynamic map sections (`[aliases]`, `[avatars]`, `[workspace_aliases]`)
    if matches!(sec, "aliases" | "avatars" | "workspace_aliases") {
        if key.contains('\n') || key.contains('\r') {
            anyhow::bail!("invalid key in [{sec}]");
        }
        match &ch.value {
            None => {
                if let Some(tbl) = doc.get_mut(sec).and_then(|v| v.as_table_mut()) {
                    tbl.remove(key);
                }
            }
            Some(v) => {
                let s = json_as_str(v, &format!("[{sec}].{key}"))?.trim();
                if s.is_empty() {
                    if let Some(tbl) = doc.get_mut(sec).and_then(|v| v.as_table_mut()) {
                        tbl.remove(key);
                    }
                } else {
                    ensure_table(doc, sec)[key] = toml_edit::value(s);
                }
            }
        }
        return Ok(());
    }

    let field = format!("[{sec}].{key}");
    let Some(val) = &ch.value else {
        // Explicit removal is allowed ONLY for optional allowlisted keys.
        let removable = matches!(
            (sec, key),
            (
                "embedder",
                "http_url"
                    | "device_id"
                    | "dims"
                    | "min_similarity"
                    | "chunk_chars"
                    | "chunk_overlap_chars"
                    | "query_prefix"
                    | "doc_prefix"
                    | "model_sha256"
                    | "ort_sha256"
            ) | ("reranker", "url" | "model")
                | ("backup", "vault_dir")
                | (
                    "paths",
                    "t3_userdata_dir"
                        | "claude_projects_dir"
                        | "opencode_db_path"
                        | "hermes_state_db"
                        | "hermes_sources"
                        | "grok_sessions_dir"
                        | "codex_sessions_dir"
                        | "cursor_dir"
                )
                | ("integrity", "key_file")
                | ("http", "token_file")
        );
        if !removable {
            anyhow::bail!("removing required or disallowed key {field} is not permitted");
        }
        if let Some(tbl) = doc.get_mut(sec).and_then(|v| v.as_table_mut()) {
            tbl.remove(key);
        }
        return Ok(());
    };

    let item: toml_edit::Item = match (sec, key) {
        ("defaults", "agent_id") => {
            let s = json_as_str(val, &field)?.trim();
            if s.is_empty() {
                anyhow::bail!("{field} cannot be empty");
            }
            toml_edit::value(s)
        }
        ("defaults", "timezone") => {
            let s = json_as_str(val, &field)?.trim();
            if s.is_empty() {
                anyhow::bail!("{field} cannot be empty");
            }
            toml_edit::value(s)
        }
        ("boot", "brief_budget_bytes") => {
            let n = json_as_i64(val, &field)?;
            if !(2048..=49_152).contains(&n) {
                anyhow::bail!("{field} must be between 2048 and 49152");
            }
            toml_edit::value(n)
        }
        ("user", "aliases") => toml_edit::value(json_to_str_array(val, &field)?),
        ("watcher", "enabled" | "embed_new_turns") => toml_edit::value(json_as_bool(val, &field)?),
        ("watcher", "interval_secs") => {
            let n = json_as_i64(val, &field)?;
            if !(10..=86_400).contains(&n) {
                anyhow::bail!("{field} must be between 10 and 86400");
            }
            toml_edit::value(n)
        }
        ("embedder", "backend") => {
            let s = json_as_str(val, &field)?.trim().to_ascii_lowercase();
            if !matches!(s.as_str(), "onnx" | "http" | "hash" | "none") {
                anyhow::bail!("{field} must be one of onnx, http, hash, none");
            }
            toml_edit::value(s)
        }
        ("embedder", "execution_provider") => {
            let raw = json_as_str(val, &field)?;
            let norm = validate_execution_provider(raw, &field)?;
            toml_edit::value(norm)
        }
        ("embedder", "device_id") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=64).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 64");
            }
            toml_edit::value(n)
        }
        (
            "embedder",
            "model" | "http_url" | "query_prefix" | "doc_prefix" | "model_sha256" | "ort_sha256",
        ) => toml_edit::value(json_as_str(val, &field)?),
        ("embedder", "dims") => {
            let n = json_as_i64(val, &field)?;
            if !(64..=4096).contains(&n) {
                anyhow::bail!("{field} must be between 64 and 4096");
            }
            toml_edit::value(n)
        }
        ("embedder", "min_similarity") => {
            let f = json_as_f64(val, &field)?;
            if !(0.0..=1.0).contains(&f) {
                anyhow::bail!("{field} must be between 0.0 and 1.0");
            }
            toml_edit::value(f)
        }
        ("embedder", "chunk_chars") => {
            let n = json_as_i64(val, &field)?;
            if !(200..=16_384).contains(&n) {
                anyhow::bail!("{field} must be between 200 and 16384");
            }
            toml_edit::value(n)
        }
        ("embedder", "chunk_overlap_chars") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=4096).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 4096");
            }
            toml_edit::value(n)
        }
        ("embedder", "storage_quant") => {
            let s = json_as_str(val, &field)?.trim().to_ascii_lowercase();
            let norm = match s.as_str() {
                "auto" => "auto",
                "i8" | "int8" | "q8" => "i8",
                "f16" | "fp16" | "half" => "f16",
                "f32" | "fp32" | "float32" => "f32",
                _ => anyhow::bail!("{field} must be one of auto, i8, f16, f32"),
            };
            toml_edit::value(norm)
        }
        ("search", "vector_cache_quant") => {
            let s = json_as_str(val, &field)?.trim().to_ascii_lowercase();
            if !matches!(s.as_str(), "auto" | "f32" | "int8") {
                anyhow::bail!("{field} must be one of auto, f32, int8");
            }
            toml_edit::value(s)
        }
        ("search", "recency_weight") => {
            let f = json_as_f64(val, &field)?;
            if !(0.0..=1.0).contains(&f) {
                anyhow::bail!("{field} must be between 0.0 and 1.0");
            }
            toml_edit::value(f)
        }
        ("search", "recency_half_life_days") => {
            let f = json_as_f64(val, &field)?;
            if !(1.0..=3650.0).contains(&f) {
                anyhow::bail!("{field} must be between 1 and 3650");
            }
            toml_edit::value(f)
        }
        ("reranker", "enabled") => toml_edit::value(json_as_bool(val, &field)?),
        ("reranker", "url" | "model") => toml_edit::value(json_as_str(val, &field)?),
        ("reranker", "candidates") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=500).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 500");
            }
            toml_edit::value(n)
        }
        ("reranker", "max_doc_chars") => {
            let n = json_as_i64(val, &field)?;
            if !(128..=32_768).contains(&n) {
                anyhow::bail!("{field} must be between 128 and 32768");
            }
            toml_edit::value(n)
        }
        ("reranker", "timeout_secs") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=300).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 300");
            }
            toml_edit::value(n)
        }
        ("sleep", "enabled") => toml_edit::value(json_as_bool(val, &field)?),
        ("sleep", "interval_hours") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=720).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 720");
            }
            toml_edit::value(n)
        }
        ("sleep", "idle_mins") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=1440).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 1440");
            }
            toml_edit::value(n)
        }
        ("sleep", "timeout_secs") => {
            let n = json_as_i64(val, &field)?;
            if !(30..=3600).contains(&n) {
                anyhow::bail!("{field} must be between 30 and 3600");
            }
            toml_edit::value(n)
        }
        (
            "markdown",
            "enabled" | "include_private_episodes" | "include_self_core" | "include_private_facts",
        ) => toml_edit::value(json_as_bool(val, &field)?),
        (
            "backup",
            "enabled"
            | "include_slim"
            | "include_transcripts"
            | "include_markdown"
            | "restrict_permissions"
            | "vault_push"
            | "vault_replays",
        ) => toml_edit::value(json_as_bool(val, &field)?),
        ("backup", "interval_hours") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=720).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 720");
            }
            toml_edit::value(n)
        }
        ("backup", "keep_daily") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=3650).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 3650");
            }
            toml_edit::value(n)
        }
        ("backup", "keep_weekly") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=520).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 520");
            }
            toml_edit::value(n)
        }
        ("backup", "keep_full_snapshots") => {
            let n = json_as_i64(val, &field)?;
            if !(-1..=365).contains(&n) {
                anyhow::bail!("{field} must be between -1 and 365");
            }
            toml_edit::value(n)
        }
        ("backup", "compression") => {
            let s = json_as_str(val, &field)?.trim().to_ascii_lowercase();
            let norm = match s.as_str() {
                "zstd" | "zst" => "zstd",
                "gzip" | "gz" => "gzip",
                _ => anyhow::bail!("{field} must be either zstd or gzip"),
            };
            toml_edit::value(norm)
        }
        ("backup", "pre_migration_retention_days") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=365).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 365");
            }
            toml_edit::value(n)
        }
        ("backup", "vault_keep_commits") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=500).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 500");
            }
            toml_edit::value(n)
        }
        ("backup", "dest" | "transcript_dest") => toml_edit::value(json_to_str_array(val, &field)?),
        ("backup", "vault_dir") => toml_edit::value(json_as_str(val, &field)?),
        (
            "paths",
            "antigravity_dirs"
            | "hermes_sources"
            | "hermes_profiles"
            | "pi_omp_dirs"
            | "extra_transcript_dirs",
        ) => toml_edit::value(json_to_str_array(val, &field)?),
        (
            "paths",
            "t3_userdata_dir"
            | "claude_projects_dir"
            | "opencode_db_path"
            | "hermes_state_db"
            | "grok_sessions_dir"
            | "codex_sessions_dir"
            | "cursor_dir",
        ) => toml_edit::value(json_as_str(val, &field)?),
        ("updates", "check_enabled" | "auto_sync_harnesses") => {
            toml_edit::value(json_as_bool(val, &field)?)
        }
        ("updates", "check_interval_hours") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=720).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 720");
            }
            toml_edit::value(n)
        }
        ("integrity", "key_file") => toml_edit::value(json_as_str(val, &field)?),
        ("core", "shared_writers") => {
            let arr = val
                .as_array()
                .ok_or_else(|| anyhow::anyhow!("{field} must be a list of strings"))?;
            let mut raw = Vec::with_capacity(arr.len());
            for item in arr {
                let s = item
                    .as_str()
                    .ok_or_else(|| anyhow::anyhow!("{field} entries must be strings"))?;
                raw.push(s.to_string());
            }
            let mut out = toml_edit::Array::new();
            for item in normalize_core_shared_writers(raw) {
                out.push(item);
            }
            toml_edit::value(out)
        }
        ("core", "confirm_major_rewrites") => toml_edit::value(json_as_bool(val, &field)?),
        ("http", "enabled") => toml_edit::value(json_as_bool(val, &field)?),
        ("http", "bind" | "token_file") => {
            let s = json_as_str(val, &field)?.trim();
            if key == "bind" && s.is_empty() {
                anyhow::bail!("{field} cannot be empty");
            }
            toml_edit::value(s)
        }
        ("http", "allowed_origins") => toml_edit::value(json_to_str_array(val, &field)?),
        ("rigor", "mode") => {
            let s = json_as_str(val, &field)?.trim().to_ascii_lowercase();
            if !matches!(s.as_str(), "off" | "advisory" | "strict") {
                anyhow::bail!("{field} must be one of off, advisory, strict");
            }
            toml_edit::value(s)
        }
        ("rigor", "fact_scope") => {
            let s = json_as_str(val, &field)?.trim().to_ascii_lowercase();
            if !matches!(s.as_str(), "non_user_group" | "projects_only" | "all") {
                anyhow::bail!("{field} must be one of non_user_group, projects_only, all");
            }
            toml_edit::value(s)
        }
        ("rigor", "categories" | "projects") => toml_edit::value(json_to_str_array(val, &field)?),
        (
            "rigor",
            "prior_art_on_write"
            | "gate_pinned_unverified"
            | "gate_core_speculation"
            | "sleep_drift_audit"
            | "sleep_eureka_sweep"
            | "eureka_wake_sleep",
        ) => toml_edit::value(json_as_bool(val, &field)?),
        ("rigor", "prior_art_top_k") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=20).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 20");
            }
            toml_edit::value(n)
        }
        ("rigor", "entropy_min_samples") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=1000).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 1000");
            }
            toml_edit::value(n)
        }
        _ => anyhow::bail!("key {field} is not writable from Kiroku Chronicle"),
    };

    ensure_table(doc, sec)[key] = item;
    Ok(())
}

fn apply_sleep_agents_patch(
    doc: &mut toml_edit::DocumentMut,
    agents: &[SleepAgentPreview],
) -> Result<()> {
    let mut arr = toml_edit::ArrayOfTables::new();
    for sa in agents {
        let aid = sa.agent_id.trim();
        let harness = sa.harness.trim();
        if aid.is_empty() {
            anyhow::bail!("[[sleep.agents]] agent_id cannot be empty");
        }
        if harness.is_empty() {
            anyhow::bail!("[[sleep.agents]] harness cannot be empty for {aid}");
        }
        let pol = sa.tool_policy.trim();
        if !pol.is_empty() && !matches!(pol, "kiroku_only" | "read_only" | "autonomous") {
            anyhow::bail!("invalid tool_policy {pol:?} for sleep agent {aid}");
        }
        let mut tbl = toml_edit::Table::new();
        tbl["agent_id"] = toml_edit::value(aid);
        tbl["harness"] = toml_edit::value(harness);
        let model = sa.model.trim();
        if !model.is_empty() && model != "default" {
            tbl["model"] = toml_edit::value(model);
        }
        if let Some(prof) = sa
            .profile
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tbl["profile"] = toml_edit::value(prof);
        }
        if !pol.is_empty() && pol != "kiroku_only" {
            tbl["tool_policy"] = toml_edit::value(pol);
        }
        if sa.allow_unrestricted_tools {
            tbl["allow_unrestricted_tools"] = toml_edit::value(true);
        }
        if sa.allow_web {
            tbl["allow_web"] = toml_edit::value(true);
        }
        if sa.single_pass {
            tbl["single_pass"] = toml_edit::value(true);
        }
        if sa.dream_on_idle {
            tbl["dream_on_idle"] = toml_edit::value(true);
        }
        if let Some(wd) = sa
            .workdir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tbl["workdir"] = toml_edit::value(wd);
        }
        if let Some(ag) = sa
            .agenda
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            tbl["agenda"] = toml_edit::value(ag);
        }
        arr.push(tbl);
    }

    let sleep_tbl = ensure_table(doc, "sleep");
    if arr.is_empty() {
        sleep_tbl.remove("agents");
    } else {
        sleep_tbl["agents"] = toml_edit::Item::ArrayOfTables(arr);
    }
    Ok(())
}

fn stop_running_daemon(data_dir: &Path) -> bool {
    use std::time::Duration;

    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::net::UnixStream;
        let req = r#"{"default_agent_id":"default","thread_id":null,"request":{"jsonrpc":"2.0","id":0,"method":"daemon/shutdown"}}"#;
        for sock in daemon_socket_candidates(data_dir) {
            if !sock.exists() {
                continue;
            }
            if let Ok(mut stream) = UnixStream::connect(&sock) {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                let _ = stream.write_all(req.as_bytes());
                let _ = stream.write_all(b"\n");
                let _ = stream.flush();
                break;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = std::fs::write(data_dir.join(".daemon.stop"), b"stop\n");
    }
    let mut stopped = false;
    for _ in 0..60 {
        if !probe_daemon_live(data_dir).0 {
            stopped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    #[cfg(not(unix))]
    let _ = std::fs::remove_file(data_dir.join(".daemon.stop"));
    stopped
}

fn spawn_detached_daemon(data_dir: &Path) -> (bool, Option<String>, Option<String>) {
    use std::time::Duration;

    let Some(bin) = locate_kiroku_binary(data_dir) else {
        return (
            false,
            None,
            Some("kiroku server binary was not found to start the daemon.".to_string()),
        );
    };

    let mut cmd = std::process::Command::new(&bin);
    cmd.arg("--data-dir")
        .arg(data_dir)
        .arg("daemon")
        // Clear inherited env overrides so the daemon reads the latest config.toml.
        .env_remove("KIROKU_EMBEDDER")
        .env_remove("KIROKU_EMBED_MODEL")
        .env_remove("KIROKU_TZ")
        .env_remove("KIROKU_VECTOR_CACHE_QUANT")
        .env_remove("NEON_CHRONICLE_EMBEDDER")
        .env_remove("NEON_CHRONICLE_EMBED_MODEL")
        .env_remove("NEON_CHRONICLE_TZ")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // SAFETY: `setsid()` is async-signal-safe and detaches the daemon into its own session.
        unsafe {
            cmd.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW);
    }

    if let Err(e) = cmd.spawn() {
        return (false, None, Some(format!("Failed to start daemon: {e}")));
    }

    for _ in 0..140 {
        let (alive, pid) = probe_daemon_live(data_dir);
        if alive {
            return (true, pid, None);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    (
        false,
        None,
        Some("Daemon start requested; still warming up.".to_string()),
    )
}

fn reload_daemon_after_config_save(data_dir: &Path) -> (bool, Option<String>, Option<String>) {
    if probe_daemon_live(data_dir).0 {
        let _ = stop_running_daemon(data_dir);
    }
    spawn_detached_daemon(data_dir)
}

struct BuiltinOnnxModel {
    preset: &'static str,
    model_id: &'static str,
    hf_repo: &'static str,
    dir_slug: &'static str,
    onnx_local_name: &'static str,
    license: &'static str,
    dims: usize,
    native_dims: usize,
    mrl_dims: &'static [usize],
    min_similarity: f64,
    approx_disk_mb: u64,
    approx_daemon_rss_mb: u64,
    summary: &'static str,
}

const BUILTIN_ONNX_MODELS: &[BuiltinOnnxModel] = &[
    BuiltinOnnxModel {
        preset: "balanced",
        model_id: "BAAI/bge-base-en-v1.5",
        hf_repo: "Xenova/bge-base-en-v1.5",
        dir_slug: "bge-base-en-v1.5-onnx-int8",
        onnx_local_name: "model_int8.onnx",
        license: "MIT",
        dims: 768,
        native_dims: 768,
        mrl_dims: &[768],
        min_similarity: 0.58,
        approx_disk_mb: 110,
        approx_daemon_rss_mb: 420,
        summary: "Default English tier: #1 EN/fuzzy recall, lower RAM & faster queries than bge-small",
    },
    BuiltinOnnxModel {
        preset: "fast",
        model_id: "BAAI/bge-small-en-v1.5",
        hf_repo: "Qdrant/bge-small-en-v1.5-onnx-Q",
        dir_slug: "bge-small-en-v1.5-onnx-Q",
        onnx_local_name: "model_optimized.onnx",
        license: "MIT",
        dims: 384,
        native_dims: 384,
        mrl_dims: &[384],
        min_similarity: 0.62,
        approx_disk_mb: 67,
        approx_daemon_rss_mb: 450,
        summary: "Smallest disk download (67 MB, 384D) & legacy v1.3 fallback for constrained/headless machines",
    },
    BuiltinOnnxModel {
        preset: "multilingual",
        model_id: "Snowflake/snowflake-arctic-embed-m-v2.0",
        hf_repo: "Snowflake/snowflake-arctic-embed-m-v2.0",
        dir_slug: "snowflake-arctic-embed-m-v2.0-onnx-int8",
        onnx_local_name: "model_int8.onnx",
        license: "Apache-2.0",
        dims: 256,
        native_dims: 768,
        mrl_dims: &[256, 768],
        min_similarity: 0.32,
        approx_disk_mb: 328,
        approx_daemon_rss_mb: 1025,
        summary: "Multilingual/CJK tier: MRL 256D default (tiny 6.5 MB/25K int8 slab), strong EN+JA cross-lingual",
    },
    BuiltinOnnxModel {
        preset: "heavy",
        model_id: "BAAI/bge-m3",
        hf_repo: "Xenova/bge-m3",
        dir_slug: "bge-m3-onnx-int8",
        onnx_local_name: "model_int8.onnx",
        license: "MIT",
        dims: 1024,
        native_dims: 1024,
        mrl_dims: &[1024],
        min_similarity: 0.30,
        approx_disk_mb: 586,
        approx_daemon_rss_mb: 2800,
        summary: "Heavyweight 100+ language 1024D tier for >=32 GB free-RAM workstations (prefer HTTP/GPU when available)",
    },
];

fn locate_kiroku_binary(data_dir: &Path) -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "kiroku.exe"
    } else {
        "kiroku"
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    // 1. Explicit developer / power-user override
    if let Some(env_bin) = std::env::var_os("KIROKU_BIN") {
        candidates.push(PathBuf::from(env_bin));
    }
    // 2. Bundled Tauri sidecar shipped alongside Kiroku Chronicle (Desktop + Daemon in lockstep!)
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join(bin_name));
    }
    // 3. Standalone CLI / Daemon install locations
    if let Some(parent) = data_dir.parent() {
        candidates.push(parent.join("bin").join(bin_name));
    }
    if let Some(home) = user_home_dir() {
        candidates.push(home.join("Kiroku").join("bin").join(bin_name));
        candidates.push(home.join(".local").join("bin").join(bin_name));
        candidates.push(home.join(".cargo").join("bin").join(bin_name));
    }
    #[cfg(unix)]
    {
        candidates.push(PathBuf::from("/opt/homebrew/bin").join(bin_name));
        candidates.push(PathBuf::from("/usr/local/bin").join(bin_name));
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            candidates.push(dir.join(bin_name));
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn dir_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

const STOCK_CATEGORIES: [&str; 10] = [
    "engineering",
    "research",
    "debugging",
    "architecture",
    "security",
    "milestone",
    "reflection",
    "decision",
    "ops",
    "personal",
];

/// Rows whose full text is loaded and scored per source. Matches are ranked in SQL first,
/// so this only drops the lowest-ranked tail; `counts` always covers every match.
const CANDIDATE_CAP: usize = 150;

/// Distinct tokens bound per query; keeps pasted walls of text under SQLite's
/// expression-depth limit.
const MAX_QUERY_TOKENS: usize = 48;

/// Case-fold one char to exactly one char, so folded text keeps the original's indices.
fn fold_char(c: char) -> char {
    let mut lower = c.to_lowercase();
    match (lower.next(), lower.next()) {
        (Some(l), None) => l,
        _ => c,
    }
}

fn fold_text(s: &str) -> String {
    s.chars().map(fold_char).collect()
}

fn collapse_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

struct SearchQuery {
    /// Distinct folded tokens, all of which must match.
    tokens: Vec<String>,
    /// Folded, whitespace-collapsed query: as typed, plus without wrapping double quotes.
    phrases: Vec<String>,
}

impl SearchQuery {
    fn parse(raw: &str) -> Option<Self> {
        let typed = collapse_ws(&fold_text(raw));
        let words: Vec<&str> = typed
            .split(' ')
            .map(|t| {
                // `"exact phrase"` is search-box syntax, not literal quotes to look for.
                let bare = t.trim_matches(['"', '“', '”']);
                if bare.is_empty() { t } else { bare }
            })
            .filter(|t| !t.is_empty())
            .collect();
        if words.is_empty() {
            return None;
        }
        let unquoted = words.join(" ");
        let mut tokens: Vec<String> = Vec::new();
        for w in words {
            if tokens.len() < MAX_QUERY_TOKENS && !tokens.iter().any(|t| t == w) {
                tokens.push(w.to_string());
            }
        }
        let mut phrases = vec![typed];
        if phrases[0] != unquoted {
            phrases.push(unquoted);
        }
        Some(Self { tokens, phrases })
    }

    fn phrase_in(&self, folded: &str) -> bool {
        self.phrases.iter().any(|p| folded.contains(p.as_str()))
    }

    fn all_tokens_in(&self, folded: &str) -> bool {
        self.tokens.iter().all(|t| folded.contains(t.as_str()))
    }

    fn any_token_in(&self, folded: &str) -> bool {
        self.tokens.iter().any(|t| folded.contains(t.as_str()))
    }

    fn score(&self, title: &str, body: &str, active_fact: bool) -> i64 {
        let title = fold_text(&collapse_ws(title));
        let body = fold_text(&collapse_ws(body));
        let mut score = 0;
        if self.phrase_in(&title) {
            score += 120;
        }
        if self.phrase_in(&body) {
            score += 70;
        }
        if self.all_tokens_in(&title) {
            score += 45;
        }
        if active_fact {
            score += 10;
        }
        score
    }
}

/// Positional SQL parameters (`?1`, `?2`, …) collected while a statement is assembled.
#[derive(Default)]
struct SqlArgs(Vec<Value>);

impl SqlArgs {
    fn bind(&mut self, v: impl Into<Value>) -> String {
        self.0.push(v.into());
        format!("?{}", self.0.len())
    }

    /// Literal case-insensitive containment, free of LIKE wildcards and FTS5 syntax.
    /// SQLite's `lower()` folds ASCII only, so other cased letters in the needle are
    /// folded explicitly.
    fn contains(&mut self, expr: &str, needle: &str) -> String {
        let mut hay = format!("lower({expr})");
        let cased: BTreeSet<char> = needle.chars().filter(|c| !c.is_ascii()).collect();
        for lower in cased {
            let mut upper = lower.to_uppercase();
            if let (Some(u), None) = (upper.next(), upper.next())
                && u != lower
                && fold_char(u) == lower
            {
                let (from, to) = (self.bind(u.to_string()), self.bind(lower.to_string()));
                hay = format!("replace({hay}, {from}, {to})");
            }
        }
        format!("instr({hay}, {}) > 0", self.bind(needle.to_string()))
    }
}

/// SQL expressions describing one searchable table. `title`, `body`, and `extra`
/// together form the haystack; `extra` is matched but only shown when nothing else hit.
struct SearchSource {
    kind: &'static str,
    tier_boost: i64,
    dedup_group: Option<&'static str>,
    table: &'static str,
    filter: &'static str,
    fts: Option<&'static str>,
    id: &'static str,
    title: &'static str,
    body: &'static str,
    extra: &'static str,
    author: &'static str,
    date: &'static str,
    occurred_at: &'static str,
    meta: &'static str,
    active_fact: &'static str,
}

const EPISODE_SOURCE: SearchSource = SearchSource {
    kind: "episode",
    tier_boost: 40,
    dedup_group: None,
    table: "episodes",
    filter: "archived = 0",
    fts: None,
    id: "id",
    title: "title",
    body: "narrative",
    extra: "tags_json || ' ' || people_json || ' ' || projects_json || ' ' || category
            || ' ' || ifnull(mood, '') || ' ' || author_agent || ' ' || local_date || ' ' || id",
    author: "author_agent",
    date: "local_date",
    occurred_at: "occurred_at",
    meta: "category",
    active_fact: "0",
};

const CHAPTER_SOURCE: SearchSource = SearchSource {
    kind: "chapter",
    tier_boost: 35,
    dedup_group: None,
    table: "chapters",
    filter: "archived = 0",
    fts: None,
    id: "id",
    title: "title",
    body: "summary",
    extra: "tags_json || ' ' || level || ' ' || author_agent || ' ' || start_date
            || ' ' || end_date || ' ' || id",
    author: "author_agent",
    date: "end_date",
    occurred_at: "end_date",
    meta: "level",
    active_fact: "0",
};

const FACT_SOURCE: SearchSource = SearchSource {
    kind: "fact",
    tier_boost: 30,
    dedup_group: None,
    table: "facts",
    filter: "1",
    fts: None,
    id: "id",
    title: "subject || '.' || predicate",
    body: "object || CASE WHEN ifnull(notes, '') = '' THEN '' ELSE ' — ' || notes END",
    extra: "scope || ' ' || author_agent || ' ' || substr(valid_from, 1, 10) || ' ' || id",
    author: "author_agent",
    date: "substr(valid_from, 1, 10)",
    occurred_at: "valid_from",
    meta: "scope || CASE WHEN valid_to IS NULL AND superseded_by IS NULL
                         THEN '' ELSE ' · retired' END",
    active_fact: "valid_to IS NULL AND superseded_by IS NULL",
};

const CORE_SOURCE: SearchSource = SearchSource {
    kind: "core",
    tier_boost: 45,
    dedup_group: None,
    table: "core_memory",
    filter: "1",
    fts: None,
    id: "scope || ':' || section",
    title: "section",
    body: "content",
    extra: "scope || ':' || section",
    author: "scope",
    date: "substr(updated_at, 1, 10)",
    occurred_at: "updated_at",
    meta: "scope",
    active_fact: "0",
};

const RAW_SOURCE: SearchSource = SearchSource {
    kind: "raw",
    tier_boost: 0,
    dedup_group: Some("conversation_id, occurred_at, role, kiroku_raw_text(content)"),
    table: "raw_index",
    filter: "1",
    fts: Some("raw_index_fts"),
    id: "id",
    title: "thread_title",
    body: "kiroku_raw_text(content)",
    extra: "workspace || ' ' || author_agent || ' ' || model_name",
    author: "author_agent",
    date: "local_date",
    occurred_at: "occurred_at",
    meta: "CASE WHEN lower(trim(ifnull(workspace, ''))) IN ('', 'unknown') THEN '' ELSE workspace END",
    active_fact: "0",
};

const SEARCH_SOURCES: [&SearchSource; 5] = [
    &EPISODE_SOURCE,
    &CHAPTER_SOURCE,
    &FACT_SOURCE,
    &CORE_SOURCE,
    &RAW_SOURCE,
];

struct SearchCandidate {
    hit: SpotlightHit,
    body: String,
    extra: String,
}

impl SearchSource {
    fn match_sql(&self, q: &SearchQuery, args: &mut SqlArgs) -> String {
        let hay = format!(
            "ifnull({}, '') || ' ' || ifnull({}, '') || ' ' || ifnull({}, '')",
            self.title, self.body, self.extra
        );
        let all: Vec<String> = q.tokens.iter().map(|t| args.contains(&hay, t)).collect();
        format!("({})", all.join(" AND "))
    }

    /// SQL twin of [`SearchQuery::score`], used to pick which matches to load. It sees raw
    /// line breaks, so a phrase wrapped across lines only gets its bonus in Rust.
    fn rank_sql(&self, q: &SearchQuery, args: &mut SqlArgs) -> String {
        let mut any_phrase = |expr: &str| {
            let any: Vec<String> = q.phrases.iter().map(|p| args.contains(expr, p)).collect();
            format!("({})", any.join(" OR "))
        };
        let in_title = any_phrase(self.title);
        let in_body = any_phrase(self.body);
        let tokens: Vec<String> = q
            .tokens
            .iter()
            .map(|t| args.contains(self.title, t))
            .collect();
        format!(
            "(120 * {in_title} + 70 * {in_body} + 45 * ({}) + 10 * ({}))",
            tokens.join(" AND "),
            self.active_fact
        )
    }

    /// Rowids of every match, best first. When `dedup_group` is set, identical re-ingested
    /// raw turns collapse to the newest rowid so counts and hits stay duplicate-free.
    fn matching_rowids(&self, conn: &Connection, q: &SearchQuery) -> Result<Vec<i64>> {
        let mut args = SqlArgs::default();
        let matches = self.match_sql(q, &mut args);
        let rank = self.rank_sql(q, &mut args);
        let sql = match self.dedup_group {
            Some(group) => format!(
                "SELECT max(rowid) FROM {} WHERE {} AND {matches}
                 GROUP BY {group}
                 ORDER BY max({rank}) DESC, {} DESC, max({})",
                self.table, self.filter, self.occurred_at, self.id
            ),
            None => format!(
                "SELECT rowid FROM {} WHERE {} AND {matches} ORDER BY {rank} DESC, {} DESC, {}",
                self.table, self.filter, self.occurred_at, self.id
            ),
        };
        let mut stmt = conn.prepare(&sql)?;
        let ids = stmt
            .query_map(params_from_iter(args.0), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(ids)
    }

    /// Extra candidates when matches overflow [`CANDIDATE_CAP`]: FTS5 phrase-prefix hits,
    /// which also find phrases wrapped across lines. Optional, so any FTS5 error is ignored.
    fn fts_rowids(&self, conn: &Connection, q: &SearchQuery) -> Vec<i64> {
        let Some(fts) = self.fts else {
            return Vec::new();
        };
        let phrase = q.phrases.last().map(String::as_str).unwrap_or_default();
        if !phrase.chars().all(|c| c.is_alphanumeric() || c == ' ') || !has_table(conn, fts) {
            return Vec::new();
        }
        let join_clause = if is_contentless_fts(conn, fts) {
            "t.rowid = f.rowid"
        } else {
            "t.id = f.id"
        };
        let sql = format!(
            "SELECT t.rowid FROM {fts} f JOIN {} t ON {join_clause}
             WHERE {fts} MATCH ?1 ORDER BY f.rank LIMIT ?2",
            self.table
        );
        let Ok(mut stmt) = conn.prepare(&sql) else {
            return Vec::new();
        };
        stmt.query_map(
            params![format!("\"{phrase}\"*"), CANDIDATE_CAP as i64],
            |r| r.get(0),
        )
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
    }

    fn load_candidates(
        &self,
        conn: &Connection,
        q: &SearchQuery,
        ids: &[i64],
        out: &mut Vec<SearchCandidate>,
    ) -> Result<()> {
        let mut picked: Vec<i64> = ids.iter().take(CANDIDATE_CAP).copied().collect();
        if ids.len() > CANDIDATE_CAP {
            // Stemming can return rows without the literal text; keep verified matches only.
            let mut verified: HashSet<i64> = ids[CANDIDATE_CAP..].iter().copied().collect();
            let extra = self.fts_rowids(conn, q);
            picked.extend(extra.into_iter().filter(|id| verified.remove(id)));
        }
        let sql = format!(
            "SELECT {}, {}, {}, {}, {}, {}, {}, {}, {} FROM {} WHERE rowid = ?1",
            self.id,
            self.title,
            self.body,
            self.extra,
            self.author,
            self.date,
            self.occurred_at,
            self.meta,
            self.active_fact,
            self.table
        );
        let mut stmt = conn.prepare(&sql)?;
        for rowid in picked {
            out.push(stmt.query_row(params![rowid], |r| {
                let title: String = r.get(1)?;
                let body: String = r.get(2)?;
                let score = q.score(&title, &body, r.get(8)?) + self.tier_boost;
                Ok(SearchCandidate {
                    hit: SpotlightHit {
                        kind: self.kind.to_string(),
                        id: r.get(0)?,
                        title,
                        excerpt: String::new(),
                        author_agent: r.get(4)?,
                        date: r.get(5)?,
                        occurred_at: r.get(6)?,
                        meta: r.get(7)?,
                        score,
                    },
                    body,
                    extra: r.get(3)?,
                })
            })?);
        }
        Ok(())
    }
}

impl SearchCandidate {
    fn into_hit(mut self, q: &SearchQuery) -> SpotlightHit {
        let hit_in = |text: &str| q.any_token_in(&fold_text(text));
        // The title is already on screen, so a title-only match shows how the body opens.
        let text = if hit_in(&self.body) {
            self.body.as_str()
        } else if hit_in(&self.hit.title) || !hit_in(&self.extra) {
            strip_raw_boilerplate(&self.body)
        } else {
            self.extra.as_str()
        };
        self.hit.excerpt = extract_match_excerpt(text, &q.phrases[0], &q.tokens, EXCERPT_CHARS);
        self.hit
    }
}

const EXCERPT_CHARS: usize = 180;

/// Up to `max_chars` of `text` centered on the phrase `ql`, else on the longest token found,
/// else the opening. `ql` and `tokens` must already be case-folded.
fn extract_match_excerpt(text: &str, ql: &str, tokens: &[String], max_chars: usize) -> String {
    let flat = collapse_ws(text);
    let folded = fold_text(&flat);
    let joined = tokens.join(" ");
    let mut by_length: Vec<&str> = tokens.iter().map(String::as_str).collect();
    by_length.sort_by_key(|t| std::cmp::Reverse(t.chars().count()));

    let found = [ql, joined.as_str()]
        .into_iter()
        .chain(by_length)
        .filter(|needle| !needle.is_empty())
        .find_map(|needle| folded.find(needle).map(|at| (at, needle)));
    // `fold_text` maps char to char, so char indices (unlike byte offsets) carry over.
    let (match_start, match_len) = found.map_or((0, 0), |(at, needle)| {
        (folded[..at].chars().count(), needle.chars().count())
    });

    let total = flat.chars().count();
    let lead = max_chars.saturating_sub(match_len) / 2;
    let start = match_start
        .saturating_sub(lead)
        .min(total.saturating_sub(max_chars));
    let window: String = flat.chars().skip(start).take(max_chars).collect();
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if start + max_chars < total { "…" } else { "" };
    format!("{prefix}{}{suffix}", window.trim())
}

/// Skip the harness boilerplate that opens many raw turns (delegation headers, sender
/// notes, instruction blocks) so previews start at the first line that is unique to the turn.
/// Returns the whole text when nothing else is left.
fn strip_raw_boilerplate(content: &str) -> &str {
    let mut rest = content.trim();
    while let Some(next) = strip_boilerplate_prefix(rest) {
        rest = next.trim();
    }
    if rest.is_empty() {
        content.trim()
    } else {
        rest
    }
}

/// Remove one leading boilerplate element; the result is always shorter than `s`.
fn strip_boilerplate_prefix(s: &str) -> Option<&str> {
    let first_line = s.lines().next().unwrap_or_default();
    if s.starts_with("[T3 Code: ") {
        return first_line.find(".]").map(|i| &s[i + 2..]);
    }
    if s.starts_with("Delegated task node:") {
        return ["completed", "failed", "cancelled", "interrupted"]
            .iter()
            .filter_map(|status| {
                let marker = format!("[{status}]:");
                first_line.find(&marker).map(|i| i + marker.len())
            })
            .min()
            .map(|end| &s[end..]);
    }
    if s.starts_with("Act as ") {
        const TAIL: &str = "sub-agent for this task";
        return first_line
            .find(TAIL)
            .map(|i| s[i + TAIL.len()..].trim_start_matches('.'));
    }

    // Leading XML-style wrapper.
    let inner = s.strip_prefix('<')?;
    let name_len = inner
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
        .filter(|n| *n > 0)?;
    let name = inner[..name_len].to_ascii_lowercase();
    let body = &inner[inner.find('>')? + 1..];
    let close = format!("</{name}>");
    let close_at = || body.to_ascii_lowercase().find(&close);
    match name.as_str() {
        "user_request" | "user_query" => Some(match close_at() {
            Some(i) if !body[..i].trim().is_empty() => &body[..i],
            Some(i) => &body[i + close.len()..],
            None => body,
        }),
        "task-notification" => {
            let start = body.find("<summary>")? + "<summary>".len();
            let len = body[start..].find("</summary>")?;
            Some(&body[start..start + len])
        }
        n if n.ends_with("instructions")
            || matches!(n, "system-reminder" | "environment_context") =>
        {
            Some(match close_at() {
                Some(i) => &body[i + close.len()..],
                None => body,
            })
        }
        _ => None,
    }
}

fn has_column(conn: &Connection, table: &str, col: &str) -> bool {
    let sql = format!("PRAGMA table_info({table})");
    let Ok(mut stmt) = conn.prepare(&sql) else {
        return false;
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else {
        return false;
    };
    rows.flatten().any(|name| name == col)
}

fn sanitize_url_credentials(raw: &str) -> String {
    if let Some(scheme_idx) = raw.find("://") {
        let rest = &raw[scheme_idx + 3..];
        let host_end = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..host_end];
        if let Some(at_idx) = authority.rfind('@') {
            return format!("{}://***@{}", &raw[..scheme_idx], &rest[at_idx + 1..]);
        }
    }
    raw.to_string()
}

fn external_mount_root(dest: &Path) -> Option<(PathBuf, PathBuf)> {
    let mut comps = dest.components();
    let first = comps.next()?;
    if first != std::path::Component::RootDir {
        return None;
    }
    let second = comps.next()?.as_os_str().to_str()?;
    match second {
        "Volumes" | "mnt" => {
            let vol = comps.next()?;
            Some((
                PathBuf::from(format!("/{second}")),
                PathBuf::from(format!("/{second}")).join(vol),
            ))
        }
        "media" => {
            let user = comps.next()?;
            let vol = comps.next()?;
            let parent = PathBuf::from("/media").join(user);
            Some((parent.clone(), parent.join(vol)))
        }
        _ => None,
    }
}

fn is_mount_available(dest: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let Some((parent, vol_root)) = external_mount_root(dest) {
            let Ok(vol_meta) = std::fs::metadata(&vol_root) else {
                return false;
            };
            let Ok(parent_meta) = std::fs::metadata(&parent) else {
                return false;
            };
            return vol_meta.is_dir() && vol_meta.dev() != parent_meta.dev();
        }
        dest.exists() || dest.parent().is_some_and(|p| p.exists())
    }
    #[cfg(not(unix))]
    {
        if let Some((_, vol_root)) = external_mount_root(dest) {
            return vol_root.exists();
        }
        dest.exists() || dest.parent().is_some_and(|p| p.exists())
    }
}

fn find_in_path(bin: &str) -> Option<PathBuf> {
    let path_env = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_env) {
        let cand = dir.join(bin);
        if cand.is_file() {
            return Some(cand);
        }
        #[cfg(windows)]
        {
            let cand_exe = dir.join(format!("{bin}.exe"));
            if cand_exe.is_file() {
                return Some(cand_exe);
            }
        }
    }
    None
}

fn harness_budget_defaults(slug: &str) -> (i64, i64) {
    match slug {
        "antigravity" | "agy" | "codex" => (8192, 10240),
        "claude" | "cursor" | "opencode" | "grok" | "omp" | "pi" | "gemini" | "hermes" => {
            (16384, 49152)
        }
        _ => (8192, 49152),
    }
}

fn parse_budget_json_val(v: &serde_json::Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|u| i64::try_from(u).ok()))
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
        .filter(|b| (2048..=49152).contains(b))
}

fn read_hermes_kiroku_budget(cfg_path: &Path) -> Option<(Option<String>, Option<i64>)> {
    let raw = std::fs::read_to_string(cfg_path).ok()?;
    let val = serde_json::from_str::<serde_json::Value>(&raw).ok()?;
    let agent = val
        .get("agent_id")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    let budget = val
        .get("brief_budget")
        .or_else(|| val.get("brief_budget_bytes"))
        .or_else(|| val.get("budget"))
        .or_else(|| val.get("KIROKU_BRIEF_BUDGET"))
        .and_then(parse_budget_json_val);
    Some((agent, budget))
}

fn inspect_harness_live_config(
    slug: &str,
    cfg_path: &Path,
    home: &Path,
) -> (Option<i64>, Option<String>, HashMap<String, i64>) {
    let mut agent_budgets = HashMap::new();
    if slug == "hermes" {
        let hermes_root = home.join(".hermes");
        let mut root_budget = None;
        let mut root_agent = None;
        if let Some((ag, b)) =
            read_hermes_kiroku_budget(&hermes_root.join("kiroku").join("config.json"))
        {
            root_budget = b;
            root_agent = ag.clone();
            if let Some(bv) = b {
                agent_budgets.insert("default".to_string(), bv);
                if let Some(a) = ag {
                    agent_budgets.insert(a, bv);
                }
            }
        }
        let profiles_dir = hermes_root.join("profiles");
        if let Ok(rd) = std::fs::read_dir(&profiles_dir) {
            for ent in rd.flatten() {
                let pdir = ent.path();
                if !pdir.is_dir() {
                    continue;
                }
                let prof_name = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if let Some((ag, b)) =
                    read_hermes_kiroku_budget(&pdir.join("kiroku").join("config.json"))
                    && let Some(bv) = b
                {
                    agent_budgets.insert(prof_name, bv);
                    if let Some(a) = ag {
                        agent_budgets.insert(a, bv);
                    }
                    if root_budget.is_none() {
                        root_budget = Some(bv);
                    }
                }
            }
        }
        return (root_budget, root_agent, agent_budgets);
    }

    let Ok(raw) = std::fs::read_to_string(cfg_path) else {
        return (None, None, agent_budgets);
    };

    if matches!(slug, "codex" | "grok") {
        if let Ok(val) = toml::from_str::<toml::Value>(&raw)
            && let Some(env_tbl) = val
                .get("mcp_servers")
                .and_then(|m| m.as_table())
                .and_then(|t| {
                    t.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("kiroku"))
                        .map(|(_, v)| v)
                })
                .and_then(|k| k.get("env"))
                .and_then(|e| e.as_table())
        {
            let budget = env_tbl
                .get("KIROKU_BRIEF_BUDGET")
                .and_then(|v| {
                    v.as_integer()
                        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<i64>().ok()))
                })
                .filter(|b| (2048..=49152).contains(b));
            let agent = env_tbl
                .get("KIROKU_AGENT_ID")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| !s.is_empty());
            if let (Some(a), Some(b)) = (agent.as_ref(), budget) {
                agent_budgets.insert(a.clone(), b);
            }
            return (budget, agent, agent_budgets);
        }
        return (None, None, agent_budgets);
    }

    let stripped: String = if slug == "opencode" {
        raw.lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        raw
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&stripped) else {
        return (None, None, agent_budgets);
    };
    fn find_kiroku(obj: &serde_json::Map<String, serde_json::Value>) -> Option<&serde_json::Value> {
        obj.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("kiroku"))
            .map(|(_, v)| v)
    }
    let entry = val
        .get("mcpServers")
        .and_then(|m| m.as_object())
        .and_then(find_kiroku)
        .or_else(|| {
            val.get("mcp")
                .and_then(|m| m.get("servers"))
                .and_then(|m| m.as_object())
                .and_then(find_kiroku)
        })
        .or_else(|| {
            val.get("mcp")
                .and_then(|m| m.as_object())
                .and_then(find_kiroku)
        });
    let Some(env_obj) = entry
        .and_then(|k| k.get("env").or_else(|| k.get("environment")))
        .and_then(|e| e.as_object())
    else {
        return (None, None, agent_budgets);
    };
    let budget = env_obj
        .get("KIROKU_BRIEF_BUDGET")
        .and_then(parse_budget_json_val);
    let agent = env_obj
        .get("KIROKU_AGENT_ID")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty());
    if let (Some(a), Some(b)) = (agent.as_ref(), budget) {
        agent_budgets.insert(a.clone(), b);
    }
    (budget, agent, agent_budgets)
}

fn is_kiroku_mcp_wired(slug: &str, cfg_path: &Path) -> bool {
    let Ok(raw) = std::fs::read_to_string(cfg_path) else {
        return false;
    };
    match slug {
        "claude" | "antigravity" | "cursor" | "omp" => {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                if val
                    .get("mcpServers")
                    .and_then(|m| m.as_object())
                    .is_some_and(|m| m.keys().any(|k| k.eq_ignore_ascii_case("kiroku")))
                {
                    return true;
                }
                if val
                    .get("mcp")
                    .and_then(|m| m.get("servers"))
                    .and_then(|m| m.as_object())
                    .is_some_and(|m| m.keys().any(|k| k.eq_ignore_ascii_case("kiroku")))
                {
                    return true;
                }
            }
            false
        }
        "opencode" => {
            // opencode.jsonc may have comments; strip // line comments before JSON check, with safe key match fallback
            let stripped: String = raw
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&stripped) {
                for key in ["mcp", "mcpServers"] {
                    if let Some(obj) = val.get(key).and_then(|m| m.as_object()) {
                        if obj.keys().any(|k| k.eq_ignore_ascii_case("kiroku")) {
                            return true;
                        }
                        if obj
                            .get("servers")
                            .and_then(|s| s.as_object())
                            .is_some_and(|s| s.keys().any(|k| k.eq_ignore_ascii_case("kiroku")))
                        {
                            return true;
                        }
                    }
                }
            }
            raw.contains("\"kiroku\"") && (raw.contains("\"mcp\"") || raw.contains("mcpServers"))
        }
        "codex" | "grok" => {
            if let Ok(val) = toml::from_str::<toml::Value>(&raw) {
                return val
                    .get("mcp_servers")
                    .and_then(|m| m.as_table())
                    .is_some_and(|t| t.keys().any(|k| k.eq_ignore_ascii_case("kiroku")));
            }
            false
        }
        "hermes" => {
            // Native Hermes MemoryProvider plugin route: check root & named profiles for
            // `plugins/kiroku/plugin.yaml`, `kiroku/config.json`, or `memory.provider: kiroku`.
            if let Some(hermes_root) = cfg_path.parent() {
                if has_hermes_kiroku_plugin(hermes_root) {
                    return true;
                }
                let profiles_dir = hermes_root.join("profiles");
                if let Ok(entries) = std::fs::read_dir(&profiles_dir) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_dir() && has_hermes_kiroku_plugin(&p) {
                            return true;
                        }
                    }
                }
            }
            hermes_yaml_has_kiroku(&raw)
        }
        _ => false,
    }
}

fn has_hermes_kiroku_plugin(profile_dir: &Path) -> bool {
    if profile_dir
        .join("plugins")
        .join("kiroku")
        .join("plugin.yaml")
        .is_file()
        || profile_dir.join("kiroku").join("config.json").is_file()
    {
        return true;
    }
    if let Ok(raw) = std::fs::read_to_string(profile_dir.join("config.yaml")) {
        return hermes_yaml_has_kiroku(&raw);
    }
    false
}

fn hermes_yaml_has_kiroku(raw: &str) -> bool {
    raw.lines().any(|l| {
        let t = l.trim();
        t.starts_with("kiroku:")
            || t == "memory_provider: kiroku"
            || t == "provider: kiroku"
            || t == "provider: \"kiroku\""
            || t == "provider: 'kiroku'"
            || (t.contains("kiroku")
                && (t.contains("memory_provider") || t.contains("mcp_servers")))
    })
}

#[cfg(unix)]
fn daemon_socket_candidates(data_dir: &Path) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(env_sock) = std::env::var("KIROKU_SOCKET")
        && !env_sock.trim().is_empty()
    {
        candidates.push(PathBuf::from(env_sock.trim()));
    }
    if let Ok(marker) = std::fs::read_to_string(data_dir.join(".daemon_socket"))
        && !marker.trim().is_empty()
    {
        candidates.push(PathBuf::from(marker.trim()));
    }
    candidates.push(data_dir.join("kiroku.sock"));
    candidates.push(data_dir.join("chronicle.sock"));
    candidates
}

fn probe_daemon_live(data_dir: &Path) -> (bool, Option<String>) {
    let pid_from_file = std::fs::read_to_string(data_dir.join("chronicle.pid"))
        .or_else(|_| std::fs::read_to_string(data_dir.join("kiroku.pid")))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    #[cfg(unix)]
    {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::net::UnixStream;
        use std::time::Duration;

        for sock in daemon_socket_candidates(data_dir) {
            if !sock.exists() {
                continue;
            }
            if let Ok(mut stream) = UnixStream::connect(&sock) {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(400)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(400)));
                let req = r#"{"default_agent_id":"default","thread_id":null,"request":{"jsonrpc":"2.0","id":0,"method":"daemon/version"}}"#;
                if stream.write_all(req.as_bytes()).is_ok()
                    && stream.write_all(b"\n").is_ok()
                    && stream.flush().is_ok()
                {
                    let mut reader = BufReader::new(stream);
                    let mut line = String::new();
                    if reader.read_line(&mut line).map(|n| n > 0).unwrap_or(false)
                        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&line)
                    {
                        let pid = val["response"]["result"]["pid"]
                            .as_u64()
                            .map(|p| p.to_string())
                            .or(pid_from_file);
                        return (true, pid);
                    }
                }
            }
        }
        (false, None)
    }
    #[cfg(not(unix))]
    {
        let alive = pid_from_file.is_some() && data_dir.join(".daemon.lock").exists();
        (alive, if alive { pid_from_file } else { None })
    }
}

fn compute_pending_by_agent(conn: &Connection) -> HashMap<String, (i64, i64)> {
    let mut map: HashMap<String, (i64, i64)> = HashMap::new();
    if has_table(conn, "consolidation_state")
        && let Ok(mut stmt) = conn.prepare(
            "SELECT lower(r.author_agent), count(DISTINCT r.conversation_id)
             FROM raw_index r
             LEFT JOIN consolidation_state c ON lower(c.agent_id) = lower(r.author_agent)
             WHERE r.author_agent != ''
               AND r.occurred_at > COALESCE(c.last_reviewed_at, '')
             GROUP BY lower(r.author_agent)",
        )
        && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
    {
        for (agent, cnt) in rows.flatten() {
            map.entry(agent).or_insert((0, 0)).0 = cnt;
        }
    }
    if has_table(conn, "chapter_episodes")
        && let Ok(mut stmt) = conn.prepare(
            "SELECT lower(e.author_agent), count(*)
             FROM episodes e
             WHERE e.archived = 0
               AND e.author_agent != ''
               AND NOT EXISTS (SELECT 1 FROM chapter_episodes ce WHERE ce.episode_id = e.id)
             GROUP BY lower(e.author_agent)",
        )
        && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
    {
        for (agent, cnt) in rows.flatten() {
            map.entry(agent).or_insert((0, 0)).1 = cnt;
        }
    }
    map
}

fn compute_pending_counts(conn: &Connection) -> (i64, i64) {
    let pending_sessions = if has_table(conn, "consolidation_state") {
        conn.query_row(
            "SELECT count(DISTINCT r.conversation_id)
             FROM raw_index r
             LEFT JOIN consolidation_state c ON c.agent_id = r.author_agent
             WHERE r.occurred_at > COALESCE(c.last_reviewed_at, '')",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
    } else {
        0
    };
    let unconsolidated_episodes = if has_table(conn, "chapter_episodes") {
        conn.query_row(
            "SELECT count(*)
             FROM episodes e
             WHERE e.archived = 0
               AND NOT EXISTS (SELECT 1 FROM chapter_episodes ce WHERE ce.episode_id = e.id)",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_or(0)
    } else {
        0
    };
    (pending_sessions, unconsolidated_episodes)
}

fn normalize_harness(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "agy" | "antigravity" | "t3" | "t3code" => "agy".to_string(),
        "claude" | "claude-code" | "claude_code" => "claude".to_string(),
        "codex" => "codex".to_string(),
        "opencode" | "open-code" => "opencode".to_string(),
        "grok" => "grok".to_string(),
        "hermes" | "hermes-agent" => "hermes".to_string(),
        "cursor" => "cursor".to_string(),
        "omp" | "pi" => "omp".to_string(),
        other => other.to_string(),
    }
}

fn infer_harness_from_raw(cid: &str, model: &str) -> Option<&'static str> {
    if cid.starts_with("cc:") {
        return Some("claude");
    }
    if cid.starts_with("cx:") {
        return Some("codex");
    }
    if cid.starts_with("gk:") {
        return Some("grok");
    }
    if cid.starts_with("oc:") || cid.starts_with("opencode:") {
        return Some("opencode");
    }
    if cid.starts_with("ag:") || cid.starts_with("agy:") {
        return Some("agy");
    }
    if cid.starts_with("cu:") || cid.starts_with("cursor:") {
        return Some("cursor");
    }
    if cid.starts_with("omp:") || cid.starts_with("pi:") {
        return Some("omp");
    }
    let ml = model.to_ascii_lowercase();
    if ml.contains("gemini")
        || ml.contains("neon")
        || ml
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|t| matches!(t, "helium" | "titanium" | "carbon" | "argon" | "hydrogen"))
    {
        return Some("agy");
    }
    if ml.contains("claude")
        || ml.contains("opus")
        || ml.contains("sonnet")
        || ml.contains("haiku")
        || ml.contains("fable")
    {
        return Some("claude");
    }
    if ml.contains("gpt-") || ml.contains("codex") || ml.contains("o3") || ml.contains("o4") {
        return Some("codex");
    }
    if ml.contains("grok") {
        return Some("grok");
    }
    if ml.contains("qwen") || ml.contains("savant") {
        return Some("opencode");
    }
    None
}

fn default_harness_for_agent(agent_id: &str) -> Option<&'static str> {
    match agent_id {
        "neon" | "gemini" | "helium" | "titanium" | "carbon" | "argon" | "hydrogen" => Some("agy"),
        "opus" | "mythos" | "sonnet" | "haiku" | "claude" => Some("claude"),
        "astra" | "sol" | "codex" => Some("codex"),
        "grok" => Some("grok"),
        "savant" | "qwen" | "opencode" => Some("opencode"),
        "hermes" | "leona" | "nell" | "hackbot" => Some("hermes"),
        "cursor" => Some("cursor"),
        "omp" | "pi" => Some("omp"),
        "user" => Some("user"),
        "group" => Some("group"),
        "raw_index" => Some("raw_index"),
        _ => None,
    }
}

fn find_avatar_in_dir(dir: &Path, stem: &str) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    for ext in ["png", "webp", "jpg", "jpeg", "svg"] {
        let p = dir.join(format!("{stem}.{ext}"));
        if let Some(uri) = read_avatar_data_uri(&p) {
            return Some(uri);
        }
    }
    None
}

fn validate_avatar_agent_id(raw: &str) -> Result<String> {
    let aid = raw.trim().to_ascii_lowercase();
    if aid.is_empty() || aid.len() > 48 {
        anyhow::bail!("Invalid agent id length for avatar");
    }
    if !aid
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
    {
        anyhow::bail!("Invalid characters in agent id for avatar");
    }
    Ok(aid)
}

fn decode_base64_strict(input: &str) -> Result<Vec<u8>> {
    let clean: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if clean.is_empty() || !clean.len().is_multiple_of(4) {
        anyhow::bail!("Malformed base64 payload");
    }
    let val = |b: u8| -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity((clean.len() / 4) * 3);
    let (chunks, _) = clean.as_chunks::<4>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let is_last = (idx + 1) * 4 == clean.len();
        let a = val(chunk[0]).ok_or_else(|| anyhow::anyhow!("Invalid base64 character"))?;
        let b = val(chunk[1]).ok_or_else(|| anyhow::anyhow!("Invalid base64 character"))?;
        let pad2 = chunk[2] == b'=';
        let pad3 = chunk[3] == b'=';
        if (pad2 && !pad3) || ((pad2 || pad3) && !is_last) {
            anyhow::bail!("Invalid base64 padding");
        }
        out.push((a << 2) | (b >> 4));
        if !pad2 {
            let c = val(chunk[2]).ok_or_else(|| anyhow::anyhow!("Invalid base64 character"))?;
            out.push((b << 4) | (c >> 2));
            if !pad3 {
                let d = val(chunk[3]).ok_or_else(|| anyhow::anyhow!("Invalid base64 character"))?;
                out.push((c << 6) | d);
            }
        }
    }
    Ok(out)
}

pub fn read_avatar_source_image(path: &Path) -> Result<PickedAvatarImage> {
    let meta =
        std::fs::metadata(path).with_context(|| format!("failed to inspect {}", path.display()))?;
    if !meta.is_file() || meta.len() == 0 {
        anyhow::bail!("Selected path is not a readable image file.");
    }
    if meta.len() > 12 * 1024 * 1024 {
        anyhow::bail!("Source image exceeds the 12 MiB limit.");
    }
    let bytes =
        std::fs::read(path).with_context(|| format!("failed to read {}", path.display()))?;
    let mime = detect_raster_image_mime(&bytes).ok_or_else(|| {
        anyhow::anyhow!("Unsupported image format. Choose a PNG, JPEG, WebP, or GIF image.")
    })?;
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "avatar".to_string());
    let data_uri = format!("data:{mime};base64,{}", encode_base64(&bytes));
    Ok(PickedAvatarImage {
        file_name,
        data_uri,
    })
}

fn detect_raster_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    None
}

fn read_avatar_data_uri(path: &Path) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > 1_048_576 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    let mime = detect_image_mime(&bytes)?;
    let b64 = encode_base64(&bytes);
    Some(format!("data:{mime};base64,{b64}"))
}

fn detect_image_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let trimmed = text.trim_start();
        if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg"))
        {
            return Some("image/svg+xml");
        }
    }
    None
}

fn read_hermes_profile_title(prof_dir: &Path) -> Option<String> {
    let raw = std::fs::read_to_string(prof_dir.join("profile.yaml")).ok()?;
    for line in raw.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("title:") {
            let clean = rest.trim().trim_matches('"').trim_matches('\'').trim();
            if !clean.is_empty() {
                return Some(clean.to_string());
            }
        }
    }
    None
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

fn has_table(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name = ?1 LIMIT 1",
        params![table],
        |_| Ok(true),
    )
    .unwrap_or(false)
}

fn is_contentless_fts(conn: &Connection, table: &str) -> bool {
    let sql: Option<String> = conn
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type='table' AND name = ?1 LIMIT 1",
            params![table],
            |r| r.get(0),
        )
        .ok();
    let Some(ddl) = sql else {
        return false;
    };
    let lower = ddl.to_ascii_lowercase();
    lower.contains("content=''") || lower.contains("content=\"\"") || lower.contains("content = ''")
}

const RAW_CONTENT_ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const MAX_RAW_CONTENT_DECODED_BYTES: usize = 32 * 1024 * 1024;

fn decode_raw_content_ref(val: ValueRef<'_>) -> rusqlite::Result<String> {
    match val {
        ValueRef::Null => Ok(String::new()),
        ValueRef::Text(bytes) => Ok(String::from_utf8_lossy(bytes).into_owned()),
        ValueRef::Blob(bytes) => {
            if bytes.len() >= 4 && bytes[0..4] == RAW_CONTENT_ZSTD_MAGIC {
                use std::io::Read;
                let decoder = zstd::stream::Decoder::new(bytes).map_err(|e| {
                    rusqlite::Error::UserFunctionError(Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("zstd decoder init failed: {e}"),
                    )))
                })?;
                let mut decoded = Vec::new();
                decoder
                    .take((MAX_RAW_CONTENT_DECODED_BYTES + 1) as u64)
                    .read_to_end(&mut decoded)
                    .map_err(|e| {
                        rusqlite::Error::UserFunctionError(Box::new(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("zstd decode failed: {e}"),
                        )))
                    })?;
                if decoded.len() > MAX_RAW_CONTENT_DECODED_BYTES {
                    return Err(rusqlite::Error::UserFunctionError(Box::new(
                        std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!(
                                "raw_index.content zstd frame exceeded {MAX_RAW_CONTENT_DECODED_BYTES} byte safety cap"
                            ),
                        ),
                    )));
                }
                String::from_utf8(decoded)
                    .map_err(|e| rusqlite::Error::UserFunctionError(Box::new(e)))
            } else {
                Ok(String::from_utf8_lossy(bytes).into_owned())
            }
        }
        ValueRef::Integer(i) => Ok(i.to_string()),
        ValueRef::Real(f) => Ok(f.to_string()),
    }
}

fn register_raw_content_scalar(conn: &Connection) -> Result<()> {
    conn.create_scalar_function(
        "kiroku_raw_text",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| decode_raw_content_ref(ctx.get_raw(0)),
    )
    .context("failed to register kiroku_raw_text scalar function")?;
    Ok(())
}

fn read_embedder_progress_config(data_dir: &Path) -> (String, String, i64) {
    let cfg_path = data_dir.join("config.toml");
    let raw = std::fs::read_to_string(&cfg_path).unwrap_or_default();
    let parsed = toml::from_str::<toml::Value>(&raw).ok();
    let emb = parsed.as_ref().and_then(|v| v.get("embedder"));
    let backend = emb
        .and_then(|t| t.get("backend"))
        .and_then(|v| v.as_str())
        .unwrap_or("onnx")
        .to_string();
    let model = emb
        .and_then(|t| t.get("model"))
        .and_then(|v| v.as_str())
        .unwrap_or("BAAI/bge-base-en-v1.5")
        .to_string();
    let dims = emb
        .and_then(|t| t.get("dims"))
        .and_then(|v| v.as_integer())
        .unwrap_or(0)
        .max(0);
    (backend, model, dims)
}

fn find_existing_ort_dylib(data_dir: &Path) -> Option<PathBuf> {
    let lib_name = if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else if cfg!(target_os = "windows") {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so"
    };
    let p = data_dir.join("lib").join(lib_name);
    p.is_file().then_some(p)
}

fn scan_custom_onnx_models(models_root: &Path) -> Vec<CustomEmbedderModelInfo> {
    let Ok(entries) = std::fs::read_dir(models_root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') {
            continue;
        }
        if BUILTIN_ONNX_MODELS
            .iter()
            .any(|spec| spec.dir_slug.eq_ignore_ascii_case(name))
        {
            continue;
        }
        if !path.join("tokenizer.json").is_file() {
            continue;
        }
        let mut onnx_file: Option<String> =
            ["model_int8.onnx", "model_optimized.onnx", "model.onnx"]
                .iter()
                .find(|cand| path.join(cand).is_file())
                .map(|s| (*s).to_string());
        if onnx_file.is_none()
            && let Ok(sub) = std::fs::read_dir(&path)
        {
            let mut found: Vec<String> = sub
                .flatten()
                .filter_map(|e| {
                    let p = e.path();
                    (p.is_file()
                        && p.extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("onnx")))
                    .then(|| e.file_name().to_string_lossy().into_owned())
                })
                .collect();
            found.sort();
            onnx_file = found.into_iter().next();
        }
        let Some(onnx_file) = onnx_file else {
            continue;
        };
        let dims_hint = std::fs::read_to_string(path.join("config.json"))
            .ok()
            .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
            .and_then(|v| {
                v.get("hidden_size")
                    .or_else(|| v.get("d_model"))
                    .or_else(|| v.get("embedding_size"))
                    .and_then(|n| n.as_u64())
                    .map(|n| n as usize)
            });
        out.push(CustomEmbedderModelInfo {
            id: name.to_string(),
            path: path.display().to_string(),
            onnx_file,
            dims_hint,
            disk_bytes: dir_size_bytes(&path),
        });
    }
    out.sort_by_key(|a| a.id.to_lowercase());
    out
}

fn canonical_execution_provider(raw: &str) -> Option<&'static str> {
    let norm = raw.trim().to_ascii_lowercase().replace('_', "-");
    match norm.as_str() {
        "" | "cpu" | "default" => Some("cpu"),
        "auto" => Some("auto"),
        "coreml" | "apple" | "apple-silicon" => Some("coreml"),
        "coreml-ane" | "ane" | "neural-engine" | "apple-ane" => Some("coreml-ane"),
        "coreml-gpu" | "metal" | "apple-gpu" => Some("coreml-gpu"),
        "cuda" | "nvidia" => Some("cuda"),
        "tensorrt" | "trt" => Some("tensorrt"),
        "rocm" | "amd" | "hip" => Some("rocm"),
        "migraphx" => Some("migraphx"),
        "directml" | "dml" | "dx12" => Some("directml"),
        "directml-npu" | "dml-npu" | "copilot-npu" => Some("directml-npu"),
        "openvino" | "intel" | "intel-npu" => Some("openvino"),
        "qnn" | "qualcomm" | "hexagon" | "snapdragon" => Some("qnn"),
        "xnnpack" => Some("xnnpack"),
        "webgpu" | "wgpu" => Some("webgpu"),
        "onednn" | "dnnl" => Some("onednn"),
        "acl" | "arm-compute" => Some("acl"),
        _ => None,
    }
}

fn normalize_execution_provider_lossy(raw: &str) -> String {
    canonical_execution_provider(raw)
        .unwrap_or("cpu")
        .to_string()
}

fn validate_execution_provider(raw: &str, field: &str) -> Result<String> {
    canonical_execution_provider(raw)
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("{field} has unsupported execution provider {raw:?}"))
}

fn parse_execution_provider_catalog(
    ep_val: Option<&serde_json::Value>,
    configured_fallback: &str,
    os_fallback: &str,
    arch_fallback: &str,
) -> ExecutionProviderCatalog {
    let configured_norm = normalize_execution_provider_lossy(configured_fallback);
    let Some(obj) = ep_val.and_then(|v| v.as_object()) else {
        return ExecutionProviderCatalog {
            os: os_fallback.to_string(),
            arch: arch_fallback.to_string(),
            configured: configured_norm,
            auto_resolved: "cpu".to_string(),
            active: None,
            ort_available_providers: vec!["CPUExecutionProvider".to_string()],
            providers: vec![ExecutionProviderOption {
                id: "cpu".to_string(),
                label: "CPU (Default — Portable INT8)".to_string(),
                ort_name: "CPUExecutionProvider".to_string(),
                accelerator_kind: "cpu".to_string(),
                os_targets: vec!["macos".into(), "linux".into(), "windows".into()],
                hardware_detected: true,
                compiled_in_ort: true,
                selectable: true,
                install_hint: "Always available in every ONNX Runtime build.".to_string(),
            }],
        };
    };

    let str_field = |k: &str, def: &str| {
        obj.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or(def)
            .to_string()
    };
    let ort_available_providers = obj
        .get("ort_available_providers")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let providers: Vec<ExecutionProviderOption> = obj
        .get("providers")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let o = item.as_object()?;
                    let id = o.get("id")?.as_str()?.to_string();
                    Some(ExecutionProviderOption {
                        id,
                        label: o
                            .get("label")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        ort_name: o
                            .get("ort_name")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                        accelerator_kind: o
                            .get("accelerator_kind")
                            .and_then(|v| v.as_str())
                            .unwrap_or("cpu")
                            .to_string(),
                        os_targets: o
                            .get("os_targets")
                            .and_then(|v| v.as_array())
                            .map(|t| {
                                t.iter()
                                    .filter_map(|s| s.as_str().map(str::to_string))
                                    .collect()
                            })
                            .unwrap_or_default(),
                        hardware_detected: o
                            .get("hardware_detected")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        compiled_in_ort: o
                            .get("compiled_in_ort")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        selectable: o
                            .get("selectable")
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false),
                        install_hint: o
                            .get("install_hint")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    ExecutionProviderCatalog {
        os: str_field("os", os_fallback),
        arch: str_field("arch", arch_fallback),
        configured: normalize_execution_provider_lossy(&str_field("configured", &configured_norm)),
        auto_resolved: normalize_execution_provider_lossy(&str_field("auto_resolved", "cpu")),
        active: obj
            .get("active")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        ort_available_providers,
        providers,
    }
}

fn resolve_canonical_embedder_model(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "BAAI/bge-base-en-v1.5".into();
    }
    let lower = trimmed.to_ascii_lowercase();
    for m in BUILTIN_ONNX_MODELS {
        if m.preset.eq_ignore_ascii_case(&lower) || m.model_id.eq_ignore_ascii_case(trimmed) {
            return m.model_id.to_string();
        }
    }
    trimmed.to_string()
}

fn is_embed_lock_active(data_dir: &Path) -> bool {
    let lock_path = data_dir.join(".embed_missing.lock");
    if !lock_path.exists() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let Ok(file) = std::fs::OpenOptions::new().read(true).open(&lock_path) else {
            return false;
        };
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            unsafe {
                let _ = libc::flock(file.as_raw_fd(), libc::LOCK_UN);
            }
            return false;
        }
        let err = std::io::Error::last_os_error();
        err.raw_os_error() == Some(libc::EWOULDBLOCK)
            || err.kind() == std::io::ErrorKind::WouldBlock
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&lock_path)
        {
            Ok(_) => false,
            Err(e) => matches!(e.raw_os_error(), Some(32) | Some(33)),
        }
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn is_evidence_rel(rel: &str) -> bool {
    matches!(
        rel,
        "observed_directly"
            | "derived_from"
            | "independently_reproduced"
            | "contradicts"
            | "supersedes"
    )
}

fn graph_has_rigor_data(nodes: &[GraphNode], edges: &[CausalEdge]) -> bool {
    nodes
        .iter()
        .any(|n| n.epistemic_status.is_some() || n.investigation_status.is_some())
        || edges.iter().any(|e| is_evidence_rel(&e.rel_type))
}

fn lookup_item_label(conn: &Connection, id: &str) -> (String, String) {
    if let Ok(title) = conn.query_row(
        "SELECT title FROM episodes WHERE id = ?1",
        params![id],
        |r| r.get::<_, String>(0),
    ) {
        return ("episode".to_string(), title);
    }
    if let Ok(title) = conn.query_row(
        "SELECT title FROM chapters WHERE id = ?1",
        params![id],
        |r| r.get::<_, String>(0),
    ) {
        return ("chapter".to_string(), title);
    }
    if let Ok((s, p)) = conn.query_row(
        "SELECT subject, predicate FROM facts WHERE id = ?1",
        params![id],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
    ) {
        return ("fact".to_string(), format!("{s}.{p}"));
    }
    ("ref".to_string(), id.to_string())
}

fn parse_episode_row(
    r: &rusqlite::Row<'_>,
    link_counts: &HashMap<String, i64>,
) -> rusqlite::Result<EpisodeRow> {
    let id: String = r.get(0)?;
    let narrative: String = r.get(4)?;
    let tags_json: String = r.get(10)?;
    let people_json: String = r.get(11)?;
    let projects_json: String = r.get(12)?;
    let pinned_i: i64 = r.get(9)?;
    let link_count = *link_counts.get(&id).unwrap_or(&0);
    Ok(EpisodeRow {
        id,
        occurred_at: r.get(1)?,
        local_date: r.get(2)?,
        title: r.get(3)?,
        snippet: truncate_chars(&narrative, 180),
        narrative,
        author_agent: r.get(5)?,
        category: r.get(6)?,
        significance: r.get(7)?,
        mood: r.get(8)?,
        pinned: pinned_i != 0,
        tags: serde_json::from_str(&tags_json).unwrap_or_default(),
        people: serde_json::from_str(&people_json).unwrap_or_default(),
        projects: serde_json::from_str(&projects_json).unwrap_or_default(),
        link_count,
        epistemic_status: r.get(13)?,
        investigation_status: r.get(14)?,
        evidence_basis: r.get(15)?,
        evidence_ref: r.get(16)?,
        rival_refutation: r.get(17)?,
        reconsider_if: r.get(18)?,
    })
}

pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    let single_line = s.replace('\n', " ");
    let mut out = String::new();
    for (i, ch) in single_line.chars().enumerate() {
        if i >= max_chars {
            out.push('…');
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "kiroku-desktop-data-{tag}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn init_base_v3(db_path: &Path) {
        let conn = Connection::open(db_path).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE episodes (
                id TEXT PRIMARY KEY,
                occurred_at TEXT NOT NULL,
                local_date TEXT NOT NULL,
                title TEXT NOT NULL,
                narrative TEXT NOT NULL,
                author_agent TEXT NOT NULL,
                category TEXT NOT NULL,
                significance TEXT NOT NULL,
                mood TEXT,
                pinned INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                tags_json TEXT NOT NULL DEFAULT '[]',
                people_json TEXT NOT NULL DEFAULT '[]',
                projects_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE VIRTUAL TABLE episodes_fts USING fts5(id UNINDEXED, title, narrative);
            CREATE TABLE chapters (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                author_agent TEXT NOT NULL,
                end_date TEXT NOT NULL,
                level TEXT NOT NULL,
                summary TEXT NOT NULL,
                archived INTEGER NOT NULL DEFAULT 0,
                start_date TEXT NOT NULL,
                tags_json TEXT NOT NULL DEFAULT '[]',
                created_at TEXT NOT NULL
            );
            CREATE TABLE facts (
                id TEXT PRIMARY KEY,
                subject TEXT NOT NULL,
                predicate TEXT NOT NULL,
                object TEXT NOT NULL,
                scope TEXT NOT NULL,
                author_agent TEXT NOT NULL,
                confidence REAL NOT NULL DEFAULT 1.0,
                valid_from TEXT NOT NULL,
                valid_to TEXT,
                superseded_by TEXT,
                source_episode_id TEXT,
                notes TEXT NOT NULL DEFAULT '',
                recorded_at TEXT NOT NULL
            );
            CREATE TABLE raw_index (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                step_index INTEGER NOT NULL,
                role TEXT NOT NULL,
                local_date TEXT NOT NULL,
                occurred_at TEXT NOT NULL,
                thread_title TEXT NOT NULL,
                workspace TEXT NOT NULL,
                author_agent TEXT NOT NULL,
                model_name TEXT NOT NULL,
                thread_kind TEXT NOT NULL,
                content TEXT NOT NULL,
                char_count INTEGER NOT NULL
            );
            CREATE TABLE causal_links (
                src_type TEXT NOT NULL,
                src_id TEXT NOT NULL,
                rel_type TEXT NOT NULL,
                target_id TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            CREATE TABLE core_memory (
                scope TEXT NOT NULL,
                section TEXT NOT NULL,
                content TEXT NOT NULL,
                version INTEGER NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE integrity_heads (
                scope TEXT PRIMARY KEY,
                head_seq INTEGER NOT NULL,
                head_hash TEXT NOT NULL,
                algo TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE agents (
                agent_id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL
            );
            CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL
            );
            INSERT INTO schema_migrations VALUES (3, 'v3_chunked_embeddings');
            INSERT INTO episodes VALUES (
                'ep-v3-1', '2026-12-20T10:00:00Z', '2026-12-20', 'Legacy Episode',
                'A pre-v4 episode.', 'neon', 'engineering', 'high', NULL, 0, 0,
                '["kiroku"]', '[]', '["kiroku"]'
            );
            INSERT INTO facts VALUES (
                'fact-v3-1', 'Kiroku', 'latest_release', 'v1.4.2', 'group', 'neon',
                1.0, '2026-12-20T10:00:00Z', NULL, NULL, 'ep-v3-1', '', '2026-12-20T10:00:00Z'
            );
            "#,
        )
        .unwrap();
    }

    #[test]
    fn test_schema_v3_read_only_graceful_fallback() {
        let dir = temp_dir("v3");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);

        let store = DesktopStore::new(db);
        let ov = store.overview().unwrap();
        assert!(!ov.has_rigor_schema);
        assert_eq!(ov.rigor_tagged_count, 0);
        assert_eq!(ov.rigor_open_cues, 0);

        let eps = store.list_episodes(None, None, None, None, 50, 0).unwrap();
        assert_eq!(eps.len(), 1);
        assert!(eps[0].epistemic_status.is_none());

        let filtered = store
            .list_episodes(None, None, None, Some("confirmed"), 50, 0)
            .unwrap();
        assert!(filtered.is_empty());

        let facts = store.list_facts(true, 200, 0).unwrap();
        assert_eq!(facts.len(), 1);
        assert!(facts[0].epistemic_status.is_none());

        let g = store.full_constellation().unwrap();
        assert!(!g.has_rigor_data);

        let details = store.item_evidence_details("episode", "ep-v3-1").unwrap();
        assert!(details.edges.is_empty());
        assert!(details.transitions.is_empty());

        let rig = store.rigor_snapshot().unwrap();
        assert!(!rig.has_schema);
        assert_eq!(rig.mode, "off");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_schema_v4_rigor_wiring_and_config_parsing() {
        let dir = temp_dir("v4");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        std::fs::write(
            dir.join("config.toml"),
            r#"
[rigor]
mode = "advisory"
categories = ["engineering", "research"]
projects = ["kiroku"]
fact_scope = "projects_only"
prior_art_on_write = true
prior_art_top_k = 5
eureka_wake_sleep = true
"#,
        )
        .unwrap();

        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            r#"
            ALTER TABLE episodes ADD COLUMN epistemic_status TEXT;
            ALTER TABLE episodes ADD COLUMN investigation_status TEXT;
            ALTER TABLE episodes ADD COLUMN evidence_basis TEXT;
            ALTER TABLE episodes ADD COLUMN evidence_ref TEXT;
            ALTER TABLE episodes ADD COLUMN rival_refutation TEXT;
            ALTER TABLE episodes ADD COLUMN reconsider_if TEXT;
            ALTER TABLE facts ADD COLUMN epistemic_status TEXT;
            ALTER TABLE facts ADD COLUMN investigation_status TEXT;
            ALTER TABLE facts ADD COLUMN evidence_basis TEXT;
            ALTER TABLE facts ADD COLUMN evidence_ref TEXT;
            ALTER TABLE facts ADD COLUMN rival_refutation TEXT;
            ALTER TABLE facts ADD COLUMN reconsider_if TEXT;
            CREATE TABLE epistemic_transitions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                scope TEXT NOT NULL DEFAULT 'group',
                item_type TEXT NOT NULL,
                item_id TEXT NOT NULL,
                actor_agent TEXT NOT NULL,
                from_epistemic_status TEXT,
                to_epistemic_status TEXT,
                from_investigation_status TEXT,
                to_investigation_status TEXT,
                evidence_ref TEXT,
                rival_refutation TEXT,
                reconsider_if TEXT,
                reason TEXT NOT NULL DEFAULT '',
                transitioned_at TEXT NOT NULL
            );
            CREATE TABLE rigor_cues (
                id TEXT PRIMARY KEY,
                agent_id TEXT NOT NULL,
                cue_kind TEXT NOT NULL,
                item_type TEXT,
                item_id TEXT,
                trigger_item_id TEXT,
                summary TEXT NOT NULL,
                status TEXT NOT NULL DEFAULT 'open',
                created_at TEXT NOT NULL,
                resolved_at TEXT,
                resolved_by TEXT,
                resolution_note TEXT NOT NULL DEFAULT ''
            );
            INSERT INTO schema_migrations VALUES (4, 'v4_research_rigor_and_genealogy');
            INSERT INTO episodes VALUES (
                'ep-v4-1', '2026-12-21T10:00:00Z', '2026-12-21', 'Confirmed Benchmark',
                'Measured 1.6x speedup.', 'neon', 'engineering', 'high', NULL, 1, 0,
                '["bench"]', '[]', '["kiroku"]',
                'confirmed', 'active', 'observed_directly', 'commit:abc1234', 'Ruled out cache warmup artifact', NULL
            );
            INSERT INTO episodes VALUES (
                'ep-v4-2', '2026-12-21T11:00:00Z', '2026-12-21', 'Parked Int4 Quant Idea',
                'Deferred pending M3 Metal kernel.', 'opus', 'research', 'medium', NULL, 0, 0,
                '["quant"]', '[]', '["kiroku"]',
                'speculation', 'parked', 'derived', NULL, NULL, 'Revisit if Metal int4 kernel lands'
            );
            INSERT INTO causal_links VALUES (
                'episode', 'ep-v4-2', 'derived_from', 'ep-v4-1', '2026-12-21T11:00:00Z'
            );
            INSERT INTO epistemic_transitions (
                scope, item_type, item_id, actor_agent,
                from_epistemic_status, to_epistemic_status,
                from_investigation_status, to_investigation_status,
                evidence_ref, reason, transitioned_at
            ) VALUES (
                'group', 'episode', 'ep-v4-1', 'neon',
                'inferred', 'confirmed', 'active', 'active',
                'commit:abc1234', 'Verified benchmark across 5 runs', '2026-12-21T10:05:00Z'
            );
            INSERT INTO rigor_cues VALUES (
                'cue-1', 'neon', 'morning_eureka', 'episode', 'ep-v4-2', 'ep-v4-1',
                'Fresh confirmed benchmark may unlock parked int4 idea', 'open',
                '2026-12-21T11:30:00Z', NULL, NULL, ''
            );
            UPDATE facts SET epistemic_status='confirmed', evidence_ref='tag:v1.4.2' WHERE id='fact-v3-1';
            "#,
        )
        .unwrap();
        drop(conn);

        let store = DesktopStore::new(db);
        let ov = store.overview().unwrap();
        assert!(ov.has_rigor_schema);
        assert_eq!(ov.rigor_tagged_count, 3);
        assert_eq!(ov.rigor_open_cues, 1);

        let conf = store
            .list_episodes(None, None, None, Some("confirmed"), 50, 0)
            .unwrap();
        assert_eq!(conf.len(), 1);
        assert_eq!(conf[0].id, "ep-v4-1");
        assert_eq!(conf[0].evidence_ref.as_deref(), Some("commit:abc1234"));

        let parked = store
            .list_episodes(None, None, None, Some("parked"), 50, 0)
            .unwrap();
        assert_eq!(parked.len(), 1);
        assert_eq!(parked[0].id, "ep-v4-2");
        assert_eq!(
            parked[0].reconsider_if.as_deref(),
            Some("Revisit if Metal int4 kernel lands")
        );

        let g = store.causal_graph(Some("ep-v4-1")).unwrap();
        assert!(g.has_rigor_data);
        assert_eq!(g.edges.len(), 1);
        assert_eq!(g.edges[0].rel_type, "derived_from");

        let details = store.item_evidence_details("episode", "ep-v4-1").unwrap();
        assert_eq!(details.edges.len(), 1);
        assert_eq!(details.edges[0].direction, "incoming");
        assert_eq!(details.transitions.len(), 1);
        assert_eq!(
            details.transitions[0].to_epistemic_status.as_deref(),
            Some("confirmed")
        );

        let rig = store.rigor_snapshot().unwrap();
        assert!(rig.has_schema);
        assert_eq!(rig.mode, "advisory");
        assert_eq!(rig.tagged_episodes, 2);
        assert_eq!(rig.tagged_facts, 1);
        assert_eq!(rig.evidence_links, 1);
        assert_eq!(rig.transitions_count, 1);
        assert_eq!(rig.open_cues_count, 1);
        assert_eq!(rig.eureka_open, 1);
        assert_eq!(rig.entropy.confirmed, 2);
        assert_eq!(rig.entropy.speculation, 1);
        assert!(rig.entropy.normalized_entropy > 0.0);

        let cfg = store.read_config_redacted().unwrap();
        assert_eq!(cfg.rigor_mode, "advisory");
        assert_eq!(cfg.rigor_fact_scope, "projects_only");
        assert_eq!(cfg.rigor_prior_art_top_k, 5);
        assert!(cfg.rigor_eureka_wake_sleep);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_agent_identities_avatar_and_harness_resolution() {
        assert_eq!(encode_base64(b"hi!"), "aGkh");
        assert_eq!(
            detect_image_mime(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00]),
            Some("image/png")
        );
        assert_eq!(
            detect_image_mime(b"<svg viewBox=\"0 0 1 1\"></svg>"),
            Some("image/svg+xml")
        );
        assert_eq!(detect_image_mime(b"not an image"), None);
        assert_eq!(normalize_harness("antigravity"), "agy");
        assert_eq!(infer_harness_from_raw("cx:abc", ""), Some("codex"));
        assert_eq!(
            infer_harness_from_raw("t3:thread:1", "claude-opus-4-6"),
            Some("claude")
        );

        let dir =
            std::env::temp_dir().join(format!("kiroku_desktop_avatars_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("avatars")).unwrap();
        let db = dir.join("chronicle.db");
        init_base_v3(&db);

        std::fs::write(
            dir.join("config.toml"),
            r#"
[[sleep.agents]]
agent_id = "neon"
harness = "agy"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("avatars/neon.png"),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x01, 0x02],
        )
        .unwrap();

        let store = DesktopStore::new(db);
        let ids = store.agent_identities().unwrap();
        let neon = ids
            .iter()
            .find(|i| i.agent_id == "neon")
            .expect("neon identity");
        assert_eq!(neon.harness.as_deref(), Some("agy"));
        assert_eq!(neon.avatar_source.as_deref(), Some("kiroku_avatars"));
        assert!(
            neon.avatar_data_uri
                .as_deref()
                .unwrap_or_default()
                .starts_with("data:image/png;base64,")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_p0_security_and_platform_guards() {
        // Credentials stripped from reranker URLs
        assert_eq!(
            sanitize_url_credentials("https://user:supersecret@api.example.com/rerank"),
            "https://***@api.example.com/rerank"
        );
        assert_eq!(
            sanitize_url_credentials("http://127.0.0.1:8080/rerank"),
            "http://127.0.0.1:8080/rerank"
        );

        // Unplugged external volume never falsely reported mounted just because /Volumes exists
        assert!(!is_mount_available(Path::new(
            "/Volumes/__kiroku_nonexistent_test_drive__/backups"
        )));

        // Malformed config.toml surfaces config_error instead of silently hiding it
        let dir = temp_dir("malformed_cfg");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        std::fs::write(dir.join("config.toml"), "[defaults\nbroken = [1, 2").unwrap();
        let store = DesktopStore::new(db);
        let cfg = store.read_config_redacted().unwrap();
        assert!(cfg.exists);
        assert!(
            cfg.config_error
                .as_deref()
                .unwrap_or_default()
                .contains("config.toml parse error")
        );

        // Structured MCP wiring check rejects bare substring mentions in unrelated keys
        let bogus = dir.join("claude.json");
        std::fs::write(&bogus, r#"{"notes": "mentions kiroku in prose only"}"#).unwrap();
        assert!(!is_kiroku_mcp_wired("claude", &bogus));
        let wired = dir.join("claude_wired.json");
        std::fs::write(
            &wired,
            r#"{"mcpServers": {"kiroku": {"command": "kiroku"}}}"#,
        )
        .unwrap();
        assert!(is_kiroku_mcp_wired("claude", &wired));

        // Native Hermes MemoryProvider plugin detection checks named profile plugins too
        let hermes_root = dir.join(".hermes");
        let leona_plugin = hermes_root
            .join("profiles")
            .join("leona")
            .join("plugins")
            .join("kiroku");
        std::fs::create_dir_all(&leona_plugin).unwrap();
        std::fs::write(hermes_root.join("config.yaml"), "model: default\n").unwrap();
        std::fs::write(leona_plugin.join("plugin.yaml"), "name: kiroku\n").unwrap();
        assert!(is_kiroku_mcp_wired(
            "hermes",
            &hermes_root.join("config.yaml")
        ));

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// `(kind, id, haystack)` for every seeded row: the soak test's independent oracle.
    type Seeded = Vec<(&'static str, String, String)>;

    const DEEP_PHRASE: &str = "the Obsidian Lantern protocol";

    fn seed_search_store(db: &Path, rows_per_kind: usize) -> Seeded {
        init_base_v3(db);
        let mut conn = Connection::open(db).unwrap();
        conn.execute_batch(
            "DELETE FROM episodes; DELETE FROM facts;
             CREATE VIRTUAL TABLE raw_index_fts USING fts5(
                 id UNINDEXED, thread_title, content, local_date, role,
                 tokenize='porter unicode61');",
        )
        .unwrap();
        let tx = conn.transaction().unwrap();
        let mut seeded: Seeded = Vec::new();

        const WORDS: [&str; 16] = [
            "Kiroku",
            "sub-agent",
            "chain-v2",
            "v1.4.4",
            "running",
            "100%",
            "foo_bar",
            "fooXbar",
            "/Users/test/config.toml",
            "記録エンジン",
            "École",
            "AND",
            "NOT",
            "render()",
            "\"quoted\"",
            "it's",
        ];
        let filler = "Lorem ipsum dolor sit amet. ".repeat(80); // > 2,000 chars
        for i in 0..rows_per_kind {
            let w = |k: usize| WORDS[(i * (2 * k + 1) + i / 16 + k) % WORDS.len()];
            let title = format!("Item {i} {} {}", w(0), w(1));
            let mut body = format!("{} then {}\nand {} plus {}", w(2), w(3), w(4), w(5));
            if i % 50 == 7 {
                body = format!("{filler}{DEEP_PHRASE} {} {filler}", w(2));
            }
            let day = format!("2026-12-{:02}", i % 28 + 1);
            let at = format!("{day}T{:02}:00:00Z", i % 24);
            let agent = ["neon", "opus", "helium"][i % 3];

            let id = format!("ep-{i}");
            let archived = i64::from(i % 40 == 39);
            tx.execute(
                "INSERT INTO episodes VALUES (?1,?2,?3,?4,?5,?6,'engineering','high',NULL,0,?7,'[\"tagged\"]','[]','[\"Proj\"]')",
                params![id, at, day, title, body, agent, archived],
            )
            .unwrap();
            if archived == 0 {
                let hay = format!(
                    "{title} {body} [\"tagged\"] [] [\"Proj\"] engineering  {agent} {day} {id}"
                );
                seeded.push(("episode", id, hay));
            }

            let id = format!("ch-{i}");
            tx.execute(
                "INSERT INTO chapters VALUES (?1,?2,?3,?4,'week',?5,0,?4,'[\"arc\"]',?6)",
                params![id, title, agent, day, body, at],
            )
            .unwrap();
            let hay = format!("{title} {body} [\"arc\"] week {agent} {day} {day} {id}");
            seeded.push(("chapter", id, hay));

            let id = format!("fact-{i}");
            let retired = (i % 5 == 0).then_some(at.as_str());
            tx.execute(
                "INSERT INTO facts VALUES (?1,?2,?3,?4,'group',?5,1.0,?6,?7,NULL,NULL,'noted',?6)",
                params![id, w(0), "status", body, agent, at, retired],
            )
            .unwrap();
            let hay = format!("{}.status {body} — noted group {agent} {day} {id}", w(0));
            seeded.push(("fact", id, hay));

            let section = format!("section_{i}");
            tx.execute(
                "INSERT INTO core_memory VALUES (?1,?2,?3,1,?4)",
                params![agent, section, body, at],
            )
            .unwrap();
            let id = format!("{agent}:{section}");
            seeded.push(("core", id.clone(), format!("{section} {body} {id}")));

            let id = format!("raw-{i}");
            tx.execute(
                "INSERT INTO raw_index VALUES (?1,'conv',?2,'user',?3,?4,?5,'ws/Repo',?6,'gemini-4-helium','direct',?7,?8)",
                params![id, i as i64, day, at, title, agent, body, body.len() as i64],
            )
            .unwrap();
            tx.execute(
                "INSERT INTO raw_index_fts VALUES (?1,?2,?3,?4,'user')",
                params![id, title, body, day],
            )
            .unwrap();
            let hay = format!("{title} {body} ws/Repo {agent} gemini-4-helium");
            seeded.push(("raw", id, hay));
        }
        tx.commit().unwrap();
        seeded
    }

    fn expected_ids(seeded: &Seeded, kind: &str, needles: &[&str]) -> BTreeSet<String> {
        seeded
            .iter()
            .filter(|(k, _, hay)| {
                let hay = hay.to_lowercase();
                *k == kind && needles.iter().all(|n| hay.contains(&n.to_lowercase()))
            })
            .map(|(_, id, _)| id.clone())
            .collect()
    }

    const KINDS: [&str; 5] = ["episode", "chapter", "fact", "core", "raw"];

    #[test]
    fn test_spotlight_search_soak_phrases_partials_and_all_sources() {
        let dir = temp_dir("soak");
        let db = dir.join("chronicle.db");
        // 140 rows per kind stays under the candidate cap, so hits must equal the oracle exactly.
        let seeded = seed_search_store(&db, 140);
        let store = DesktopStore::new(db.clone());

        // (query as typed, substrings the oracle requires)
        let queries: Vec<(&str, Vec<&str>)> = vec![
            ("kiroku", vec!["kiroku"]),
            ("KIROKU", vec!["kiroku"]),
            ("kiro", vec!["kiro"]),
            ("iroku", vec!["iroku"]),
            ("sub-ag", vec!["sub-ag"]),
            ("sub-agent", vec!["sub-agent"]),
            ("SUB-AGENT", vec!["sub-agent"]),
            ("-agent", vec!["-agent"]),
            ("v1.4.4", vec!["v1.4.4"]),
            ("v1.4", vec!["v1.4"]),
            ("1.4.", vec!["1.4."]),
            ("chain-v2", vec!["chain-v2"]),
            ("chain-v", vec!["chain-v"]),
            ("ain-v2", vec!["ain-v2"]),
            ("running", vec!["running"]),
            ("runn", vec!["runn"]),
            ("runs", vec!["runs"]),
            ("100%", vec!["100%"]),
            ("%", vec!["%"]),
            ("_", vec!["_"]),
            ("foo_bar", vec!["foo_bar"]),
            ("foo%bar", vec!["foo%bar"]),
            ("fooxbar", vec!["fooxbar"]),
            ("foo", vec!["foo"]),
            ("AND", vec!["and"]),
            ("OR", vec!["or"]),
            ("NOT", vec!["not"]),
            ("NOT kiroku", vec!["not", "kiroku"]),
            ("kiroku AND", vec!["kiroku", "and"]),
            ("NEAR(kiroku running)", vec!["near(kiroku", "running)"]),
            ("()", vec!["()"]),
            ("(", vec!["("]),
            ("*", vec!["*"]),
            ("kiro*", vec!["kiro*"]),
            ("title:kiroku", vec!["title:kiroku"]),
            ("^kiroku", vec!["^kiroku"]),
            ("render()", vec!["render()"]),
            ("\"", vec!["\""]),
            ("\"foo\"", vec!["foo"]),
            ("\"quoted\"", vec!["quoted"]),
            ("\"kiroku", vec!["kiroku"]),
            ("“sub-agent”", vec!["sub-agent"]),
            ("it's", vec!["it's"]),
            ("'; DROP TABLE episodes; --", vec!["';", "drop", "table"]),
            ("/Users/test/config.toml", vec!["/users/test/config.toml"]),
            ("test/config", vec!["test/config"]),
            ("\\", vec!["\\"]),
            ("記録", vec!["記録"]),
            ("録エンジ", vec!["録エンジ"]),
            ("école", vec!["école"]),
            ("ÉCOLE", vec!["école"]),
            ("éCoLe kiroku", vec!["école", "kiroku"]),
            ("running kiroku", vec!["running", "kiroku"]),
            ("  kiroku \n\t running  ", vec!["running", "kiroku"]),
            ("plus kiroku item", vec!["plus", "kiroku", "item"]),
            ("lantern obsidian", vec!["lantern", "obsidian"]),
            ("obsidian lantern", vec!["obsidian", "lantern"]),
            ("lantern proto", vec!["lantern", "proto"]),
            ("helium", vec!["helium"]),
            ("tagged proj", vec!["tagged", "proj"]),
            ("retired", vec!["retired"]),
            ("ws/repo", vec!["ws/repo"]),
            ("zzz-no-such-thing", vec!["zzz-no-such-thing"]),
            ("🦀", vec!["🦀"]),
            ("İ", vec!["İ"]),
            ("nul\0byte", vec!["nul\0byte"]),
        ];
        assert!(queries.len() >= 50);

        let mut productive = 0;
        let mut baseline: Vec<String> = Vec::new();
        for (query, needles) in &queries {
            let all = store.spotlight_search(query, None, 150).unwrap();
            baseline.push(serde_json::to_string(&all.hits).unwrap());
            assert_eq!(all.counts.len(), 5);
            let mut total = 0;
            for kind in KINDS {
                let want = expected_ids(&seeded, kind, needles);
                let got = store.spotlight_search(query, Some(kind), 150).unwrap();
                assert_eq!(got.counts, all.counts, "counts ignore the kind filter");
                assert_eq!(got.counts[kind], want.len(), "{query:?} {kind} count");
                assert!(got.hits.iter().all(|h| h.kind == kind));
                let ids: BTreeSet<String> = got.hits.iter().map(|h| h.id.clone()).collect();
                assert_eq!(ids.len(), got.hits.len(), "{query:?} {kind} duplicates");
                assert_eq!(ids, want, "{query:?} {kind} ids");
                total += want.len();
            }
            assert_eq!(all.total, total);
            assert_eq!(all.hits.len(), total.min(150));
            assert!(
                all.hits.windows(2).all(|w| {
                    (w[0].score, &w[0].occurred_at) >= (w[1].score, &w[1].occurred_at)
                })
            );
            productive += usize::from(total > 0);

            // The feed uses the same predicate.
            let feed: BTreeSet<String> = store
                .list_episodes(Some(query), None, None, None, 250, 0)
                .unwrap()
                .into_iter()
                .map(|e| e.id)
                .collect();
            assert_eq!(feed, expected_ids(&seeded, "episode", needles), "{query:?}");
        }
        assert!(productive >= 40, "only {productive} queries matched rows");

        // Repeats are byte-identical, with or without the optional FTS table.
        for round in 0..3 {
            if round == 2 {
                let conn = Connection::open(&db).unwrap();
                conn.execute_batch("DROP TABLE raw_index_fts").unwrap();
            }
            for ((query, _), want) in queries.iter().zip(&baseline) {
                let again = store.spotlight_search(query, None, 150).unwrap();
                assert_eq!(&serde_json::to_string(&again.hits).unwrap(), want);
            }
        }

        // Blank queries are empty, not "everything"; unknown kinds mean no filter.
        for blank in ["", "   ", "\n\t"] {
            let r = store.spotlight_search(blank, None, 60).unwrap();
            assert_eq!((r.total, r.hits.len(), r.counts.len()), (0, 0, 5));
        }
        let any = store.spotlight_search("kiroku", Some("all"), 60).unwrap();
        assert_eq!(any.hits.len(), 60);
        assert_eq!(
            store
                .spotlight_search("kiroku", None, 0)
                .unwrap()
                .hits
                .len(),
            1
        );

        // A pasted wall of text neither panics nor trips SQLite's expression limits.
        let wall: String = (0..5000).map(|i| format!("wörd{i} ")).collect();
        assert_eq!(store.spotlight_search(&wall, None, 60).unwrap().total, 0);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_spotlight_ranking_and_deep_excerpts() {
        let dir = temp_dir("rank");
        let db = dir.join("chronicle.db");
        seed_search_store(&db, 200);
        let conn = Connection::open(&db).unwrap();
        // Older than every other match, and its only full phrase is wrapped across lines.
        conn.execute_batch(
            "INSERT INTO raw_index VALUES ('raw-wrapped','c',0,'user','2026-01-01',
                 '2026-01-01T00:00:00Z','Old','ws','neon','m','direct',
                 'before plus' || char(10) || 'item zebra',1);
             INSERT INTO raw_index_fts VALUES ('raw-wrapped','Old',
                 'before plus' || char(10) || 'item zebra','2026-01-01','user');
             INSERT INTO raw_index VALUES ('raw-title','c',1,'user','2026-01-01',
                 '2026-01-01T00:00:00Z','Plus Item heading','ws','neon','m','direct','x',1);
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 160)
             INSERT INTO raw_index SELECT 'pony-' || i,'p',i,'user','2026-01-02',
                 '2026-01-02T00:00:00Z','P','ws','neon','m','direct','ponies ' || i,1 FROM n;
             INSERT INTO raw_index VALUES ('raw-stem','p',0,'user','2026-01-02',
                 '2026-01-02T00:00:00Z','P','ws','neon','m','direct','pony',1);
             INSERT INTO raw_index_fts SELECT id,thread_title,content,local_date,role
                 FROM raw_index WHERE conversation_id = 'p';",
        )
        .unwrap();
        drop(conn);
        let store = DesktopStore::new(db);

        // More raw matches than the candidate cap: counts stay exact and the best old rows
        // still surface instead of being cut off by recency.
        let r = store
            .spotlight_search("plus item", Some("raw"), 150)
            .unwrap();
        assert!(r.counts["raw"] > CANDIDATE_CAP);
        assert_eq!(r.hits.len(), 150);
        assert_eq!((r.hits[0].id.as_str(), r.hits[0].score), ("raw-title", 165));
        assert_eq!(
            (r.hits[1].id.as_str(), r.hits[1].score),
            ("raw-wrapped", 70)
        );

        // Porter stems `pony` and `ponies` alike; only rows with the literal text count, once each.
        let r = store.spotlight_search("ponies", Some("raw"), 150).unwrap();
        assert_eq!((r.counts["raw"], r.hits.len()), (160, 150));
        let ids: BTreeSet<&str> = r.hits.iter().map(|h| h.id.as_str()).collect();
        assert_eq!(ids.len(), 150);
        assert!(!ids.contains("raw-stem"));

        // Active facts outrank otherwise equal retired ones and are labelled apart.
        let r = store.spotlight_search("status", Some("fact"), 150).unwrap();
        for h in &r.hits {
            let retired = h.meta == "group · retired";
            assert_eq!(h.score, if retired { 195 } else { 205 }, "{}", h.meta);
        }

        // A match 2,000+ chars deep is inside the excerpt, away from its edges.
        for kind in KINDS {
            let r = store
                .spotlight_search("OBSIDIAN lantern", Some(kind), 150)
                .unwrap();
            assert!(!r.hits.is_empty(), "{kind}");
            for h in &r.hits {
                let at = h.excerpt.find("Obsidian Lantern").expect(kind);
                assert!(
                    (40..140).contains(&at),
                    "{kind} not centered: {}",
                    h.excerpt
                );
                assert!(h.excerpt.starts_with('…') && h.excerpt.ends_with('…'));
                assert!(h.excerpt.chars().count() <= EXCERPT_CHARS + 2);
            }
        }

        // Lowercasing `İ` or `ẞ` can change byte lengths; excerpts must stay aligned.
        let text = format!("{}needle 記録 {}", "İẞ 🦀 ".repeat(300), "尾 ".repeat(300));
        for q in ["needle", "記録", "needle 記録", "録 needle"] {
            let sq = SearchQuery::parse(q).unwrap();
            let ex = extract_match_excerpt(&text, &sq.phrases[0], &sq.tokens, 40);
            assert!(ex.contains("needle 記録"), "{q}: {ex}");
        }
        let one = |t: &str, q: &str| {
            let sq = SearchQuery::parse(q).unwrap();
            extract_match_excerpt(t, &sq.phrases[0], &sq.tokens, 20)
        };
        assert_eq!(one("short\n\n  text", "text"), "short text");
        assert_eq!(one("", "text"), "");
        assert_eq!(
            one(&"ab".repeat(50), &"ab".repeat(30)),
            format!("{}…", "ab".repeat(10))
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_overview_vocab_chapter_detail_and_gemini_rigs() {
        let dir = temp_dir("vocab");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            r#"
            INSERT INTO episodes VALUES ('e2','2026-12-20T10:00:00Z','2026-12-20','T','N','neon',
                'creative','low',NULL,0,0,'[]','[]','["LaiN64", "kiroku", " "]');
            INSERT INTO episodes VALUES ('e3','2026-12-20T10:00:00Z','2026-12-20','T','N','neon',
                '','low',NULL,0,0,'[]','[]','not json');
            INSERT INTO episodes VALUES ('e4','2026-12-20T10:00:00Z','2026-12-20','T','N','neon',
                'hidden','low',NULL,0,1,'[]','[]','["Hidden"]');
            INSERT INTO chapters VALUES ('ch-1','Era I','opus','2026-12-20','era','Full summary',
                0,'2026-12-01','["arc","era"]','2026-12-21T00:00:00Z');
            "#,
        )
        .unwrap();
        drop(conn);
        let store = DesktopStore::new(db);

        let ov = store.overview().unwrap();
        assert_eq!(ov.known_projects, ["LaiN64", "kiroku"]);
        assert_eq!(ov.known_categories.len(), STOCK_CATEGORIES.len() + 1);
        assert!(ov.known_categories.contains(&"creative".to_string()));
        assert!(ov.known_categories.is_sorted());

        let ch = store.chapter_detail("ch-1").unwrap();
        assert_eq!((ch.title.as_str(), ch.level.as_str()), ("Era I", "era"));
        assert_eq!(
            (ch.start_date.as_str(), ch.end_date.as_str()),
            ("2026-12-01", "2026-12-20")
        );
        assert_eq!(ch.summary, "Full summary");
        assert_eq!(ch.tags, ["arc", "era"]);
        assert!(store.chapter_detail("nope").is_err());

        for rig in ["helium", "titanium", "carbon", "argon", "hydrogen"] {
            assert_eq!(default_harness_for_agent(rig), Some("agy"));
            assert_eq!(
                infer_harness_from_raw("t3:x", &format!("G4-{rig}")),
                Some("agy")
            );
        }
        assert_eq!(infer_harness_from_raw("t3:x", "jargon-model"), None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_raw_snippets_skip_boilerplate() {
        let cases = [
            (
                "[T3 Code: the agent in T3 thread \"mcp:launch:ab\" sent this message, not the user.]\n\nAct as the implementation sub-agent for this task.\n\nYou are implementing X.",
                "You are implementing X.",
            ),
            (
                "Delegated task node:delegated-task:command%3Amcp (Audit (2dd44ac) [v2]) in child thread thread:x [completed]:\n## Verdict: GO",
                "## Verdict: GO",
            ),
            (
                "Delegated task node:n (T) in child thread thread:x [failed]:\nTimed out",
                "Timed out",
            ),
            (
                "<t3_code_instructions>\nlots <b>of</b> rules\n</t3_code_instructions>\n<USER_REQUEST>\nFix the bug\n</USER_REQUEST>\n<ADDITIONAL_METADATA>x</ADDITIONAL_METADATA>",
                "Fix the bug",
            ),
            ("<user_request>truncated inp", "truncated inp"),
            (
                "<task-notification>\n<task-id>b0</task-id>\n<summary>Build done</summary>\n</task-notification>",
                "Build done",
            ),
            // Nothing meaningful left: keep the original rather than an empty preview.
            (
                "Act as the research sub-agent for this task.",
                "Act as the research sub-agent for this task.",
            ),
            // Ordinary text is untouched.
            (
                "Act as design gremlin? Say less~",
                "Act as design gremlin? Say less~",
            ),
            ("<div>記録</div>", "<div>記録</div>"),
            ("a < b", "a < b"),
            ("<", "<"),
            ("", ""),
        ];
        for (raw, want) in cases {
            assert_eq!(strip_raw_boilerplate(raw), want);
        }

        let dir = temp_dir("snippets");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        let conn = Connection::open(&db).unwrap();
        conn.execute(
            "INSERT INTO raw_index VALUES ('r','c',0,'user','2026-12-22','2026-12-22T00:00:00Z',
                'Act as…','ws','opus','m','direct',?1,1)",
            params![cases[0].0],
        )
        .unwrap();
        drop(conn);
        let store = DesktopStore::new(db);
        for q in [None, Some("implementing act"), Some("sub-ag")] {
            let rows = store.list_raw_turns(q, 10, 0).unwrap();
            assert_eq!(rows.len(), 1, "{q:?}");
            assert_eq!(rows[0].snippet, "You are implementing X.");
        }
        assert!(
            store
                .list_raw_turns(Some("sub%ag"), 10, 0)
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_spotlight_dedup_tier_boost_and_unknown_workspace() {
        let dir = temp_dir("dedup_tier");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            r#"
            DELETE FROM episodes;
            DELETE FROM facts;
            INSERT INTO episodes VALUES (
                'ep-signal', '2026-12-20T10:00:00Z', '2026-12-20', 'Signal Architecture',
                'Contains uniquemarker inside curated narrative.', 'neon', 'engineering',
                'high', NULL, 0, 0, '[]', '[]', '[]'
            );
            INSERT INTO chapters VALUES (
                'ch-signal', 'Signal Era', 'neon', '2026-12-20', 'week',
                'Contains uniquemarker inside chapter summary.', 0, '2026-12-15',
                '[]', '2026-12-20T12:00:00Z'
            );
            -- Two Hermes compaction twins with identical (conversation_id, occurred_at, role, content)
            INSERT INTO raw_index VALUES (
                'hermes:leona:conv1:12937', 'hermes:leona:conv1', 12937, 'assistant',
                '2026-12-22', '2026-12-22T05:10:16Z', 'Warm casual greeting', 'unknown',
                'leona', 'hermes', 'direct', 'Contains uniquemarker in raw chat turn.', 40
            );
            INSERT INTO raw_index VALUES (
                'hermes:leona:conv1:13086', 'hermes:leona:conv1', 13086, 'assistant',
                '2026-12-22', '2026-12-22T05:10:16Z', 'Warm casual greeting', 'UNKNOWN',
                'leona', 'hermes', 'direct', 'Contains uniquemarker in raw chat turn.', 40
            );
            INSERT INTO raw_index VALUES (
                'raw-real-ws', 'conv2', 1, 'user',
                '2026-12-22', '2026-12-22T05:11:00Z', 'Real Thread', 'LainProject',
                'neon', 'gemini-4-neon', 'direct', 'Contains uniquemarker in real workspace.', 42
            );
            "#,
        )
        .unwrap();
        drop(conn);

        let store = DesktopStore::new(db);

        // Spotlight deduplicates the twin raw rows in both counts and hits, suppresses "unknown"
        // workspace, and ranks curated episode + chapter ahead of newer body-matching raw turns.
        let r = store.spotlight_search("uniquemarker", None, 60).unwrap();
        assert_eq!(r.counts["episode"], 1);
        assert_eq!(r.counts["chapter"], 1);
        assert_eq!(r.counts["raw"], 2);
        assert_eq!(r.total, 4);
        assert_eq!(r.hits.len(), 4);
        assert_eq!(r.hits[0].kind, "episode");
        assert_eq!(r.hits[1].kind, "chapter");
        assert_eq!(r.hits[2].kind, "raw");
        assert_eq!(r.hits[3].kind, "raw");

        let leona_hit = r
            .hits
            .iter()
            .find(|h| h.author_agent == "leona")
            .expect("deduped leona raw hit");
        assert_eq!(leona_hit.id, "hermes:leona:conv1:13086");
        assert_eq!(leona_hit.meta, "");

        let real_hit = r
            .hits
            .iter()
            .find(|h| h.id == "raw-real-ws")
            .expect("real workspace hit");
        assert_eq!(real_hit.meta, "LainProject");

        // Raw transcript feed also deduplicates twins and strips "unknown" workspace.
        let raw_rows = store.list_raw_turns(None, 20, 0).unwrap();
        assert_eq!(raw_rows.len(), 2);
        let leona_row = raw_rows
            .iter()
            .find(|rt| rt.author_agent == "leona")
            .expect("leona raw row");
        assert_eq!(leona_row.id, "hermes:leona:conv1:13086");
        assert_eq!(leona_row.workspace, "");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_embedder_catalog_disk_detection_and_allowlist() {
        let dir = temp_dir("embedder_cat");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        let mdir = dir.join("models").join("bge-base-en-v1.5-onnx-int8");
        std::fs::create_dir_all(&mdir).unwrap();
        std::fs::write(mdir.join("model_int8.onnx"), vec![0u8; 4096]).unwrap();
        std::fs::write(mdir.join("tokenizer.json"), b"{}").unwrap();

        let store = DesktopStore::new(db);
        let cat = store.embedder_catalog().unwrap();
        assert_eq!(cat.models.len(), 4);
        let balanced = cat
            .models
            .iter()
            .find(|m| m.preset == "balanced")
            .expect("balanced preset");
        assert!(balanced.installed);
        assert_eq!(balanced.disk_bytes, 4098);
        let multi = cat
            .models
            .iter()
            .find(|m| m.preset == "multilingual")
            .expect("multilingual preset");
        assert!(!multi.installed);
        assert_eq!(multi.disk_bytes, 0);

        // Strict preset allowlist rejects arbitrary/injection strings before any subprocess launch.
        let err = store
            .download_embedder_model("balanced; rm -rf /")
            .unwrap_err();
        assert!(err.to_string().contains("Unsupported embedder preset"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_config_redacted_reads_full_file_config_and_redacts_secrets() {
        let dir = temp_dir("full_cfg");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        std::fs::write(
            dir.join("config.toml"),
            r#"
[defaults]
agent_id = "neon"
timezone = "America/New_York"

[user]
aliases = ["user", "senpai"]

[aliases]
neon-chan = "neon"
"deepseek/v4" = "leona"

[workspace_aliases]
"Kiroku:opus" = "opus"

[avatars]
neon = "~/avatars/neon.png"

[embedder]
backend = "http"
model = "bge-m3"
http_url = "https://user:topsecret@embed.local/v1/embeddings"
http_api_key = "sk-embed-never-leak"
dims = 256
min_similarity = 0.35
chunk_chars = 1200
chunk_overlap_chars = 180
query_prefix = "search_query: "
doc_prefix = "search_document: "
storage_quant = "f16"

[search]
vector_cache_quant = "int8"
recency_weight = 0.15
recency_half_life_days = 30.0

[reranker]
enabled = true
url = "https://u:pw@rerank.local/v1/rerank"
model = "bge-reranker-v2"
api_key = "sk-rerank-never-leak"
candidates = 40
max_doc_chars = 1000
timeout_secs = 15

[paths]
hermes_profiles = ["leona"]
hermes_sources = ["local", "cli"]
hermes_state_db = "/dev/null"
t3_userdata_dir = "~/.t3/userdata"
antigravity_dirs = ["~/.gemini/antigravity"]
extra_transcript_dirs = ["~/exports"]

[markdown]
enabled = false
include_private_episodes = true
include_self_core = true
include_private_facts = true

[backup]
enabled = true
interval_hours = 6
dest = ["~/backups"]
transcript_dest = ["~/replays"]
keep_daily = 21
keep_weekly = 6
keep_full_snapshots = 3
compression = "zstd"
pre_migration_retention_days = 7
include_markdown = false
restrict_permissions = false
vault_dir = "~/vault"
vault_push = false
vault_replays = false
vault_keep_commits = 5

[updates]
check_enabled = false
check_interval_hours = 48
repo = "GBMilady/kiroku"
auto_sync_harnesses = false

[integrity]
key_file = "~/.kiroku.key"

[core]
shared_writers = [" Neon ", "group", "opus", "neon", "user", ""]
confirm_major_rewrites = false

[http]
enabled = true
bind = "100.64.0.1:47717"
token_file = "~/.http_token"
allowed_origins = ["http://localhost:3000"]
"#,
        )
        .unwrap();

        let store = DesktopStore::new(db);
        let cfg = store.read_config_redacted().unwrap();
        let json = serde_json::to_string(&cfg).unwrap();
        assert!(!json.contains("topsecret"));
        assert!(!json.contains("sk-embed-never-leak"));
        assert!(!json.contains("sk-rerank-never-leak"));
        assert!(cfg.embedder_http_api_key_set);
        assert!(cfg.reranker_api_key_set);
        assert_eq!(
            cfg.avatars,
            vec![("neon".into(), "~/avatars/neon.png".into())]
        );
        assert_eq!(cfg.embedder_dims, Some(256));
        assert_eq!(cfg.embedder_storage_quant, "f16");
        assert_eq!(cfg.recency_half_life_days, 30.0);
        assert_eq!(cfg.reranker_candidates, 40);
        assert_eq!(cfg.reranker_model.as_deref(), Some("bge-reranker-v2"));
        assert_eq!(cfg.paths_hermes_profiles, vec!["leona"]);
        assert_eq!(
            cfg.paths_hermes_sources.as_deref(),
            Some(&["local".to_string(), "cli".to_string()][..])
        );
        assert_eq!(cfg.paths_hermes_state_db.as_deref(), Some("/dev/null"));
        assert_eq!(cfg.paths_antigravity_dirs, vec!["~/.gemini/antigravity"]);
        assert!(!cfg.markdown_enabled);
        assert!(cfg.markdown_include_private_episodes);
        assert!(cfg.markdown_include_self_core);
        assert!(cfg.markdown_include_private_facts);
        assert_eq!(cfg.backup_dests_configured, vec!["~/backups"]);
        assert_eq!(cfg.backup_transcript_dests, vec!["~/replays"]);
        assert!(!cfg.backup_include_markdown);
        assert!(!cfg.backup_restrict_permissions);
        assert!(!cfg.backup_vault_replays);
        assert_eq!(cfg.backup_keep_full_snapshots, 3);
        assert_eq!(cfg.backup_compression, "zstd");
        assert_eq!(cfg.backup_pre_migration_retention_days, 7);
        assert_eq!(cfg.backup_vault_keep_commits, 5);
        assert_eq!(
            cfg.core_shared_writers,
            vec!["neon".to_string(), "opus".to_string()]
        );
        assert!(!cfg.core_confirm_major_rewrites);
        assert!(!cfg.updates_check_enabled);
        assert_eq!(cfg.updates_check_interval_hours, 48);
        assert!(!cfg.updates_auto_sync_harnesses);
        assert_eq!(cfg.integrity_key_file.as_deref(), Some("~/.kiroku.key"));
        assert_eq!(cfg.http_token_file.as_deref(), Some("~/.http_token"));
        assert_eq!(cfg.http_allowed_origins, vec!["http://localhost:3000"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_save_config_patch_preserves_comments_enforces_concurrency_and_allowlist() {
        let dir = temp_dir("save_cfg");
        let db = dir.join("chronicle.db");
        init_base_v3(&db);
        let cfg_path = dir.join("config.toml");
        std::fs::write(
            &cfg_path,
            r#"# Senpai's sacred top comment
[defaults]
agent_id = "neon" # inline comment
timezone = "UTC"

[embedder]
backend = "onnx"
http_api_key = "sk-keep-untouched"

[aliases]
old-alias = "neon"
"#,
        )
        .unwrap();

        let store = DesktopStore::new(db);
        let snap = store.read_config_redacted().unwrap();
        assert!(!snap.config_sha256.is_empty());
        assert!(snap.markdown_enabled);
        assert!(!snap.markdown_include_private_episodes);
        assert!(!snap.markdown_include_self_core);
        assert!(!snap.markdown_include_private_facts);
        assert!(snap.backup_include_markdown);
        assert!(snap.backup_restrict_permissions);

        // 1. Stale SHA rejected before writing.
        let stale = store.save_config_patch(&ConfigSaveRequest {
            expected_sha256: "deadbeef".to_string(),
            changes: vec![ConfigChange {
                section: "defaults".into(),
                key: "timezone".into(),
                value: Some(serde_json::json!("America/New_York")),
            }],
            sleep_agents: None,
            reload_daemon: false,
        });
        assert!(stale.unwrap_err().to_string().contains("changed on disk"));

        // 2. Disallowed / secret / out-of-range keys rejected.
        for (sec, key, val) in [
            ("updates", "repo", serde_json::json!("evil/fork")),
            ("embedder", "http_api_key", serde_json::json!("hacked")),
            ("watcher", "interval_secs", serde_json::json!(2)),
            ("search", "recency_weight", serde_json::json!(2.5)),
        ] {
            let err = store.save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![ConfigChange {
                    section: sec.into(),
                    key: key.into(),
                    value: Some(val),
                }],
                sleep_agents: None,
                reload_daemon: false,
            });
            assert!(err.is_err(), "expected rejection for [{sec}].{key}");
        }

        // 3. Valid patch preserves comments + untouched secret, writes backup, updates values + sleep agents.
        let res = store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![
                    ConfigChange {
                        section: "defaults".into(),
                        key: "timezone".into(),
                        value: Some(serde_json::json!("America/New_York")),
                    },
                    ConfigChange {
                        section: "aliases".into(),
                        key: "old-alias".into(),
                        value: None,
                    },
                    ConfigChange {
                        section: "aliases".into(),
                        key: "gemini-4-helium".into(),
                        value: Some(serde_json::json!("helium")),
                    },
                    ConfigChange {
                        section: "markdown".into(),
                        key: "enabled".into(),
                        value: Some(serde_json::json!(false)),
                    },
                    ConfigChange {
                        section: "markdown".into(),
                        key: "include_private_episodes".into(),
                        value: Some(serde_json::json!(true)),
                    },
                    ConfigChange {
                        section: "markdown".into(),
                        key: "include_self_core".into(),
                        value: Some(serde_json::json!(true)),
                    },
                    ConfigChange {
                        section: "markdown".into(),
                        key: "include_private_facts".into(),
                        value: Some(serde_json::json!(true)),
                    },
                    ConfigChange {
                        section: "backup".into(),
                        key: "include_markdown".into(),
                        value: Some(serde_json::json!(false)),
                    },
                    ConfigChange {
                        section: "backup".into(),
                        key: "restrict_permissions".into(),
                        value: Some(serde_json::json!(false)),
                    },
                    ConfigChange {
                        section: "backup".into(),
                        key: "keep_full_snapshots".into(),
                        value: Some(serde_json::json!(4)),
                    },
                    ConfigChange {
                        section: "backup".into(),
                        key: "compression".into(),
                        value: Some(serde_json::json!("zstd")),
                    },
                    ConfigChange {
                        section: "backup".into(),
                        key: "pre_migration_retention_days".into(),
                        value: Some(serde_json::json!(14)),
                    },
                    ConfigChange {
                        section: "backup".into(),
                        key: "vault_keep_commits".into(),
                        value: Some(serde_json::json!(5)),
                    },
                    ConfigChange {
                        section: "embedder".into(),
                        key: "storage_quant".into(),
                        value: Some(serde_json::json!("f16")),
                    },
                    ConfigChange {
                        section: "core".into(),
                        key: "shared_writers".into(),
                        value: Some(serde_json::json!([
                            " Neon ", "group", "opus", "neon", "user"
                        ])),
                    },
                    ConfigChange {
                        section: "core".into(),
                        key: "confirm_major_rewrites".into(),
                        value: Some(serde_json::json!(false)),
                    },
                ],
                sleep_agents: Some(vec![SleepAgentPreview {
                    agent_id: "neon".into(),
                    harness: "agy".into(),
                    model: "gemini-4-neon".into(),
                    profile: None,
                    tool_policy: "read_only".into(),
                    allow_web: false,
                    allow_unrestricted_tools: false,
                    single_pass: false,
                    dream_on_idle: true,
                    workdir: None,
                    agenda: None,
                }]),
                reload_daemon: false,
            })
            .unwrap();
        assert_eq!(res.applied_changes, 17);
        assert!(res.backup_path.is_some());
        assert!(dir.join("config.toml.bak").is_file());

        let written = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(written.contains("# Senpai's sacred top comment"));
        assert!(written.contains("# inline comment"));
        assert!(written.contains("http_api_key = \"sk-keep-untouched\""));
        assert!(!written.contains("old-alias"));
        assert!(written.contains("gemini-4-helium = \"helium\""));
        assert!(written.contains("[[sleep.agents]]"));
        assert!(written.contains("[markdown]"));
        assert!(written.contains("include_private_episodes = true"));
        assert!(written.contains("include_self_core = true"));
        assert!(written.contains("include_private_facts = true"));
        assert!(written.contains("[backup]"));
        assert!(written.contains("include_markdown = false"));
        assert!(written.contains("restrict_permissions = false"));

        let after = store.read_config_redacted().unwrap();
        assert_eq!(after.config_sha256, res.new_sha256);
        assert_eq!(after.timezone, "America/New_York");
        assert!(!after.markdown_enabled);
        assert!(after.markdown_include_private_episodes);
        assert!(after.markdown_include_self_core);
        assert!(after.markdown_include_private_facts);
        assert!(!after.backup_include_markdown);
        assert!(!after.backup_restrict_permissions);
        assert_eq!(after.backup_keep_full_snapshots, 4);
        assert_eq!(after.backup_compression, "zstd");
        assert_eq!(after.backup_pre_migration_retention_days, 14);
        assert_eq!(after.backup_vault_keep_commits, 5);
        assert_eq!(after.embedder_storage_quant, "f16");
        assert_eq!(
            after.core_shared_writers,
            vec!["neon".to_string(), "opus".to_string()]
        );
        assert!(!after.core_confirm_major_rewrites);
        assert_eq!(after.sleep_agents.len(), 1);
        assert_eq!(after.sleep_agents[0].tool_policy, "read_only");
        assert!(after.sleep_agents[0].dream_on_idle);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_setup_status_and_backfill_prompt_discovery_guards() {
        let dir = temp_dir("setup_status");
        let db = dir.join("chronicle.db");
        let store = DesktopStore::new(db.clone());

        // Missing DB + config flags onboarding cleanly without erroring.
        let st = store.setup_status().unwrap();
        assert!(!st.db_exists);
        assert!(!st.config_exists);
        assert!(st.needs_onboarding);
        assert!(st.existing_prompts.is_empty());

        // Existing generated backfill prompt is discovered cleanly.
        let pdir = dir.join("extracted").join("backfill_prompts");
        std::fs::create_dir_all(&pdir).unwrap();
        std::fs::write(pdir.join("neon_backfill.md"), "# Backfill brief for neon").unwrap();
        init_base_v3(&db);
        std::fs::write(dir.join("config.toml"), "[defaults]\nagent_id = \"neon\"\n").unwrap();

        let st2 = store.setup_status().unwrap();
        assert!(st2.db_exists);
        assert!(st2.config_exists);
        assert!(!st2.needs_onboarding);
        assert_eq!(st2.existing_prompts.len(), 1);
        assert_eq!(st2.existing_prompts[0].lineage, "neon");
        assert!(
            st2.existing_prompts[0]
                .prompt_text
                .contains("Backfill brief for neon")
        );

        // Input validation guards reject unsafe slugs, modes, and harnesses.
        assert!(!is_safe_slug("neon; rm -rf /"));
        assert!(is_safe_slug("gemini-4_neon.1"));
        assert_eq!(
            strip_thinking_effort_suffix("gemini-4-neon-high"),
            "gemini-4-neon"
        );
        assert_eq!(
            strip_thinking_effort_suffix("claude-opus-5-6-thinking"),
            "claude-opus-5-6"
        );
        assert_eq!(strip_thinking_effort_suffix("o3-mini-xhigh"), "o3-mini");
        assert_eq!(strip_thinking_effort_suffix("max"), "max");
        assert!(
            store
                .apply_harness_mcp("evil-harness", "neon", 8192)
                .is_err()
        );
        assert!(
            store
                .run_backfill_prepare(&BackfillRunRequest {
                    mode: "bogus".into(),
                    target_agent: None,
                    embed: false,
                })
                .is_err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Read-only probe of a real chronicle:
    /// `KIROKU_SOAK_DB=…/chronicle.db cargo test -- --ignored --nocapture live_store`
    #[test]
    #[ignore = "needs KIROKU_SOAK_DB"]
    fn test_spotlight_live_store_smoke() {
        let db = PathBuf::from(std::env::var("KIROKU_SOAK_DB").expect("KIROKU_SOAK_DB"));
        let store = DesktopStore::new(db);
        for q in [
            "kiroku",
            "kiro",
            "sub-ag",
            "v1.4.4",
            "chain-v2",
            "\"sub-agent\"",
            "100%",
            "foo_bar",
            "AND",
            "()",
            "/Users/",
            "記録",
            "opus audit",
            "running",
            "a",
            "conditional go",
            "é",
        ] {
            let started = std::time::Instant::now();
            let r = store.spotlight_search(q, None, 60).unwrap();
            let ms = started.elapsed().as_millis();
            println!("{q:>14} {ms:>5} ms total={:<6} {:?}", r.total, r.counts);
            assert_eq!(r.hits.len(), r.total.min(60));
            for kind in KINDS {
                let k = store.spotlight_search(q, Some(kind), 150).unwrap();
                assert!(k.hits.len() >= k.counts[kind].min(150));
                let sq = SearchQuery::parse(q).unwrap();
                for h in &k.hits {
                    let shown = fold_text(&format!("{} {}", h.title, h.excerpt));
                    assert!(sq.any_token_in(&shown), "{q} {kind} {}", h.id);
                }
            }
        }
        println!(
            "projects={:?}",
            store.overview().unwrap().known_projects.len()
        );
        for t in store
            .list_raw_turns(
                Some("sent this message, not the user Act as sub-agent"),
                12,
                0,
            )
            .unwrap()
        {
            println!("- {}", truncate_chars(&t.snippet, 110));
        }
    }

    #[test]
    fn test_chapters_pagination_and_daemon_action_guards() {
        let dir = std::env::temp_dir().join(format!("kiroku-v15-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("chronicle.db");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE chapters (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                summary TEXT NOT NULL,
                author_agent TEXT NOT NULL,
                level TEXT NOT NULL,
                start_date TEXT NOT NULL,
                end_date TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                created_at TEXT NOT NULL
            );
            INSERT INTO chapters VALUES
                ('ch-1', 'Era I', 'First arc', 'neon', 'era', '2026-11-27', '2026-12-03', '[\"silicon\"]', '2026-12-03T12:00:00Z'),
                ('ch-2', 'Daily Ops', 'Second arc', 'opus', 'daily', '2026-12-20', '2026-12-20', '[\"audit\"]', '2026-12-20T12:00:00Z'),
                ('ch-3', 'Latest Era', 'Third arc', 'neon', 'era', '2026-12-21', '2026-12-22', '[\"desktop\"]', '2026-12-22T12:00:00Z');",
        )
        .unwrap();
        drop(conn);

        let store = DesktopStore::new(db);
        let page1 = store.list_chapters(None, 2, 0).unwrap();
        assert_eq!(page1.len(), 2);
        assert_eq!(page1[0].id, "ch-3");
        assert_eq!(page1[1].id, "ch-2");

        let page2 = store.list_chapters(None, 2, 2).unwrap();
        assert_eq!(page2.len(), 1);
        assert_eq!(page2[0].id, "ch-1");

        let neon_only = store.list_chapters(Some("neon"), 10, 0).unwrap();
        assert_eq!(neon_only.len(), 2);
        assert!(neon_only.iter().all(|c| c.author_agent == "neon"));

        assert!(store.daemon_control("rm -rf").is_err());
        assert!(store.run_sleep_now(Some("../bad"), true).is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_update_semver_release_parsing_and_post_update_state() {
        assert!(is_newer_semver("1.6.0", "1.5.0"));
        assert!(is_newer_semver("1.5.1", "1.5.0"));
        assert!(is_newer_semver("1.5.0", "1.5.0-rc.1"));
        assert!(!is_newer_semver("1.5.0", "1.5.0"));
        assert!(!is_newer_semver("1.4.4", "1.5.0"));
        assert_eq!(sanitize_semver_tag("v1.6.0").as_deref(), Some("1.6.0"));
        assert!(sanitize_semver_tag("v1.6.0; rm -rf /").is_none());

        let sums = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa  Kiroku-Chronicle_1.6.0_aarch64.dmg\n";
        assert_eq!(
            find_expected_sha256(sums, "Kiroku-Chronicle_1.6.0_aarch64.dmg").as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );

        let fake_rel = serde_json::json!({
            "tag_name": "v9.9.0",
            "name": "Kiroku v9.9.0",
            "published_at": "2026-12-22T10:00:00Z",
            "body": "## Highlights\n- New updater",
            "assets": [
                {
                    "name": "SHA256SUMS",
                    "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v9.9.0/SHA256SUMS",
                    "size": 128
                },
                {
                    "name": "Kiroku-Chronicle_9.9.0_aarch64.dmg",
                    "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v9.9.0/Kiroku-Chronicle_9.9.0_aarch64.dmg",
                    "size": 9500000
                }
            ]
        });
        let info = parse_github_release_json(&fake_rel, "GBMilady/kiroku", "1.5.0", None);
        assert!(info.update_available);
        assert!(!info.is_dev_ahead);
        assert_eq!(info.latest_version.as_deref(), Some("9.9.0"));
        assert_eq!(
            info.changelog_md.as_deref(),
            Some("## Highlights\n- New updater")
        );

        let same_rel = serde_json::json!({ "tag_name": "v1.5.0", "name": "v1.5.0", "body": "" });
        let same_info = parse_github_release_json(&same_rel, "GBMilady/kiroku", "1.5.0", None);
        assert!(!same_info.update_available);
        assert!(!same_info.is_dev_ahead);

        let older_rel = serde_json::json!({ "tag_name": "v1.4.4", "name": "v1.4.4", "body": "" });
        let dev_info = parse_github_release_json(&older_rel, "GBMilady/kiroku", "1.5.0", None);
        assert!(!dev_info.update_available);
        assert!(dev_info.is_dev_ahead);

        // Post-update state seeds silently on fresh install, then triggers on version upgrade!
        let dir = std::env::temp_dir().join(format!("kiroku-upd-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = DesktopStore::new(dir.join("chronicle.db"));
        let first = store.check_post_update_state().unwrap();
        assert!(!first.needs_reconcile);

        // Simulate previous version 1.4.0 -> current 1.5.0 upgrade
        write_desktop_state(&dir, "1.4.0", true).unwrap();
        let upgraded = store.check_post_update_state().unwrap();
        assert!(upgraded.needs_reconcile);
        assert_eq!(upgraded.from_version.as_deref(), Some("1.4.0"));

        store.acknowledge_post_update().unwrap();
        let after = store.check_post_update_state().unwrap();
        assert!(!after.needs_reconcile);

        // Custom unlisted MCP JSON merge preserves existing servers cleanly
        let custom_cfg = dir.join("windsurf_mcp.json");
        std::fs::write(
            &custom_cfg,
            r#"{"mcpServers":{"other":{"command":"echo","args":["hi"]}}}"#,
        )
        .unwrap();
        let res = store
            .apply_custom_mcp_json(&CustomMcpApplyRequest {
                config_path: Some(custom_cfg.to_string_lossy().to_string()),
                container_key: "mcpServers".into(),
                agent_id: "neon".into(),
                budget: 16384,
                extra_transcript_dir: None,
            })
            .unwrap();
        assert!(res.ok);
        let merged: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&custom_cfg).unwrap()).unwrap();
        assert!(merged.pointer("/mcpServers/other").is_some());
        assert_eq!(
            merged
                .pointer("/mcpServers/kiroku/env/KIROKU_AGENT_ID")
                .and_then(|v| v.as_str()),
            Some("neon")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_index_progress_counts_exact_and_ignores_orphans() {
        let dir = std::env::temp_dir().join(format!("kiroku-idx-prog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("chronicle.db");
        init_base_v3(&db);

        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS embeddings (
                item_type TEXT NOT NULL,
                item_id TEXT NOT NULL,
                chunk_ix INTEGER NOT NULL DEFAULT 0,
                model TEXT NOT NULL,
                dims INTEGER NOT NULL,
                vector BLOB NOT NULL,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (item_type, item_id, chunk_ix)
            );
             INSERT INTO episodes(id, occurred_at, local_date, title, narrative, author_agent, category, significance) VALUES
               ('ep-2', '2026-12-22T02:00:00Z', '2026-12-22', 'B', 'body b', 'neon', 'engineering', 'normal');
             INSERT INTO raw_index(id, conversation_id, step_index, role, local_date, occurred_at, thread_title, workspace, author_agent, model_name, thread_kind, content, char_count) VALUES
               ('r-1', 'c1', 0, 'user', '2026-12-22', '2026-12-22T01:00:00Z', 'T', 'Kiroku', 'neon', 'gemini-4-neon', 'agy', 'hello', 5),
               ('r-2', 'c1', 1, 'assistant', '2026-12-22', '2026-12-22T02:00:00Z', 'T', 'Kiroku', 'neon', 'gemini-4-neon', 'agy', 'world', 5);
             INSERT INTO embeddings(item_type, item_id, chunk_ix, model, dims, vector, updated_at) VALUES
               ('episodes', 'ep-v3-1', 0, 'BAAI/bge-base-en-v1.5', 768, X'00', '2026-12-22T01:00:00Z'),
               ('episodes', 'ep-v3-1', 1, 'BAAI/bge-base-en-v1.5', 768, X'00', '2026-12-22T01:00:00Z'),
               ('raw_index', 'r-1', 0, 'BAAI/bge-base-en-v1.5', 768, X'00', '2026-12-22T01:00:00Z'),
               ('raw_index', 'r-orphan', 0, 'BAAI/bge-base-en-v1.5', 768, X'00', '2026-12-22T01:00:00Z'),
               ('episodes', 'ep-2', 0, 'BAAI/bge-small-en-v1.5', 384, X'00', '2026-12-22T01:00:00Z');",
        )
        .unwrap();
        drop(conn);

        // Total live rows: 2 episodes (ep-v3-1, ep-2) + 1 fact (fact-v3-1) + 2 raw_index (r-1, r-2) = 5.
        // Embedded under BAAI/bge-base-en-v1.5 (chunk_ix = 0, ignoring r-orphan & chunk_ix=1 & bge-small): 2.
        let store = DesktopStore::new(db);
        let prog = store.get_index_progress().unwrap();
        assert!(prog.embeddings_enabled);
        assert!(prog.active);
        assert!(!prog.embed_lock_active);
        assert_eq!(prog.total_items, 5);
        assert_eq!(prog.embedded_items, 2);
        assert_eq!(prog.missing_items, 3);
        assert!((prog.percent - 40.0).abs() < 0.01);

        // Disabled backend hides backlog meter when no lock is held
        std::fs::write(dir.join("config.toml"), "[embedder]\nbackend = \"none\"\n").unwrap();
        let disabled = store.get_index_progress().unwrap();
        assert!(!disabled.embeddings_enabled);
        assert!(!disabled.active);
        assert_eq!(disabled.missing_items, 0);

        // Non-blocking lock probe detects an actively held `.embed_missing.lock` on Unix
        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let lp = dir.join(".embed_missing.lock");
            let f = std::fs::OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(&lp)
                .unwrap();
            let rc = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            assert_eq!(rc, 0);
            let locked = store.get_index_progress().unwrap();
            assert!(locked.embed_lock_active);
            assert!(locked.active);
            unsafe {
                let _ = libc::flock(f.as_raw_fd(), libc::LOCK_UN);
            }
            drop(f);
            let unlocked = store.get_index_progress().unwrap();
            assert!(!unlocked.embed_lock_active);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_save_and_remove_agent_avatar_guards() {
        let dir = std::env::temp_dir().join(format!("kiroku-av-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let store = DesktopStore::new(dir.join("chronicle.db"));

        // Minimal valid PNG signature + IHDR chunk bytes (magic-byte checked)
        let mut fake_png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        fake_png.extend_from_slice(&[0u8; 24]);
        let b64 = format!("data:image/png;base64,{}", encode_base64(&fake_png));

        let saved = store.save_agent_avatar("Neon", &b64).unwrap();
        assert_eq!(saved.agent_id, "neon");
        assert!(
            saved.path.ends_with("avatars/neon.png") || saved.path.ends_with("avatars\\neon.png")
        );
        assert!(saved.data_uri.starts_with("data:image/png;base64,"));
        assert!(dir.join("avatars").join("neon.png").is_file());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let fmode = std::fs::metadata(dir.join("avatars").join("neon.png"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(fmode, 0o600);
        }

        // Reject path traversal & non-PNG bytes
        assert!(store.save_agent_avatar("../evil", &b64).is_err());
        assert!(
            store
                .save_agent_avatar("neon", &encode_base64(b"not a png file"))
                .is_err()
        );

        assert!(store.remove_agent_avatar("neon").unwrap());
        assert!(!dir.join("avatars").join("neon.png").exists());
        assert!(!store.remove_agent_avatar("neon").unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_execution_provider_config_persistence_and_catalog_parsing() {
        let dir = std::env::temp_dir().join(format!("kiroku-ep-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.toml");
        std::fs::write(
            &cfg_path,
            "# keep my comment\n[embedder]\nbackend = \"onnx\"\nmodel = \"BAAI/bge-base-en-v1.5\"\nexecution_provider = \"metal\"\ndevice_id = 1\n",
        )
        .unwrap();

        let store = DesktopStore::new(dir.join("chronicle.db"));
        let red = store.read_config_redacted().unwrap();
        assert_eq!(red.embedder_execution_provider, "coreml-gpu");
        assert_eq!(red.embedder_device_id, 1);

        // Persist valid EP + multi-GPU device_id while preserving comments
        let save_res = store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: red.config_sha256.clone(),
                changes: vec![
                    ConfigChange {
                        section: "embedder".into(),
                        key: "execution_provider".into(),
                        value: Some(serde_json::json!("cuda")),
                    },
                    ConfigChange {
                        section: "embedder".into(),
                        key: "device_id".into(),
                        value: Some(serde_json::json!(2)),
                    },
                ],
                sleep_agents: None,
                reload_daemon: false,
            })
            .unwrap();
        assert_eq!(save_res.applied_changes, 2);
        let raw_after = std::fs::read_to_string(&cfg_path).unwrap();
        assert!(raw_after.contains("# keep my comment"));
        let red2 = store.read_config_redacted().unwrap();
        assert_eq!(red2.embedder_execution_provider, "cuda");
        assert_eq!(red2.embedder_device_id, 2);

        // Reject unsupported EP and out-of-range device_id
        assert!(
            store
                .save_config_patch(&ConfigSaveRequest {
                    expected_sha256: red2.config_sha256.clone(),
                    changes: vec![ConfigChange {
                        section: "embedder".into(),
                        key: "execution_provider".into(),
                        value: Some(serde_json::json!("quantum-tpu")),
                    }],
                    sleep_agents: None,
                    reload_daemon: false,
                })
                .is_err()
        );
        assert!(
            store
                .save_config_patch(&ConfigSaveRequest {
                    expected_sha256: red2.config_sha256.clone(),
                    changes: vec![ConfigChange {
                        section: "embedder".into(),
                        key: "device_id".into(),
                        value: Some(serde_json::json!(99)),
                    }],
                    sleep_agents: None,
                    reload_daemon: false,
                })
                .is_err()
        );

        // Parse canonical v1.4.10 execution_providers payload including fallback text & disabled EP
        let sample = serde_json::json!({
            "os": "linux",
            "arch": "x86_64",
            "configured": "cuda",
            "auto_resolved": "cpu",
            "active": "cpu (fallback from cuda)",
            "ort_available_providers": ["CPUExecutionProvider"],
            "providers": [
                {
                    "id": "cpu",
                    "label": "CPU (Default — Portable INT8)",
                    "ort_name": "CPUExecutionProvider",
                    "accelerator_kind": "cpu",
                    "os_targets": ["macos", "linux", "windows"],
                    "hardware_detected": true,
                    "compiled_in_ort": true,
                    "selectable": true,
                    "install_hint": "Always available."
                },
                {
                    "id": "cuda",
                    "label": "CUDA (NVIDIA GPU)",
                    "ort_name": "CUDAExecutionProvider",
                    "accelerator_kind": "gpu",
                    "os_targets": ["linux", "windows"],
                    "hardware_detected": true,
                    "compiled_in_ort": false,
                    "selectable": false,
                    "install_hint": "Install CUDA-enabled libonnxruntime."
                }
            ]
        });
        let parsed = parse_execution_provider_catalog(Some(&sample), "cpu", "linux", "x86_64");
        assert_eq!(parsed.configured, "cuda");
        assert_eq!(parsed.active.as_deref(), Some("cpu (fallback from cuda)"));
        assert_eq!(parsed.providers.len(), 2);
        assert!(parsed.providers[0].selectable);
        assert!(!parsed.providers[1].selectable);
        assert!(parsed.providers[1].hardware_detected && !parsed.providers[1].compiled_in_ort);
        assert_eq!(
            parsed.providers[1].install_hint,
            "Install CUDA-enabled libonnxruntime."
        );

        // Fallback when backend probe is absent returns minimal CPU-only catalog
        let fallback = parse_execution_provider_catalog(None, "cpu", "macos", "aarch64");
        assert_eq!(fallback.providers.len(), 1);
        assert_eq!(fallback.providers[0].id, "cpu");

        // Custom ONNX model discovery under <data_dir>/models/
        let models_root = dir.join("models");
        let custom_ok = models_root.join("qwen3-embed-fp16");
        std::fs::create_dir_all(&custom_ok).unwrap();
        std::fs::write(custom_ok.join("model_fp16.onnx"), b"fake-onnx").unwrap();
        std::fs::write(custom_ok.join("tokenizer.json"), b"{}").unwrap();
        std::fs::write(custom_ok.join("config.json"), r#"{"hidden_size": 1024}"#).unwrap();
        // Built-in slug & incomplete dir must be ignored
        let builtin_dir = models_root.join("bge-base-en-v1.5-onnx-int8");
        std::fs::create_dir_all(&builtin_dir).unwrap();
        std::fs::write(builtin_dir.join("model_int8.onnx"), b"x").unwrap();
        std::fs::write(builtin_dir.join("tokenizer.json"), b"{}").unwrap();
        let incomplete = models_root.join("missing-tokenizer");
        std::fs::create_dir_all(&incomplete).unwrap();
        std::fs::write(incomplete.join("model.onnx"), b"x").unwrap();

        let customs = scan_custom_onnx_models(&models_root);
        assert_eq!(customs.len(), 1);
        assert_eq!(customs[0].id, "qwen3-embed-fp16");
        assert_eq!(customs[0].onnx_file, "model_fp16.onnx");
        assert_eq!(customs[0].dims_hint, Some(1024));

        // Uninstall guard: refuse active model, remove non-active stock preset
        let fast_dir = models_root.join("bge-small-en-v1.5-onnx-Q");
        std::fs::create_dir_all(&fast_dir).unwrap();
        std::fs::write(fast_dir.join("model_optimized.onnx"), b"x").unwrap();
        std::fs::write(fast_dir.join("tokenizer.json"), b"{}").unwrap();
        assert!(store.uninstall_embedder_model("balanced").is_err());
        let removed = store.uninstall_embedder_model("fast").unwrap();
        assert!(removed.ok);
        assert!(!fast_dir.exists());

        // Cross-OS config path display shortening
        assert_eq!(
            format_config_path_with_home(
                Path::new("/Users/kirtaner/Kiroku/data/config.toml"),
                Some(Path::new("/Users/kirtaner")),
                true,
            ),
            "~/Kiroku/data/config.toml"
        );
        assert_eq!(
            format_config_path_with_home(
                Path::new("/home/alice/.config/kiroku/config.toml"),
                Some(Path::new("/home/alice")),
                true,
            ),
            "~/.config/kiroku/config.toml"
        );
        assert_eq!(
            format_config_path_with_home(
                Path::new("/etc/kiroku/config.toml"),
                Some(Path::new("/home/alice")),
                true,
            ),
            "/etc/kiroku/config.toml"
        );
        assert_eq!(
            format_config_path_with_home(
                Path::new(r"C:\Users\alice\Kiroku\data\config.toml"),
                Some(Path::new(r"C:\Users\alice")),
                false,
            ),
            r"C:\Users\alice\Kiroku\data\config.toml"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn raw_index_zstd_and_contentless_fts_roundtrip() {
        let dir = temp_dir("zstd-raw");
        let db_path = dir.join("chronicle.db");
        init_base_v3(&db_path);
        let conn = Connection::open(&db_path).unwrap();
        conn.execute_batch(
            "DROP TABLE IF EXISTS raw_index_fts;
            CREATE VIRTUAL TABLE raw_index_fts USING fts5(
                thread_title, content, local_date, role,
                content='', contentless_delete=1, tokenize='porter unicode61'
            );",
        )
        .unwrap();

        let long_text = format!(
            "zstd raw storage needle alpha {} tail",
            "compressed payload segment ".repeat(24)
        );
        let zstd_blob = zstd::stream::encode_all(long_text.as_bytes(), 3).unwrap();
        assert_eq!(&zstd_blob[0..4], &RAW_CONTENT_ZSTD_MAGIC);

        // Insert a Zstd-compressed raw_index row + its contentless FTS5 shadow entry
        conn.execute(
            "INSERT INTO raw_index VALUES (?1,'conv-z',0,'assistant','2026-12-24','2026-12-24T12:00:00Z',
             'Zstd Storage Thread','Kiroku','neon','gemini-4-neon','direct',?2,?3)",
            params!["raw-zstd-1", zstd_blob, long_text.chars().count() as i64],
        )
        .unwrap();
        let rowid1: i64 = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO raw_index_fts(rowid, thread_title, content, local_date, role)
             VALUES (?1, 'Zstd Storage Thread', ?2, '2026-12-24', 'assistant')",
            params![rowid1, long_text],
        )
        .unwrap();

        // Insert a duplicate plaintext row with same (conv, occurred_at, role, decoded content)
        // to prove dedup collapses mixed Zstd + TEXT twins cleanly.
        conn.execute(
            "INSERT INTO raw_index VALUES (?1,'conv-z',0,'assistant','2026-12-24','2026-12-24T12:00:00Z',
             'Zstd Storage Thread','Kiroku','neon','gemini-4-neon','direct',?2,?3)",
            params!["raw-plain-dup", long_text, long_text.chars().count() as i64],
        )
        .unwrap();

        // Also insert a plain short row
        conn.execute(
            "INSERT INTO raw_index VALUES ('raw-short','conv-s',0,'user','2026-12-24','2026-12-24T11:00:00Z',
             'Plain Thread','Kiroku','neon','gemini-4-neon','direct','short plain text',16)",
            [],
        )
        .unwrap();
        drop(conn);

        let store = DesktopStore::new(db_path);
        assert_eq!(store.raw_turn_content("raw-zstd-1").unwrap(), long_text);
        let listed = store.list_raw_turns(Some("needle alpha"), 10, 0).unwrap();
        assert_eq!(listed.len(), 1);
        assert!(listed[0].snippet.contains("zstd raw storage needle alpha"));

        let hits = store
            .spotlight_search("needle alpha", Some("raw"), 10)
            .unwrap();
        assert_eq!(hits.total, 1);
        assert_eq!(hits.hits[0].kind, "raw");
        assert!(hits.hits[0].excerpt.contains("needle alpha"));

        // Exercise contentless FTS5 rowid join directly
        let ro = store.conn().unwrap();
        assert!(is_contentless_fts(&ro, "raw_index_fts"));
        let sq = SearchQuery::parse("needle alpha").unwrap();
        let fts_ids = RAW_SOURCE.fts_rowids(&ro, &sq);
        assert_eq!(fts_ids, vec![rowid1]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_tailscale_status_json_parser_and_hmac_path_guards() {
        let ts = parse_tailscale_status_json(
            r#"{
              "BackendState": "Running",
              "Self": {
                "TailscaleIPs": ["fd7a:115c:a1e0::1", "100.88.14.9"],
                "DNSName": "studio-m3.tail9999.ts.net."
              },
              "CurrentTailnet": { "Name": "kirtaner.ts.net" }
            }"#,
        )
        .unwrap();
        assert!(ts.installed && ts.running);
        assert_eq!(ts.ipv4.as_deref(), Some("100.88.14.9"));
        assert_eq!(ts.dns_name.as_deref(), Some("studio-m3.tail9999.ts.net"));
        assert_eq!(ts.tailnet_name.as_deref(), Some("kirtaner.ts.net"));
        assert!(!is_tailscale_cgnat_ipv4("192.168.1.5"));
        assert!(is_tailscale_cgnat_ipv4("100.64.0.1"));
        assert!(!is_tailscale_cgnat_ipv4("100.128.0.1"));

        let root = temp_dir("hmac_guards");
        let data_dir = root.join("data");
        let backup_dir = root.join("backups");
        let git_dir = root.join("repo");
        let safe_dir = root.join("safe_keys");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&backup_dir).unwrap();
        std::fs::create_dir_all(git_dir.join(".git")).unwrap();
        std::fs::write(
            data_dir.join("config.toml"),
            format!(
                "[backup]\ndest = [{}]\n",
                toml_edit::Value::from(backup_dir.display().to_string().as_str())
            ),
        )
        .unwrap();

        let store = DesktopStore::new(data_dir.join("chronicle.db"));

        // Reject inside data_dir
        assert!(
            store
                .provision_hmac_key(&HmacProvisionRequest {
                    key_path: Some(data_dir.join("hmac.key").display().to_string()),
                    use_existing: false,
                    run_reseal: false,
                    expected_config_sha256: None,
                })
                .is_err()
        );

        // Reject inside backup destination
        assert!(
            store
                .provision_hmac_key(&HmacProvisionRequest {
                    key_path: Some(backup_dir.join("hmac.key").display().to_string()),
                    use_existing: false,
                    run_reseal: false,
                    expected_config_sha256: None,
                })
                .is_err()
        );

        // Reject inside git repository
        assert!(
            store
                .provision_hmac_key(&HmacProvisionRequest {
                    key_path: Some(git_dir.join("hmac.key").display().to_string()),
                    use_existing: false,
                    run_reseal: false,
                    expected_config_sha256: None,
                })
                .is_err()
        );

        // Succeeds in external safe path, creates 64-hex CSPRNG key with 0600 perms, and refuses overwrite
        let key_path = safe_dir.join("hmac.key");
        let res = store
            .provision_hmac_key(&HmacProvisionRequest {
                key_path: Some(key_path.display().to_string()),
                use_existing: false,
                run_reseal: false,
                expected_config_sha256: None,
            })
            .unwrap();
        assert!(res.created_new);
        assert!(res.config_updated);
        let raw_key = std::fs::read_to_string(&key_path).unwrap();
        assert_eq!(raw_key.trim().len(), 64);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&key_path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        // Second call with use_existing=false must refuse overwrite
        assert!(
            store
                .provision_hmac_key(&HmacProvisionRequest {
                    key_path: Some(key_path.display().to_string()),
                    use_existing: false,
                    run_reseal: false,
                    expected_config_sha256: None,
                })
                .is_err()
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}

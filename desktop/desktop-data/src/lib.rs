//! Daemon-RPC & redacted config data provider for Kiroku Desktop.
//!
//! Zero direct SQLite access: every chronicle read is served over verified IPC
//! by the sole database owner (`kiroku` daemon) via `chronicle/*` JSON-RPC 2.0.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};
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

fn default_visibility_group() -> String {
    "group".to_string()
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
    #[serde(default = "default_visibility_group")]
    pub visibility: String,
    #[serde(default)]
    pub discreet: bool,
    #[serde(default)]
    pub dream_kind: Option<String>,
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
    #[serde(default = "default_visibility_group")]
    pub visibility: String,
    #[serde(default)]
    pub discreet: bool,
    #[serde(default)]
    pub dream_kind: Option<String>,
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
    #[serde(default)]
    pub peer_author_agent: Option<String>,
    #[serde(default)]
    pub peer_occurred_at: Option<String>,
    #[serde(default = "default_visibility_group")]
    pub peer_visibility: String,
    #[serde(default)]
    pub peer_discreet: bool,
    #[serde(default)]
    pub peer_dream_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinkedChapterRow {
    pub id: String,
    pub level: String,
    pub title: String,
    pub author_agent: String,
    pub start_date: String,
    pub end_date: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChapterSourceEpisodeRow {
    pub id: String,
    pub title: String,
    pub author_agent: String,
    pub occurred_at: String,
    pub local_date: String,
    pub category: String,
    #[serde(default = "default_visibility_group")]
    pub visibility: String,
    #[serde(default)]
    pub discreet: bool,
    #[serde(default)]
    pub dream_kind: Option<String>,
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
pub struct SourceAnchorRow {
    pub conversation_id: String,
    pub start_step: i64,
    pub end_step: i64,
    pub expected_count: i64,
    pub found_count: i64,
    pub span_digest: String,
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_raw_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_occurred_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_author_agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_model_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_thread_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemEvidenceDetails {
    pub edges: Vec<EvidenceEdgeRow>,
    pub transitions: Vec<EpistemicTransitionRow>,
    #[serde(default)]
    pub linked_chapters: Vec<LinkedChapterRow>,
    #[serde(default)]
    pub source_episodes: Vec<ChapterSourceEpisodeRow>,
    #[serde(default)]
    pub source_refs: Vec<SourceAnchorRow>,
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
pub struct BootPreflightStatus {
    pub store_exists: bool,
    pub config_exists: bool,
    pub needs_onboarding: bool,
    pub binary_path: Option<String>,
    pub binary_version: Option<String>,
    pub daemon_online: bool,
    pub daemon_pid: Option<String>,
    pub daemon_protocol: u64,
    pub detected_harnesses_count: usize,
    #[serde(default)]
    pub wired_harnesses_count: usize,
    #[serde(default)]
    pub config_error: Option<String>,
    #[serde(default)]
    pub config_path: String,
    #[serde(default)]
    pub data_dir_path: String,
    #[serde(default)]
    pub sidecar_path: Option<String>,
    #[serde(default)]
    pub env_bin_override: Option<String>,
    #[serde(default)]
    pub cli_out_of_sync_path: Option<String>,
    #[serde(default)]
    pub needs_upgrade_sync: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplashSyncStep {
    pub id: String,
    pub label: String,
    pub status: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SplashSyncResult {
    pub ok: bool,
    pub steps: Vec<SplashSyncStep>,
    pub daemon_pid: Option<String>,
    pub daemon_protocol: u64,
    pub error: Option<String>,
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

fn default_sleep_startup_stall_secs() -> i64 {
    300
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config_error: Option<String>,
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
    #[serde(default)]
    pub updated_by: Option<String>,
    #[serde(default)]
    pub history_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreRevisionRow {
    pub scope: String,
    pub section: String,
    pub version: i64,
    pub content: String,
    pub author_agent: Option<String>,
    pub reason: String,
    pub updated_at: String,
    pub source_episode_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphNodeDetail {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub author_agent: String,
    pub date: String,
    pub occurred_at: String,
    pub category: String,
    pub significance: String,
    pub mood: Option<String>,
    pub pinned: bool,
    pub narrative: String,
    pub tags: Vec<String>,
    pub projects: Vec<String>,
    pub people: Vec<String>,
    pub epistemic_status: Option<String>,
    pub investigation_status: Option<String>,
    pub evidence_basis: Option<String>,
    pub evidence_ref: Option<String>,
    pub rival_refutation: Option<String>,
    pub reconsider_if: Option<String>,
    pub edges: Vec<EvidenceEdgeRow>,
    #[serde(default = "default_visibility_group")]
    pub visibility: String,
    #[serde(default)]
    pub discreet: bool,
    #[serde(default)]
    pub dream_kind: Option<String>,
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
    #[serde(default)]
    pub history_count: usize,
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
    #[serde(default = "default_visibility_group")]
    pub visibility: String,
    #[serde(default)]
    pub discreet: bool,
    #[serde(default)]
    pub dream_kind: Option<String>,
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
    #[serde(default)]
    pub available_lineages: Vec<String>,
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
    #[serde(default = "default_visibility_group")]
    pub visibility: String,
    #[serde(default)]
    pub discreet: bool,
    #[serde(default)]
    pub dream_kind: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotlightResponse {
    pub query: String,
    /// Every match across all five kinds, regardless of the `kind` filter or `limit`.
    pub total: usize,
    pub counts: HashMap<String, usize>,
    pub hits: Vec<SpotlightHit>,
    #[serde(default)]
    pub corrupt_raw_skipped: usize,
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
    #[serde(default)]
    pub timeout_secs: Option<i64>,
    #[serde(default)]
    pub timeout_mode: Option<String>,
    #[serde(default)]
    pub pass2_timeout_secs: Option<i64>,
    #[serde(default)]
    pub pass2_timeout_mode: Option<String>,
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
    #[serde(default)]
    pub harnesses: Vec<HarnessProbe>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InitRequest {
    pub agent_id: String,
    #[serde(default)]
    pub embed_model: Option<String>,
    pub user_aliases: Vec<String>,
    pub timezone: Option<String>,
    pub watcher_enabled: bool,
    pub watcher_interval_secs: i64,
    pub force_config: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocateStoreResult {
    pub ok: bool,
    pub cancelled: bool,
    pub data_dir: Option<String>,
    pub db_path: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupRunResult {
    pub ok: bool,
    pub skipped: bool,
    pub reason: Option<String>,
    pub warnings: Vec<String>,
    pub error: Option<String>,
    pub summary: String,
    pub detail: String,
    pub raw: serde_json::Value,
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
    #[serde(default)]
    pub harnesses: Vec<String>,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SleepPassStatus {
    pub status: String,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub log_file: Option<String>,
    #[serde(default)]
    pub error_excerpt: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SleepAgentRunStatus {
    pub agent_id: String,
    #[serde(default)]
    pub harness: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    pub status: String,
    #[serde(default)]
    pub execution_mode: Option<String>,
    #[serde(default)]
    pub tool_policy: Option<String>,
    #[serde(default)]
    pub exit_code: Option<i32>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub error_excerpt: Option<String>,
    #[serde(default)]
    pub log_file: Option<String>,
    #[serde(default)]
    pub log_filename: Option<String>,
    #[serde(default)]
    pub started_at: Option<String>,
    #[serde(default)]
    pub finished_at: Option<String>,
    #[serde(default)]
    pub duration_secs: Option<u64>,
    #[serde(default)]
    pub soft_overrun_secs: Option<u64>,
    #[serde(default)]
    pub pending_sessions: Option<u64>,
    #[serde(default)]
    pub unconsolidated_episodes: Option<u64>,
    #[serde(default)]
    pub workdir: Option<String>,
    #[serde(default)]
    pub shared_workspace: Option<bool>,
    #[serde(default)]
    pub pass1: Option<SleepPassStatus>,
    #[serde(default)]
    pub pass2: Option<SleepPassStatus>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SleepStateSnapshot {
    pub exists: bool,
    pub status: String,
    #[serde(default)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub interval_hours: Option<u64>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub results: Vec<SleepAgentRunStatus>,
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
    pub embedder_idle_unload_secs: i64,
    pub vector_cache_quant: String,
    pub recency_weight: f64,
    pub recency_half_life_days: f64,
    pub boot_brief_budget_bytes: i64,
    pub sleep_enabled: bool,
    pub sleep_interval_hours: i64,
    pub sleep_idle_mins: i64,
    pub sleep_timeout_secs: i64,
    #[serde(default)]
    pub sleep_timeout_mode: String,
    #[serde(default)]
    pub sleep_pass2_timeout_secs: Option<i64>,
    #[serde(default)]
    pub sleep_pass2_timeout_mode: Option<String>,
    #[serde(default)]
    pub sleep_soft_grace_secs: i64,
    #[serde(default = "default_sleep_startup_stall_secs")]
    pub sleep_startup_stall_secs: i64,
    #[serde(default)]
    pub sleep_sandbox_dir: Option<String>,
    #[serde(default)]
    pub sleep_shared_workspace: bool,
    #[serde(default)]
    pub default_sleep_sandbox_display: String,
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
    #[serde(default)]
    pub embedder_loaded: Option<bool>,
    pub pending_sessions_hint: i64,
    pub unconsolidated_episodes_hint: i64,
    #[serde(default)]
    pub db_path_display: String,
    pub rss_mb: f64,
    pub activity_30d: Vec<ActivityDay>,
}

#[derive(Debug, Clone, Deserialize)]
struct OpsDbSnapshot {
    #[serde(default)]
    integrity_heads: Vec<IntegrityHeadRow>,
    #[serde(default = "default_schema_version")]
    schema_version: i64,
    #[serde(default)]
    pending_sessions_hint: i64,
    #[serde(default)]
    unconsolidated_episodes_hint: i64,
    #[serde(default)]
    activity_30d: Vec<ActivityDay>,
}

fn default_schema_version() -> i64 {
    1
}

#[derive(Debug, Clone, Default, Deserialize)]
struct AgentRosterDb {
    #[serde(default)]
    agent_ids: Vec<String>,
    #[serde(default)]
    inferred_harnesses: HashMap<String, String>,
    #[serde(default)]
    inferred_profiles: HashMap<String, String>,
}

#[derive(Debug, Clone, Deserialize)]
struct SetupDbProbe {
    db_exists: bool,
    #[serde(default)]
    episodes: i64,
    #[serde(default)]
    raw_turns: i64,
}

pub fn user_home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|s| !s.is_empty()))
        .map(PathBuf::from)
}

fn expand_tilde_path(raw: &str, home: Option<&Path>) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(h) = home {
        if trimmed == "~" {
            return h.to_path_buf();
        }
        if let Some(rest) = trimmed
            .strip_prefix("~/")
            .or_else(|| trimmed.strip_prefix("~\\"))
        {
            return h.join(rest);
        }
    }
    PathBuf::from(trimmed)
}

fn is_nonempty_db_file(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() > 0)
        .unwrap_or(false)
}

pub fn detect_dual_db_conflict(dir: &Path) -> Option<String> {
    let primary = dir.join("chronicle.db");
    let legacy = dir.join("kiroku.db");
    if is_nonempty_db_file(&primary) && is_nonempty_db_file(&legacy) {
        Some(format!(
            "Ambiguous Kiroku store in {}: both non-empty chronicle.db and kiroku.db exist. Archive or remove the duplicate database before continuing.",
            format_config_path_display(dir)
        ))
    } else {
        None
    }
}

fn resolve_db_in_dir(dir: &Path) -> PathBuf {
    let primary = dir.join("chronicle.db");
    let modern = dir.join("kiroku.db");
    if let Some(msg) = detect_dual_db_conflict(dir) {
        eprintln!("[kiroku-chronicle] Warning: {msg}");
        return primary;
    }
    if is_nonempty_db_file(&primary) {
        return primary;
    }
    // Never let a 0-byte stub `chronicle.db` shadow a populated `kiroku.db`.
    if is_nonempty_db_file(&modern) {
        return modern;
    }
    if primary.exists() {
        return primary;
    }
    if modern.exists() {
        return modern;
    }
    // Brand-new directories default to `kiroku.db`, matching `rust/src/config.rs::db_path()`.
    modern
}

pub fn os_kiroku_config_dir() -> Option<PathBuf> {
    let home = user_home_dir();
    #[cfg(windows)]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(appdata).join("kiroku"));
        }
        home.map(|h| h.join("AppData").join("Roaming").join("kiroku"))
    }
    #[cfg(not(windows))]
    {
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
            && !xdg.trim().is_empty()
        {
            return Some(expand_tilde_path(xdg.trim(), home.as_deref()).join("kiroku"));
        }
        home.map(|h| h.join(".config").join("kiroku"))
    }
}

fn global_desktop_prefs_read_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(primary) = os_kiroku_config_dir() {
        out.push(primary.join("desktop_prefs.json"));
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = user_home_dir() {
        let app_sup = home
            .join("Library")
            .join("Application Support")
            .join("kiroku")
            .join("desktop_prefs.json");
        if !out.contains(&app_sup) {
            out.push(app_sup);
        }
    }
    out
}

pub fn read_preferred_data_dir() -> Option<PathBuf> {
    let home = user_home_dir();
    for cand in global_desktop_prefs_read_candidates() {
        let Ok(meta) = std::fs::symlink_metadata(&cand) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Ok(raw) = std::fs::read_to_string(&cand) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) else {
            continue;
        };
        if let Some(dir_str) = val
            .get("preferred_data_dir")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Some(expand_tilde_path(dir_str, home.as_deref()));
        }
    }
    None
}

pub fn save_preferred_data_dir(data_dir: &Path) -> Result<PathBuf> {
    let cfg_dir = os_kiroku_config_dir()
        .ok_or_else(|| anyhow::anyhow!("cannot determine OS configuration directory"))?;
    #[cfg(unix)]
    let dir_existed = cfg_dir.exists();
    std::fs::create_dir_all(&cfg_dir)
        .with_context(|| format!("failed to create {}", cfg_dir.display()))?;
    #[cfg(unix)]
    if !dir_existed {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&cfg_dir, std::fs::Permissions::from_mode(0o700));
    }
    let prefs_file = cfg_dir.join("desktop_prefs.json");
    reject_symlink(&prefs_file)?;
    let mut obj = if prefs_file.is_file() {
        std::fs::read_to_string(&prefs_file)
            .ok()
            .and_then(|s| {
                serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s).ok()
            })
            .unwrap_or_default()
    } else {
        serde_json::Map::new()
    };
    obj.insert(
        "preferred_data_dir".to_string(),
        serde_json::Value::String(data_dir.to_string_lossy().to_string()),
    );
    let rendered = serde_json::to_string_pretty(&serde_json::Value::Object(obj))? + "\n";
    write_private_atomic(&prefs_file, rendered.as_bytes())?;
    Ok(prefs_file)
}

fn select_existing_db_candidate(
    candidates: &[PathBuf],
    default_dir: Option<&Path>,
) -> Option<PathBuf> {
    let existing: Vec<PathBuf> = candidates
        .iter()
        .filter(|p| is_nonempty_db_file(p))
        .cloned()
        .collect();
    if existing.is_empty() {
        return None;
    }
    let same_dir = |a: &Path, b: &Path| -> bool {
        if a == b {
            return true;
        }
        match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(ca), Ok(cb)) => ca == cb,
            _ => false,
        }
    };
    let in_default = |p: &Path| -> bool {
        default_dir.is_some_and(|def_dir| p.parent().is_some_and(|dir| same_dir(dir, def_dir)))
    };
    let prefer_chronicle = |mut list: Vec<PathBuf>| -> Option<PathBuf> {
        if let Some(chronicle) = list
            .iter()
            .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("chronicle.db"))
        {
            return Some(chronicle.clone());
        }
        list.drain(..).next()
    };

    // 0. Live running daemon ALWAYS wins (preferring `default_dir` first if it is also live) so
    //    Chronicle never ignores an active daemon to spawn a duplicate daemon on an empty/idle dir.
    let live: Vec<PathBuf> = existing
        .iter()
        .filter(|p| p.parent().is_some_and(|dir| probe_daemon_live(dir).0))
        .cloned()
        .collect();
    if !live.is_empty() {
        let live_in_default: Vec<PathBuf> =
            live.iter().filter(|p| in_default(p)).cloned().collect();
        if !live_in_default.is_empty() {
            return prefer_chronicle(live_in_default);
        }
        return prefer_chronicle(live);
    }

    // 1. Configured stores (`config.toml` present) beat unconfigured stub DBs (e.g. a bare
    //    `~/.local/share/kiroku/kiroku.db` created before `kiroku init`), preferring `default_dir`.
    let configured: Vec<PathBuf> = existing
        .iter()
        .filter(|p| {
            p.parent()
                .is_some_and(|dir| dir.join("config.toml").is_file())
        })
        .cloned()
        .collect();
    if !configured.is_empty() {
        let cfg_in_default: Vec<PathBuf> = configured
            .iter()
            .filter(|p| in_default(p))
            .cloned()
            .collect();
        if !cfg_in_default.is_empty() {
            return prefer_chronicle(cfg_in_default);
        }
        return prefer_chronicle(configured);
    }

    // 2. If no candidate has a live daemon or `config.toml`, prefer `default_dir` if populated.
    let def_only: Vec<PathBuf> = existing.iter().filter(|p| in_default(p)).cloned().collect();
    if !def_only.is_empty() {
        return prefer_chronicle(def_only);
    }

    // 3. Otherwise prefer canonical `chronicle.db` before `kiroku.db`.
    prefer_chronicle(existing)
}

fn cli_sibling_data_dirs() -> Vec<PathBuf> {
    let bin_name = if cfg!(windows) {
        "kiroku.exe"
    } else {
        "kiroku"
    };
    let mut bins: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        bins.push(exe);
    }
    if let Some(sc) = locate_bundled_sidecar() {
        bins.push(sc);
    }
    bins.extend(user_standalone_cli_candidates());
    if let Some(in_path) = find_in_path(bin_name) {
        bins.push(in_path);
    }
    let mut dirs = Vec::new();
    for bin in bins {
        let resolved = std::fs::canonicalize(&bin).unwrap_or(bin);
        if let Some(parent) = resolved.parent()
            && parent
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.eq_ignore_ascii_case("bin"))
            && let Some(root) = parent.parent()
        {
            let data = root.join("data");
            if data.is_dir() && !dirs.contains(&data) {
                dirs.push(data);
            }
        }
    }
    dirs
}

pub fn resolve_db_path() -> PathBuf {
    let home = user_home_dir();
    if let Ok(p) = std::env::var("KIROKU_DESKTOP_DB") {
        let pb = expand_tilde_path(&p, home.as_deref());
        if !pb.as_os_str().is_empty() && pb.exists() {
            return pb;
        }
    }
    for env_key in ["KIROKU_DATA_DIR", "NEON_CHRONICLE_DATA_DIR"] {
        if let Ok(dd) = std::env::var(env_key) {
            let d = expand_tilde_path(&dd, home.as_deref());
            if !d.as_os_str().is_empty() {
                return resolve_db_in_dir(&d);
            }
        }
    }

    // Persisted user-located store from `locate_existing_store` (survives Dock/Finder/Start-Menu launches).
    if let Some(pref_dir) = read_preferred_data_dir()
        && pref_dir.is_dir()
        && (is_nonempty_db_file(&pref_dir.join("chronicle.db"))
            || is_nonempty_db_file(&pref_dir.join("kiroku.db"))
            || pref_dir.join("config.toml").is_file())
    {
        return resolve_db_in_dir(&pref_dir);
    }

    // Standard creation default matching rust/src/config.rs::default_data_dir() + db_path() (`kiroku.db`)
    let sibling_dirs = cli_sibling_data_dirs();
    let exe_in_root_bin_data = std::env::current_exe().ok().and_then(|exe| {
        let parent = exe.parent()?;
        if parent.file_name().and_then(|s| s.to_str()) == Some("bin") {
            let data = parent.parent()?.join("data");
            data.is_dir().then_some(data)
        } else {
            None
        }
    });
    let bin_name = if cfg!(windows) {
        "kiroku.exe"
    } else {
        "kiroku"
    };
    let path_cli_portable_data = find_in_path(bin_name).and_then(|bin| {
        let resolved = std::fs::canonicalize(&bin).unwrap_or(bin);
        let parent = resolved.parent()?;
        if parent
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("bin"))
        {
            let data = parent.parent()?.join("data");
            data.is_dir().then_some(data)
        } else {
            None
        }
    });

    let default_target = if let Some(ref data) = exe_in_root_bin_data {
        data.join("kiroku.db")
    } else if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        expand_tilde_path(xdg.trim(), home.as_deref())
            .join("kiroku")
            .join("kiroku.db")
    } else if cfg!(windows)
        && let Ok(local_app) = std::env::var("LOCALAPPDATA")
        && !local_app.trim().is_empty()
    {
        PathBuf::from(local_app.trim())
            .join("kiroku")
            .join("kiroku.db")
    } else if let Some(ref h) = home {
        h.join(".local")
            .join("share")
            .join("kiroku")
            .join("kiroku.db")
    } else {
        PathBuf::from("kiroku.db")
    };

    let cli_default_dir = exe_in_root_bin_data
        .clone()
        .or(path_cli_portable_data)
        .or_else(|| sibling_dirs.first().cloned())
        .or_else(|| default_target.parent().map(Path::to_path_buf));

    // Check existing stores (CLI Rule 1 `<root>/data`, canonical XDG/LocalAppData, portable ~/Kiroku/data, and kiroku.db)
    let mut existing_candidates: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !existing_candidates.contains(&p) {
            existing_candidates.push(p);
        }
    };
    for sdir in &sibling_dirs {
        push_unique(sdir.join("chronicle.db"));
    }
    if let Some(parent) = default_target.parent() {
        push_unique(parent.join("chronicle.db"));
    }
    if let Some(ref h) = home {
        push_unique(h.join("Kiroku").join("data").join("chronicle.db"));
        push_unique(
            h.join(".local")
                .join("share")
                .join("kiroku")
                .join("chronicle.db"),
        );
    }
    for sdir in &sibling_dirs {
        push_unique(sdir.join("kiroku.db"));
    }
    push_unique(default_target.clone());
    if let Some(ref h) = home {
        push_unique(h.join("Kiroku").join("data").join("kiroku.db"));
        push_unique(
            h.join(".local")
                .join("share")
                .join("kiroku")
                .join("kiroku.db"),
        );
    }
    if let Some(selected) =
        select_existing_db_candidate(&existing_candidates, cli_default_dir.as_deref())
    {
        if let Some(dir) = selected.parent()
            && let Some(msg) = detect_dual_db_conflict(dir)
        {
            eprintln!("[kiroku-chronicle] Warning: {msg}");
        }
        return selected;
    }
    default_target
}

#[cfg(target_os = "macos")]
fn process_footprint_mb(pid: u32) -> Option<f64> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: `proc_pid_rusage` writes `rusage_info_v2` into `info` when `RUSAGE_INFO_V2` is passed.
    let rc = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            libc::RUSAGE_INFO_V2,
            info.as_mut_ptr() as *mut libc::rusage_info_t,
        )
    };
    if rc == 0 {
        // SAFETY: `rc == 0` guarantees `info` was initialized by the kernel.
        let bytes = unsafe { info.assume_init().ri_phys_footprint };
        if bytes > 0 {
            let mb = bytes as f64 / (1024.0 * 1024.0);
            return Some((mb * 10.0).round() / 10.0);
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn process_footprint_mb(pid: u32) -> Option<f64> {
    if let Ok(rollup) = std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
        for line in rollup.lines() {
            if let Some(rest) = line.strip_prefix("Pss:")
                && let Some(kb_str) = rest.split_whitespace().next()
                && let Ok(kb) = kb_str.parse::<f64>()
                && kb > 0.0
            {
                return Some((kb / 1024.0 * 10.0).round() / 10.0);
            }
        }
    }
    if let Ok(status) = std::fs::read_to_string(format!("/proc/{pid}/status")) {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmRSS:")
                && let Some(kb_str) = rest.split_whitespace().next()
                && let Ok(kb) = kb_str.parse::<f64>()
                && kb > 0.0
            {
                return Some((kb / 1024.0 * 10.0).round() / 10.0);
            }
        }
    }
    None
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn process_footprint_mb(_pid: u32) -> Option<f64> {
    None
}

pub fn current_rss_mb() -> f64 {
    process_footprint_mb(std::process::id()).unwrap_or(0.0)
}

fn daemon_footprint_mb(data_dir: &Path, daemon_pid: Option<&str>) -> f64 {
    if let Some(pid) = daemon_pid.and_then(|s| s.trim().parse::<u32>().ok())
        && let Some(mb) = process_footprint_mb(pid)
    {
        return mb;
    }
    for name in ["chronicle.pid", "kiroku.pid"] {
        if let Ok(raw) = std::fs::read_to_string(data_dir.join(name))
            && let Ok(pid) = raw.trim().parse::<u32>()
            && let Some(mb) = process_footprint_mb(pid)
        {
            return mb;
        }
    }
    current_rss_mb()
}

#[derive(Clone)]
pub struct DesktopStore {
    path: Arc<std::sync::RwLock<PathBuf>>,
}

impl DesktopStore {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path: Arc::new(std::sync::RwLock::new(path)),
        }
    }

    pub fn db_path(&self) -> PathBuf {
        self.path.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.db_path()
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn repoint(&self, new_db_path: PathBuf) {
        let mut guard = self.path.write().unwrap_or_else(|e| e.into_inner());
        *guard = new_db_path;
    }

    /// Re-check `self.data_dir()` when the cached `self.db_path()` is missing or 0 bytes:
    /// if a non-empty sibling `kiroku.db` or `chronicle.db` now exists (e.g. initialized by
    /// `kiroku init` or Autonomous Agent Handoff), immediately repoint `self` so polls detect
    /// the new store without requiring an app restart.
    pub fn refresh_db_path_in_data_dir(&self) -> PathBuf {
        let current = self.db_path();
        if is_nonempty_db_file(&current) {
            return current;
        }
        let dir = self.data_dir();
        let modern = dir.join("kiroku.db");
        let legacy = dir.join("chronicle.db");
        let replacement = match (is_nonempty_db_file(&modern), is_nonempty_db_file(&legacy)) {
            (true, false) => Some(modern),
            (false, true) => Some(legacy),
            (true, true) => Some(legacy),
            (false, false) => None,
        };
        if let Some(next) = replacement {
            if next != current {
                self.repoint(next.clone());
            }
            return next;
        }
        current
    }

    /// Validate a user-selected directory (or DB file path), reject dual-DB ambiguity or missing DB,
    /// persist `preferred_data_dir` in the OS config dir `desktop_prefs.json`, and re-point `self`.
    pub fn locate_and_repoint_store(&self, selected_path: &Path) -> LocateStoreResult {
        let home = user_home_dir();
        let expanded = match selected_path.to_str() {
            Some(s) => expand_tilde_path(s, home.as_deref()),
            None => selected_path.to_path_buf(),
        };
        let target_dir = if expanded.is_file()
            && matches!(
                expanded.file_name().and_then(|n| n.to_str()),
                Some("chronicle.db" | "kiroku.db")
            ) {
            expanded
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."))
        } else {
            expanded
        };

        if !target_dir.is_dir() {
            return LocateStoreResult {
                ok: false,
                cancelled: false,
                data_dir: None,
                db_path: None,
                error: Some(format!(
                    "Directory does not exist: {}",
                    target_dir.display()
                )),
            };
        }

        if let Some(conflict) = detect_dual_db_conflict(&target_dir) {
            return LocateStoreResult {
                ok: false,
                cancelled: false,
                data_dir: Some(target_dir.display().to_string()),
                db_path: None,
                error: Some(conflict),
            };
        }

        let primary = target_dir.join("chronicle.db");
        let legacy = target_dir.join("kiroku.db");
        let chosen_db = if is_nonempty_db_file(&primary) {
            primary
        } else if is_nonempty_db_file(&legacy) {
            legacy
        } else if primary.is_file() || legacy.is_file() {
            return LocateStoreResult {
                ok: false,
                cancelled: false,
                data_dir: Some(target_dir.display().to_string()),
                db_path: None,
                error: Some(format!(
                    "Database file in {} is empty (0 bytes); select a populated Kiroku store directory.",
                    target_dir.display()
                )),
            };
        } else {
            return LocateStoreResult {
                ok: false,
                cancelled: false,
                data_dir: Some(target_dir.display().to_string()),
                db_path: None,
                error: Some(format!(
                    "No chronicle.db or kiroku.db found in {}.",
                    target_dir.display()
                )),
            };
        };

        let canon_dir = simplify_windows_verbatim_path(
            &std::fs::canonicalize(&target_dir).unwrap_or_else(|_| target_dir.clone()),
        );
        let canon_db = if let Some(fname) = chosen_db.file_name() {
            canon_dir.join(fname)
        } else {
            chosen_db
        };

        if let Err(e) = save_preferred_data_dir(&canon_dir) {
            return LocateStoreResult {
                ok: false,
                cancelled: false,
                data_dir: Some(canon_dir.display().to_string()),
                db_path: Some(canon_db.display().to_string()),
                error: Some(format!("Failed to persist preferred_data_dir: {e}")),
            };
        }

        self.repoint(canon_db.clone());
        LocateStoreResult {
            ok: true,
            cancelled: false,
            data_dir: Some(canon_dir.display().to_string()),
            db_path: Some(canon_db.display().to_string()),
            error: None,
        }
    }

    pub fn probe_daemon_status(&self) -> (bool, Option<String>) {
        probe_daemon_live(&self.data_dir())
    }

    /// Fast (<5ms) network-driven startup preflight for the Chronicle splash sequence:
    /// inspects store/config presence (and TOML syntax), server binary version, bundled sidecar
    /// & standalone CLI sync state, live daemon protocol version, and detected local AI harnesses
    /// without touching SQLite directly.
    pub fn boot_preflight(&self) -> BootPreflightStatus {
        let db_path = self.refresh_db_path_in_data_dir();
        let data_dir = self.data_dir();
        let store_exists = is_nonempty_db_file(&db_path);
        let cfg_path = data_dir.join("config.toml");
        let config_exists = cfg_path.is_file();
        let mut config_error = if cfg_path.exists() {
            match std::fs::read(&cfg_path) {
                Ok(bytes) => match std::str::from_utf8(&bytes) {
                    Ok(raw) => match toml::from_str::<toml::Value>(raw) {
                        Ok(_) => None,
                        Err(e) => Some(format!("config.toml parse error: {e}")),
                    },
                    Err(e) => Some(format!("config.toml is not valid UTF-8: {e}")),
                },
                Err(e) => Some(format!("failed to read config.toml: {e}")),
            }
        } else {
            None
        };
        if let Some(dual_err) = detect_dual_db_conflict(&data_dir) {
            config_error = Some(match config_error {
                Some(prev) => format!("{dual_err} ({prev})"),
                None => dual_err,
            });
        }

        let bin_path = locate_kiroku_binary(&data_dir);
        let binary_version = bin_path.as_deref().and_then(detect_binary_version);
        let sidecar = locate_bundled_sidecar();
        let sidecar_path = sidecar.as_ref().map(|p| p.display().to_string());
        let env_bin_override = if cfg!(not(debug_assertions)) && sidecar.is_some() {
            None
        } else {
            read_env_bin_override()
        };

        let cli_out_of_sync_path = sidecar.as_deref().and_then(|sc| {
            let sidecar_ver = if bin_path.as_deref() == Some(sc) {
                binary_version.clone()
            } else {
                detect_binary_version(sc)
            };
            find_out_of_sync_standalone_cli(sc, sidecar_ver.as_deref())
                .map(|p| p.display().to_string())
        });

        let (daemon_online, daemon_pid, daemon_protocol) = probe_daemon_live_detail(&data_dir);
        let lock_held = daemon_lock_is_held(&data_dir);
        let local_harnesses = self.probe_harnesses_local();
        let detected_harnesses_count = local_harnesses.iter().filter(|h| h.detected).count();
        let wired_harnesses_count = local_harnesses
            .iter()
            .filter(|h| h.detected && h.mcp_wired)
            .count();

        let last_synced_version = read_last_synced_version(&data_dir);
        let version_drifted = match (binary_version.as_deref(), last_synced_version.as_deref()) {
            (Some(bin_ver), Some(synced_ver)) => bin_ver != synced_ver,
            _ => false,
        };
        let needs_upgrade_sync = store_exists
            && (((daemon_online || lock_held) && daemon_protocol < 3)
                || (sidecar_path.is_some() && cli_out_of_sync_path.is_some())
                || version_drifted
                || last_synced_version.is_none());

        BootPreflightStatus {
            store_exists,
            config_exists,
            needs_onboarding: !store_exists && !daemon_online,
            binary_path: bin_path.map(|p| p.display().to_string()),
            binary_version,
            daemon_online,
            daemon_pid,
            daemon_protocol,
            detected_harnesses_count,
            wired_harnesses_count,
            config_error,
            config_path: cfg_path.display().to_string(),
            data_dir_path: data_dir.display().to_string(),
            sidecar_path,
            env_bin_override,
            cli_out_of_sync_path,
            needs_upgrade_sync,
        }
    }

    /// Execute the `UPGRADING.md`-aligned 4-step deterministic splash upgrade & sync pipeline:
    /// 1. Drain any running legacy daemon
    /// 2. Run `kiroku verify` (fail-closed on verification or schema migration failure)
    /// 3. Sync standalone user CLI binaries (AMFI-safe stage-and-rename) & AI harnesses
    /// 4. Launch shared Kiroku daemon (proto v3) and persist `last_synced_version`
    pub fn run_splash_upgrade_sync<F>(
        &self,
        ignore_env_override: bool,
        mut on_progress: F,
    ) -> SplashSyncResult
    where
        F: FnMut(usize, usize, &str, &str, &str),
    {
        const TOTAL: usize = 4;
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let mut steps: Vec<SplashSyncStep> = Vec::with_capacity(TOTAL);

        if let Some(dual_err) = detect_dual_db_conflict(data_dir) {
            on_progress(1, TOTAL, "Drain legacy daemon", "err", &dual_err);
            steps.push(SplashSyncStep {
                id: "drain".into(),
                label: "Drain legacy daemon".into(),
                status: "err".into(),
                detail: dual_err.clone(),
            });
            return SplashSyncResult {
                ok: false,
                steps,
                daemon_pid: None,
                daemon_protocol: 0,
                error: Some(dual_err),
            };
        }

        let Some(bin) = locate_kiroku_binary_opts(data_dir, !ignore_env_override) else {
            let err = "No Kiroku server binary found on host or bundled alongside app.".to_string();
            on_progress(1, TOTAL, "Drain legacy daemon", "err", &err);
            steps.push(SplashSyncStep {
                id: "drain".into(),
                label: "Drain legacy daemon".into(),
                status: "err".into(),
                detail: err.clone(),
            });
            return SplashSyncResult {
                ok: false,
                steps,
                daemon_pid: None,
                daemon_protocol: 0,
                error: Some(err),
            };
        };

        // Step 1/4: Drain legacy daemon
        let s1_label = "Drain legacy daemon";
        on_progress(1, TOTAL, s1_label, "run", "Checking active daemon socket…");
        let (was_live, old_pid, old_proto) = probe_daemon_live_detail(data_dir);
        let lock_held = daemon_lock_is_held(data_dir);
        let bin_ver = detect_binary_version(&bin);
        let last_synced_version = read_last_synced_version(data_dir);
        let version_drifted = match (bin_ver.as_deref(), last_synced_version.as_deref()) {
            (Some(bv), Some(sv)) => bv != sv,
            _ => false,
        };
        let sidecar_for_check = locate_bundled_sidecar();
        let cli_out_of_sync = sidecar_for_check.as_deref().is_some_and(|sc| {
            let sc_ver = if sc == bin.as_path() {
                bin_ver.clone()
            } else {
                detect_binary_version(sc)
            };
            find_out_of_sync_standalone_cli(sc, sc_ver.as_deref()).is_some()
        });
        let live_daemon_ver = if was_live && old_proto >= 3 {
            self.daemon_rpc("daemon/status", serde_json::json!({}))
                .ok()
                .and_then(|res| {
                    res.get("daemon_sig")
                        .and_then(|v| v.as_str())
                        .and_then(|sig| sanitize_semver_tag(sig.split(':').next().unwrap_or("")))
                })
        } else {
            None
        };
        let daemon_ver_matches_bin = match (live_daemon_ver.as_deref(), bin_ver.as_deref()) {
            (Some(dv), Some(bv)) => dv == bv,
            _ => true,
        };
        let reuse_live_proto_v3 = was_live
            && old_proto >= 3
            && !ignore_env_override
            && !version_drifted
            && !cli_out_of_sync
            && last_synced_version.is_none()
            && daemon_ver_matches_bin;

        let (s1_status, s1_detail) = if reuse_live_proto_v3 {
            ("ok", "SKIPPED — proto v3 daemon already online".to_string())
        } else if was_live || lock_held {
            let disp_proto = if old_proto == 0 { 2 } else { old_proto };
            on_progress(
                1,
                TOTAL,
                s1_label,
                "run",
                &format!("Stopping running daemon (proto v{disp_proto})…"),
            );
            if stop_running_daemon(data_dir) {
                (
                    "ok",
                    format!(
                        "OK — stopped daemon{} (proto v{disp_proto}).",
                        old_pid
                            .as_deref()
                            .map(|p| format!(" PID {p}"))
                            .unwrap_or_default()
                    ),
                )
            } else if old_proto < 3 {
                let detail = format!(
                    "Legacy daemon{} (proto v{disp_proto}) did not drain within timeout; refusing to verify or migrate while legacy daemon holds the store.",
                    old_pid
                        .as_deref()
                        .map(|p| format!(" PID {p}"))
                        .unwrap_or_default()
                );
                on_progress(1, TOTAL, s1_label, "err", &detail);
                steps.push(SplashSyncStep {
                    id: "drain".into(),
                    label: s1_label.into(),
                    status: "err".into(),
                    detail: detail.clone(),
                });
                return SplashSyncResult {
                    ok: false,
                    steps,
                    daemon_pid: old_pid,
                    daemon_protocol: old_proto,
                    error: Some(detail),
                };
            } else {
                (
                    "warn",
                    "Previous daemon did not drain cleanly within timeout; continuing to verify."
                        .to_string(),
                )
            }
        } else {
            ("ok", "SKIPPED — daemon already offline.".to_string())
        };
        on_progress(1, TOTAL, s1_label, s1_status, &s1_detail);
        steps.push(SplashSyncStep {
            id: "drain".into(),
            label: s1_label.into(),
            status: s1_status.into(),
            detail: s1_detail,
        });

        // Step 2/4: Verify store & schema migrations (fail-closed!)
        let s2_label = "Verify store & schema migrations";
        on_progress(2, TOTAL, s2_label, "run", "Running kiroku verify…");
        let verify_res = external_command(&bin)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("verify")
            .env("KIROKU_DATA_DIR", data_dir)
            .output();
        match verify_res {
            Ok(out) if out.status.success() => {
                let detail = "Store verified and schema migrations up to date.".to_string();
                on_progress(2, TOTAL, s2_label, "ok", &detail);
                steps.push(SplashSyncStep {
                    id: "verify".into(),
                    label: s2_label.into(),
                    status: "ok".into(),
                    detail,
                });
            }
            Ok(out) => {
                let raw = cli_error_detail(&out);
                let detail = if raw.is_empty() {
                    format!("kiroku verify failed ({})", out.status)
                } else {
                    raw
                };
                on_progress(2, TOTAL, s2_label, "err", &detail);
                steps.push(SplashSyncStep {
                    id: "verify".into(),
                    label: s2_label.into(),
                    status: "err".into(),
                    detail: detail.clone(),
                });
                return SplashSyncResult {
                    ok: false,
                    steps,
                    daemon_pid: None,
                    daemon_protocol: 0,
                    error: Some(detail),
                };
            }
            Err(e) => {
                let detail = format!("Failed to launch {} verify: {e}", bin.display());
                on_progress(2, TOTAL, s2_label, "err", &detail);
                steps.push(SplashSyncStep {
                    id: "verify".into(),
                    label: s2_label.into(),
                    status: "err".into(),
                    detail: detail.clone(),
                });
                return SplashSyncResult {
                    ok: false,
                    steps,
                    daemon_pid: None,
                    daemon_protocol: 0,
                    error: Some(detail),
                };
            }
        }

        // Step 3/4: Sync CLI binary & AI harnesses
        let s3_label = "Sync CLI binary & AI harnesses";
        on_progress(
            3,
            TOTAL,
            s3_label,
            "run",
            "Syncing standalone CLI & AI harnesses…",
        );
        let mut s3_parts: Vec<String> = Vec::new();
        let mut s3_warn = false;
        if let Some(sidecar) = locate_bundled_sidecar() {
            let (cli_notes, had_cli_warn) = sync_standalone_cli_with_sidecar(&sidecar);
            s3_parts.extend(cli_notes);
            if had_cli_warn {
                s3_warn = true;
            }
        }
        let harness_res = external_command(&bin)
            .arg("--data-dir")
            .arg(data_dir)
            .args(["sync-harnesses", "--apply"])
            .env("KIROKU_DATA_DIR", data_dir)
            .output();
        match harness_res {
            Ok(out) if out.status.success() => {
                let summary =
                    summarize_sync_harnesses_output(&String::from_utf8_lossy(&out.stdout));
                if !summary.is_empty() {
                    s3_parts.push(summary);
                } else {
                    s3_parts.push("AI harnesses synced.".to_string());
                }
            }
            Ok(out) => {
                s3_warn = true;
                let err = cli_error_detail(&out);
                s3_parts.push(if err.is_empty() {
                    format!("sync-harnesses warning ({})", out.status)
                } else {
                    format!("sync-harnesses warning: {err}")
                });
            }
            Err(e) => {
                s3_warn = true;
                s3_parts.push(format!("sync-harnesses skipped: {e}"));
            }
        }
        let s3_status = if s3_warn { "warn" } else { "ok" };
        let s3_detail = if s3_parts.is_empty() {
            "CLI & harnesses up to date.".to_string()
        } else {
            s3_parts.join(" · ")
        };
        on_progress(3, TOTAL, s3_label, s3_status, &s3_detail);
        steps.push(SplashSyncStep {
            id: "sync_cli_harnesses".into(),
            label: s3_label.into(),
            status: s3_status.into(),
            detail: s3_detail,
        });

        // Step 4/4: Launch Kiroku daemon (proto v3)
        let s4_label = "Launch Kiroku daemon (proto v3)";
        let (started, final_pid, live, proto, spawn_warn) = if reuse_live_proto_v3 {
            on_progress(
                4,
                TOTAL,
                s4_label,
                "run",
                "Verifying active proto v3 daemon…",
            );
            let (still_live, live_pid, live_proto) = probe_daemon_live_detail(data_dir);
            if still_live && live_proto >= 3 {
                (
                    true,
                    live_pid.or_else(|| old_pid.clone()),
                    true,
                    live_proto,
                    None,
                )
            } else {
                on_progress(4, TOTAL, s4_label, "run", "Launching Kiroku daemon…");
                let (st, sp_pid, sp_warn) = spawn_detached_daemon_with_bin(data_dir, &bin);
                let (lv, lv_pid, pr) = probe_daemon_live_detail(data_dir);
                (st, lv_pid.or(sp_pid), lv, pr, sp_warn)
            }
        } else {
            on_progress(4, TOTAL, s4_label, "run", "Launching Kiroku daemon…");
            let (st, sp_pid, sp_warn) = spawn_detached_daemon_with_bin(data_dir, &bin);
            let (lv, lv_pid, pr) = probe_daemon_live_detail(data_dir);
            (st, lv_pid.or(sp_pid), lv, pr, sp_warn)
        };

        if !started || !live || proto < 3 {
            let detail = if !live {
                spawn_warn.unwrap_or_else(|| {
                    "Daemon failed to come online within warmup window.".to_string()
                })
            } else {
                format!(
                    "Daemon online on legacy protocol v{proto} (requires proto v3). Binary: {}",
                    bin.display()
                )
            };
            on_progress(4, TOTAL, s4_label, "err", &detail);
            steps.push(SplashSyncStep {
                id: "launch_daemon".into(),
                label: s4_label.into(),
                status: "err".into(),
                detail: detail.clone(),
            });
            return SplashSyncResult {
                ok: false,
                steps,
                daemon_pid: final_pid,
                daemon_protocol: proto,
                error: Some(detail),
            };
        }

        let synced_ver = bin_ver.unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        let _ = write_last_synced_version(data_dir, &synced_ver);
        let app_ver = env!("CARGO_PKG_VERSION");
        let _ = write_desktop_state(data_dir, app_ver, true);
        let pending_path = data_dir.join(".desktop_pending_update.json");
        if let Ok(raw_pending) = std::fs::read_to_string(&pending_path) {
            let satisfied = serde_json::from_str::<serde_json::Value>(&raw_pending)
                .ok()
                .and_then(|p| {
                    p.get("to_version").and_then(|v| v.as_str()).map(|to_v| {
                        !is_newer_semver(to_v, &synced_ver) && !is_newer_semver(to_v, app_ver)
                    })
                })
                .unwrap_or(true);
            if satisfied {
                let _ = std::fs::remove_file(&pending_path);
            }
        }

        let s4_detail = format!(
            "Daemon online{} (proto v{proto}).",
            final_pid
                .as_deref()
                .map(|p| format!(" PID {p}"))
                .unwrap_or_default()
        );
        on_progress(4, TOTAL, s4_label, "ok", &s4_detail);
        steps.push(SplashSyncStep {
            id: "launch_daemon".into(),
            label: s4_label.into(),
            status: "ok".into(),
            detail: s4_detail,
        });

        SplashSyncResult {
            ok: true,
            steps,
            daemon_pid: final_pid,
            daemon_protocol: proto,
            error: None,
        }
    }

    /// Resolve an allowlisted local path target strictly inside `self.data_dir()`.
    /// Allowed targets: `"data_dir"`, `"config"`, `"logs"`, `"startup_log"`.
    pub fn resolve_allowed_local_path(&self, target: &str) -> Result<PathBuf> {
        let data_dir = self.data_dir();
        let canonical_root = std::fs::canonicalize(&data_dir)
            .with_context(|| format!("data directory does not exist: {}", data_dir.display()))?;

        let candidate = match target {
            "data_dir" => canonical_root.clone(),
            "config" => canonical_root.join("config.toml"),
            "logs" => {
                let logs_dir = canonical_root.join("logs");
                let is_symlink = std::fs::symlink_metadata(&logs_dir)
                    .map(|m| m.file_type().is_symlink())
                    .unwrap_or(false);
                if !is_symlink && !logs_dir.exists() {
                    std::fs::create_dir_all(&logs_dir)?;
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(
                            &logs_dir,
                            std::fs::Permissions::from_mode(0o700),
                        );
                    }
                }
                logs_dir
            }
            "startup_log" => canonical_root.join("logs").join("daemon-startup.log"),
            other if other.starts_with("sleep_log:") => {
                let fname = &other["sleep_log:".len()..];
                if !is_safe_sleep_log_filename(fname) {
                    anyhow::bail!("refusing to open invalid sleep log filename '{fname}'");
                }
                canonical_root.join("logs").join(fname)
            }
            _ => anyhow::bail!(
                "refusing to open disallowed local path target '{target}' (allowed: data_dir, config, logs, startup_log, sleep_log:<name>)"
            ),
        };

        verify_allowed_path_in_data_dir(&canonical_root, &candidate)
    }

    /// Open an allowlisted local path (`"data_dir" | "config" | "logs" | "startup_log"`) using the
    /// native OS file/folder opener after strictly verifying canonical containment in `data_dir`.
    pub fn open_allowed_local_path(&self, target: &str) -> Result<()> {
        let path = self.resolve_allowed_local_path(target)?;
        #[cfg(target_os = "macos")]
        {
            if matches!(target, "config" | "startup_log") {
                // Prefer the user's bound editor for `.toml`/`.log`, falling back cleanly to the
                // default plain-text editor (`open -t`) when no app is registered for the extension.
                let status = external_host_command("open").arg(&path).status();
                if !matches!(status, Ok(s) if s.success()) {
                    external_host_command("open").arg("-t").arg(&path).spawn()?;
                }
            } else {
                external_host_command("open").arg(&path).spawn()?;
            }
        }
        #[cfg(target_os = "windows")]
        {
            let clean = simplify_windows_verbatim_path(&path);
            external_host_command("explorer").arg(&clean).spawn()?;
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            external_host_command("xdg-open").arg(&path).spawn()?;
        }
        Ok(())
    }

    pub fn resolve_kiroku_binary(&self) -> Option<PathBuf> {
        locate_kiroku_binary(&self.data_dir())
    }

    /// Resolve a persistent `kiroku` daemon binary suitable for OS login/autostart registration.
    /// Inside a Linux AppImage (`APPIMAGE` set or binary mounted under `/tmp/.mount_*`), provisions
    /// `~/.local/bin/kiroku` instead of writing a transient FUSE mount path into systemd/XDG units.
    pub fn resolve_persistent_daemon_binary(&self) -> Result<PathBuf> {
        let resolved = self.resolve_kiroku_binary().ok_or_else(|| {
            anyhow::anyhow!("kiroku server binary not found on PATH or alongside app")
        })?;
        provision_persistent_appimage_cli_if_needed(
            &resolved,
            std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty()),
            user_home_dir().as_deref(),
        )
    }

    pub fn open_default() -> Self {
        Self::new(resolve_db_path())
    }

    pub fn overview(&self) -> Result<OverviewStats> {
        let mut stats: OverviewStats =
            self.daemon_rpc_typed("chronicle/overview", serde_json::json!({}))?;
        stats.rss_mb = daemon_footprint_mb(&self.data_dir(), None);
        Ok(stats)
    }

    pub fn get_index_progress(&self) -> Result<IndexProgressSnapshot> {
        self.daemon_rpc_typed("chronicle/index_progress", serde_json::json!({}))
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
        self.list_episodes_filtered(
            query,
            author,
            category,
            epistemic_status,
            false,
            limit,
            offset,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn list_episodes_filtered(
        &self,
        query: Option<&str>,
        author: Option<&str>,
        category: Option<&str>,
        epistemic_status: Option<&str>,
        dream_only: bool,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<EpisodeRow>> {
        self.daemon_rpc_typed(
            "chronicle/list_episodes",
            serde_json::json!({
                "author": author,
                "category": category,
                "epistemic_status": epistemic_status,
                "query": query,
                "dream_only": dream_only,
                "limit": limit,
                "offset": offset,
            }),
        )
    }

    /// Read `<data_dir>/.sleep_state.json` and return normalized per-agent sleep cycle telemetry.
    pub fn read_sleep_state(&self) -> Result<SleepStateSnapshot> {
        let data_dir = self.data_dir();
        let state_path = data_dir.join(".sleep_state.json");
        if !state_path.is_file() {
            return Ok(SleepStateSnapshot {
                exists: false,
                status: "never_run".to_string(),
                last_run_at: None,
                interval_hours: None,
                dry_run: false,
                results: Vec::new(),
            });
        }
        let raw = std::fs::read_to_string(&state_path)
            .with_context(|| format!("failed to read {}", state_path.display()))?;
        let val: serde_json::Value = serde_json::from_str(&raw)
            .with_context(|| format!("invalid JSON in {}", state_path.display()))?;

        let mut status = val
            .get("status")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .to_string();
        if status == "running"
            && let Some(pid) = val.get("pid").and_then(|v| v.as_u64())
            && !sleep_pid_is_alive(pid)
        {
            status = "stale_running".to_string();
        }
        let last_run_at = val
            .get("last_run_at")
            .and_then(|v| v.as_str())
            .map(str::to_string);
        let interval_hours = val.get("interval_hours").and_then(|v| v.as_u64());
        let dry_run = val
            .get("dry_run")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        let logs_dir = data_dir.join("logs");
        let mut results = Vec::new();
        if let Some(arr) = val.get("results").and_then(|v| v.as_array()) {
            for item in arr {
                let Some(agent_id) = item.get("agent_id").and_then(|v| v.as_str()) else {
                    continue;
                };
                let parse_pass = |k: &str| -> Option<SleepPassStatus> {
                    let obj = item.get(k)?.as_object()?;
                    Some(SleepPassStatus {
                        status: obj
                            .get("status")
                            .and_then(|v| v.as_str())
                            .unwrap_or("unknown")
                            .to_string(),
                        exit_code: obj
                            .get("exit_code")
                            .and_then(|v| v.as_i64())
                            .and_then(|n| i32::try_from(n).ok()),
                        log_file: obj
                            .get("log_file")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                        error_excerpt: obj
                            .get("error_excerpt")
                            .and_then(|v| v.as_str())
                            .map(str::to_string),
                    })
                };
                let pass1 = parse_pass("pass1");
                let pass2 = parse_pass("pass2");
                let log_file = item
                    .get("log_file")
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| pass2.as_ref().and_then(|p| p.log_file.clone()))
                    .or_else(|| pass1.as_ref().and_then(|p| p.log_file.clone()));
                let log_filename = log_file.as_deref().and_then(|lf| {
                    let base = Path::new(lf).file_name()?.to_str()?;
                    if is_safe_sleep_log_filename(base) && logs_dir.join(base).is_file() {
                        Some(base.to_string())
                    } else {
                        None
                    }
                });
                results.push(SleepAgentRunStatus {
                    agent_id: agent_id.to_string(),
                    harness: item
                        .get("harness")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    model: item
                        .get("model")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    status: item
                        .get("status")
                        .and_then(|v| v.as_str())
                        .unwrap_or("unknown")
                        .to_string(),
                    execution_mode: item
                        .get("execution_mode")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    tool_policy: item
                        .get("tool_policy")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    exit_code: item
                        .get("exit_code")
                        .and_then(|v| v.as_i64())
                        .and_then(|n| i32::try_from(n).ok()),
                    error: item
                        .get("error")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    error_excerpt: item
                        .get("error_excerpt")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    log_file,
                    log_filename,
                    started_at: item
                        .get("started_at")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    finished_at: item
                        .get("finished_at")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    duration_secs: item.get("duration_secs").and_then(|v| v.as_u64()),
                    soft_overrun_secs: item.get("soft_overrun_secs").and_then(|v| v.as_u64()),
                    pending_sessions: item.get("pending_sessions").and_then(|v| v.as_u64()),
                    unconsolidated_episodes: item
                        .get("unconsolidated_episodes")
                        .and_then(|v| v.as_u64()),
                    workdir: item
                        .get("workdir")
                        .and_then(|v| v.as_str())
                        .map(str::to_string),
                    shared_workspace: item.get("shared_workspace").and_then(|v| v.as_bool()),
                    pass1,
                    pass2,
                });
            }
        }

        Ok(SleepStateSnapshot {
            exists: true,
            status,
            last_run_at,
            interval_hours,
            dry_run,
            results,
        })
    }

    pub fn list_chapters(
        &self,
        author: Option<&str>,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<ChapterDetail>> {
        self.daemon_rpc_typed(
            "chronicle/list_chapters",
            serde_json::json!({
                "author": author,
                "query": query,
                "limit": limit,
                "offset": offset,
            }),
        )
    }

    /// Search episodes, chapters, facts, core memory, and raw turns via the daemon RPC.
    pub fn spotlight_search(
        &self,
        query: &str,
        kind: Option<&str>,
        limit: usize,
    ) -> Result<SpotlightResponse> {
        self.daemon_rpc_typed(
            "chronicle/search",
            serde_json::json!({
                "query": query,
                "kind": kind,
                "limit": limit,
            }),
        )
    }

    pub fn chapter_detail(&self, id: &str) -> Result<ChapterDetail> {
        self.daemon_rpc_typed("chronicle/chapter_detail", serde_json::json!({ "id": id }))
    }

    pub fn top_hubs(&self, limit: usize) -> Result<Vec<HubNode>> {
        self.daemon_rpc_typed(
            "chronicle/top_hubs",
            serde_json::json!({ "limit": limit.clamp(1, 200) }),
        )
    }

    pub fn causal_graph(&self, center_id: Option<&str>) -> Result<CausalGraph> {
        self.causal_graph_with_hops(center_id, 2)
    }

    pub fn causal_graph_with_hops(
        &self,
        center_id: Option<&str>,
        max_hops: u8,
    ) -> Result<CausalGraph> {
        self.daemon_rpc_typed(
            "chronicle/causal_graph",
            serde_json::json!({
                "center_id": center_id,
                "max_hops": max_hops.clamp(1, 4),
            }),
        )
    }

    /// Return EVERY active episode and chapter plus ALL causal_links for the full 3D constellation view.
    pub fn full_constellation(&self) -> Result<CausalGraph> {
        self.daemon_rpc_typed("chronicle/full_constellation", serde_json::json!({}))
    }

    pub fn get_graph_node(&self, kind: Option<&str>, id: &str) -> Result<Option<GraphNodeDetail>> {
        self.daemon_rpc_typed(
            "chronicle/get_node",
            serde_json::json!({
                "kind": kind,
                "id": id,
            }),
        )
    }

    pub fn list_core_sections(&self) -> Result<Vec<CoreSectionRow>> {
        self.daemon_rpc_typed("chronicle/list_core_sections", serde_json::json!({}))
    }

    pub fn core_section_history(&self, scope: &str, section: &str) -> Result<Vec<CoreRevisionRow>> {
        self.daemon_rpc_typed(
            "chronicle/core_history",
            serde_json::json!({
                "scope": scope,
                "section": section,
            }),
        )
    }

    pub fn list_facts(
        &self,
        include_retired: bool,
        epistemic_status: Option<&str>,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<FactRow>> {
        self.list_facts_ledger(
            include_retired,
            epistemic_status,
            query,
            false,
            limit,
            offset,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn list_facts_ledger(
        &self,
        include_retired: bool,
        epistemic_status: Option<&str>,
        query: Option<&str>,
        latest_only: bool,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<FactRow>> {
        self.daemon_rpc_typed(
            "chronicle/list_facts",
            serde_json::json!({
                "include_retired": include_retired,
                "epistemic_status": epistemic_status,
                "query": query,
                "latest_only": latest_only,
                "limit": limit,
                "offset": offset,
            }),
        )
    }

    pub fn fact_history(
        &self,
        subject: &str,
        predicate: &str,
        scope: Option<&str>,
    ) -> Result<Vec<FactRow>> {
        self.daemon_rpc_typed(
            "chronicle/fact_history",
            serde_json::json!({
                "subject": subject,
                "predicate": predicate,
                "scope": scope,
            }),
        )
    }

    pub fn item_evidence_details(
        &self,
        item_type: &str,
        item_id: &str,
    ) -> Result<ItemEvidenceDetails> {
        self.daemon_rpc_typed(
            "chronicle/item_evidence",
            serde_json::json!({
                "item_type": item_type,
                "item_id": item_id,
            }),
        )
    }

    pub fn rigor_snapshot(&self) -> Result<RigorSnapshot> {
        self.daemon_rpc_typed("chronicle/rigor_snapshot", serde_json::json!({}))
    }

    /// Daemon-free local filesystem probe of installed AI harnesses & orchestrators.
    /// Safe to invoke during onboarding or while the Kiroku daemon is offline.
    pub fn probe_harnesses_local(&self) -> Vec<HarnessProbe> {
        self.probe_harnesses_with_roster(&AgentRosterDb::default())
    }

    fn probe_harnesses_with_roster(&self, db_roster: &AgentRosterDb) -> Vec<HarnessProbe> {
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
        let cfg_redacted = self.read_config_redacted().ok();
        let t3_userdata = {
            let cfg_opt = cfg_redacted
                .as_ref()
                .and_then(|c| c.paths_t3_userdata_dir.clone());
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

        let omp_cfg = home.join(".omp").join("agent").join("mcp.json");
        let pi_cfg = home.join(".pi").join("agent").join("mcp.json");
        let has_omp =
            !home.as_os_str().is_empty() && (home.join(".omp").exists() || omp_cfg.exists());
        let has_pi = !home.as_os_str().is_empty() && (home.join(".pi").exists() || pi_cfg.exists());
        let (omp_pi_slug, omp_pi_cfg, omp_pi_cmd) = if is_kiroku_mcp_wired("omp", &omp_cfg) {
            (
                "omp",
                omp_cfg.clone(),
                "kiroku install-mcp --harness omp --agent-id default --apply",
            )
        } else if is_kiroku_mcp_wired("pi", &pi_cfg)
            || (has_pi && !has_omp)
            || (pi_cfg.exists() && !omp_cfg.exists())
        {
            (
                "pi",
                pi_cfg.clone(),
                "kiroku install-mcp --harness pi --agent-id default --apply",
            )
        } else {
            (
                "omp",
                omp_cfg.clone(),
                "kiroku install-mcp --harness omp --agent-id default --apply",
            )
        };

        let harness_defs: [(&str, &str, bool, PathBuf, &str); 8] = [
            (
                "Claude Code",
                "claude",
                !home.as_os_str().is_empty()
                    && (home.join(".claude").exists() || home.join(".claude.json").exists()),
                home.join(".claude.json"),
                "kiroku install-mcp --harness claude --agent-id claude --apply",
            ),
            (
                "Antigravity",
                "antigravity",
                agy_detected,
                agy_cfg,
                "kiroku install-mcp --harness antigravity --agent-id gemini --apply",
            ),
            (
                "Codex CLI",
                "codex",
                !home.as_os_str().is_empty()
                    && (home.join(".codex").exists()
                        || home.join(".codex").join("config.toml").exists()),
                home.join(".codex").join("config.toml"),
                "kiroku install-mcp --harness codex --agent-id codex",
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
                omp_pi_slug,
                has_omp || has_pi,
                omp_pi_cfg,
                omp_pi_cmd,
            ),
        ];
        let cfg_aliases: HashMap<String, String> = cfg_redacted
            .as_ref()
            .map(|c| {
                c.aliases
                    .iter()
                    .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase()))
                    .collect()
            })
            .unwrap_or_default();
        let cfg_sleep_agents: Vec<(String, String)> = cfg_redacted
            .as_ref()
            .map(|c| {
                c.sleep_agents
                    .iter()
                    .map(|sa| {
                        (
                            sa.agent_id.trim().to_ascii_lowercase(),
                            sa.harness.trim().to_ascii_lowercase(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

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
                let available_lineages = probe_available_lineages_for_harness(
                    slug,
                    &cfg_p,
                    &home,
                    wired_agent_id.as_deref(),
                    &agent_budgets,
                    db_roster,
                    &cfg_aliases,
                    &cfg_sleep_agents,
                );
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
                    available_lineages,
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
            available_lineages: probe_available_lineages_for_harness(
                "t3",
                &t3_userdata,
                &home,
                None,
                &HashMap::new(),
                db_roster,
                &cfg_aliases,
                &cfg_sleep_agents,
            ),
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
            sample_snippet: "KIROKU_AGENT_ID=default hc".to_string(),
            default_brief_budget: 16384,
            max_brief_budget: 49152,
            wired_brief_budget: None,
            wired_agent_id: None,
            agent_budgets: HashMap::new(),
            available_lineages: probe_available_lineages_for_harness(
                "herdr",
                &herdr_dir,
                &home,
                None,
                &HashMap::new(),
                db_roster,
                &cfg_aliases,
                &cfg_sleep_agents,
            ),
        });
        harnesses
    }

    pub fn ops_snapshot(&self) -> Result<OpsSnapshot> {
        self.refresh_db_path_in_data_dir();
        let db_snap: OpsDbSnapshot =
            self.daemon_rpc_typed("chronicle/ops_db_snapshot", serde_json::json!({}))?;
        let db_roster: AgentRosterDb = self
            .daemon_rpc_typed("chronicle/agent_roster_db", serde_json::json!({}))
            .unwrap_or_default();
        let harnesses = self.probe_harnesses_with_roster(&db_roster);
        let data_dir = self.data_dir();
        let db_path = self.db_path();
        let (daemon_socket_present, daemon_pid) = probe_daemon_live(&data_dir);
        let embedder_loaded = self
            .daemon_rpc("daemon/status", serde_json::json!({}))
            .ok()
            .and_then(|v| v.get("embedder_loaded").and_then(|b| b.as_bool()));

        let rss_mb = daemon_footprint_mb(&data_dir, daemon_pid.as_deref());
        Ok(OpsSnapshot {
            integrity_heads: db_snap.integrity_heads,
            schema_version: db_snap.schema_version,
            harnesses,
            daemon_socket_present,
            daemon_pid,
            embedder_loaded,
            pending_sessions_hint: db_snap.pending_sessions_hint,
            unconsolidated_episodes_hint: db_snap.unconsolidated_episodes_hint,
            db_path_display: format_config_path_display(&db_path),
            rss_mb,
            activity_30d: db_snap.activity_30d,
        })
    }

    pub fn list_raw_turns(
        &self,
        query: Option<&str>,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<RawTurnRow>> {
        self.daemon_rpc_typed(
            "chronicle/list_raw_turns",
            serde_json::json!({
                "query": query,
                "limit": limit,
                "offset": offset,
            }),
        )
    }

    pub fn raw_turn_content(&self, id: &str) -> Result<String> {
        let val = self.daemon_rpc(
            "chronicle/raw_turn_content",
            serde_json::json!({ "id": id }),
        )?;
        val.get("content")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "daemon RPC `chronicle/raw_turn_content` response missing string `content` field"
                )
            })
    }

    pub fn read_config_redacted(&self) -> Result<RedactedConfigSnapshot> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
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
                        timeout_secs: t.get("timeout_secs").and_then(|v| v.as_integer()),
                        timeout_mode: t
                            .get("timeout_mode")
                            .and_then(|v| v.as_str())
                            .map(|s| s.trim().to_ascii_lowercase())
                            .filter(|s| matches!(s.as_str(), "soft" | "hard")),
                        pass2_timeout_secs: t
                            .get("pass2_timeout_secs")
                            .and_then(|v| v.as_integer()),
                        pass2_timeout_mode: t
                            .get("pass2_timeout_mode")
                            .and_then(|v| v.as_str())
                            .map(|s| s.trim().to_ascii_lowercase())
                            .filter(|s| matches!(s.as_str(), "soft" | "hard")),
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
            embedder_idle_unload_secs: get_i64("embedder", "idle_unload_secs", 300).clamp(0, 86400),
            vector_cache_quant: get_str("search", "vector_cache_quant", "auto"),
            recency_weight: get_f64("search", "recency_weight", 0.0),
            recency_half_life_days: get_f64("search", "recency_half_life_days", 45.0),
            boot_brief_budget_bytes: get_i64("boot", "brief_budget_bytes", 8192),
            sleep_enabled: get_bool("sleep", "enabled", false),
            sleep_interval_hours: get_i64("sleep", "interval_hours", 12),
            sleep_idle_mins: get_i64("sleep", "idle_mins", 15),
            sleep_timeout_secs: get_i64("sleep", "timeout_secs", 300),
            sleep_timeout_mode: {
                let raw = get_str("sleep", "timeout_mode", "soft");
                match raw.trim().to_ascii_lowercase().as_str() {
                    "hard" => "hard".to_string(),
                    _ => "soft".to_string(),
                }
            },
            sleep_pass2_timeout_secs: get_opt_i64("sleep", "pass2_timeout_secs"),
            sleep_pass2_timeout_mode: get_opt_str("sleep", "pass2_timeout_mode")
                .map(|s| s.trim().to_ascii_lowercase())
                .filter(|s| matches!(s.as_str(), "soft" | "hard")),
            sleep_soft_grace_secs: get_i64("sleep", "soft_grace_secs", 300).clamp(0, 7200),
            sleep_startup_stall_secs: get_i64("sleep", "startup_stall_secs", 300).clamp(0, 7200),
            sleep_sandbox_dir: get_opt_str("sleep", "sandbox_dir")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            sleep_shared_workspace: get_bool("sleep", "shared_workspace", false),
            default_sleep_sandbox_display: format_config_path_display(
                &data_dir.join(".sleep_sandbox"),
            ),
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

    pub fn agent_identities(&self) -> Result<Vec<AgentIdentity>> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let cfg_path = data_dir.join("config.toml");
        let cfg_val: toml::Value = if cfg_path.exists() {
            let raw = std::fs::read_to_string(&cfg_path).unwrap_or_default();
            toml::from_str(&raw).unwrap_or(toml::Value::Table(toml::map::Map::new()))
        } else {
            toml::Value::Table(toml::map::Map::new())
        };

        let home = user_home_dir().unwrap_or_default();
        let expand_path = |p: &str| -> PathBuf { expand_tilde_path(p, Some(&home)) };

        // 1. Collect all known lineages & inferred harness/profile hints from the live daemon
        // (graceful empty fallback if daemon is offline during first-time setup).
        let db_roster: AgentRosterDb = self
            .daemon_rpc_typed("chronicle/agent_roster_db", serde_json::json!({}))
            .unwrap_or_default();

        let mut agent_ids: BTreeSet<String> = BTreeSet::new();
        for id in db_roster.agent_ids {
            let norm = id.trim().to_ascii_lowercase();
            if !norm.is_empty() {
                agent_ids.insert(norm);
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

        // 3. Merge daemon-inferred harness & Hermes profile hints for lineages without explicit config
        for (ag, h) in db_roster.inferred_harnesses {
            let norm = ag.trim().to_ascii_lowercase();
            let hn = normalize_harness(&h);
            if !norm.is_empty() && !hn.is_empty() {
                agent_ids.insert(norm.clone());
                harness_map.entry(norm).or_insert(hn);
            }
        }
        for (ag, p) in db_roster.inferred_profiles {
            let norm = ag.trim().to_ascii_lowercase();
            let pn = p.trim();
            if !norm.is_empty() && !pn.is_empty() {
                agent_ids.insert(norm.clone());
                profile_map.entry(norm).or_insert_with(|| pn.to_string());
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

    /// Return the curated ONNX embedding model catalog enriched with live hardware-probe
    /// recommendations (delegated to `kiroku init --recommend` when installed, with graceful
    /// offline fallback) and exact on-disk model installation state.
    pub fn embedder_catalog(&self) -> Result<EmbedderCatalogSnapshot> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let kiroku_bin = locate_kiroku_binary(data_dir);
        let probe: Option<serde_json::Value> = kiroku_bin.as_ref().and_then(|bin| {
            let out = external_command(bin)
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
        let mut fallback_model_roots: Vec<PathBuf> = Vec::new();
        if let Ok(exe) = std::env::current_exe()
            && let Some(p) = exe.parent()
        {
            let cand = p.join("models");
            if cand != models_root && !fallback_model_roots.contains(&cand) {
                fallback_model_roots.push(cand);
            }
        }
        if let Some(ref bin) = kiroku_bin
            && let Some(p) = bin.parent()
        {
            let cand = p.join("models");
            if cand != models_root && !fallback_model_roots.contains(&cand) {
                fallback_model_roots.push(cand);
            }
        }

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
                let resolved_mdir = std::iter::once(&models_root)
                    .chain(fallback_model_roots.iter())
                    .map(|root| root.join(spec.dir_slug))
                    .find(|d| {
                        d.join(spec.onnx_local_name).is_file() && d.join("tokenizer.json").is_file()
                    });
                let installed = resolved_mdir.is_some();
                let disk_bytes = resolved_mdir.as_deref().map(dir_size_bytes).unwrap_or(0);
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

        let mut custom_models = scan_custom_onnx_models(&models_root);
        for alt_root in &fallback_model_roots {
            for cm in scan_custom_onnx_models(alt_root) {
                if !custom_models
                    .iter()
                    .any(|e| e.id.eq_ignore_ascii_case(&cm.id))
                {
                    custom_models.push(cm);
                }
            }
        }
        custom_models.sort_by_key(|a| a.id.to_lowercase());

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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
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

        let mut cmd = external_command(&bin);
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

        let expected_bytes = spec.approx_disk_mb.max(1) * 1024 * 1024;
        let (stop_poll, poll_handle) = spawn_model_download_progress_poller(
            stage_dir.join("models"),
            spec.preset.to_string(),
            0,
            expected_bytes,
            on_progress,
        );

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
        let data_dir = self.data_dir();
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
    /// with SHA-256 optimistic concurrency, strict symlink rejection, `0600` temp+fsync+rename,
    /// backup creation, and optional graceful daemon reload.
    pub fn save_config_patch(&self, req: &ConfigSaveRequest) -> Result<ConfigSaveResult> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        reject_symlink(data_dir)?;
        std::fs::create_dir_all(data_dir)
            .with_context(|| format!("failed to ensure data dir {}", data_dir.display()))?;
        let canon_data_dir = std::fs::canonicalize(data_dir)
            .with_context(|| format!("failed to canonicalize data dir {}", data_dir.display()))?;
        let raw_cfg_path = data_dir.join("config.toml");
        // Strictly reject symlinks on config.toml (and config.toml.bak) and enforce containment inside canonical data_dir!
        reject_symlink(&raw_cfg_path)?;
        reject_symlink(&raw_cfg_path.with_extension("toml.bak"))?;
        let target_path = if raw_cfg_path.exists() {
            let canon_cfg = std::fs::canonicalize(&raw_cfg_path)
                .with_context(|| format!("failed to canonicalize {}", raw_cfg_path.display()))?;
            if canon_cfg.parent() != Some(canon_data_dir.as_path())
                || !canon_cfg.starts_with(&canon_data_dir)
            {
                anyhow::bail!(
                    "refusing to modify config.toml outside canonical data_dir ({}): {}",
                    canon_data_dir.display(),
                    canon_cfg.display()
                );
            }
            canon_cfg
        } else {
            canon_data_dir.join("config.toml")
        };
        reject_symlink(&target_path)?;
        reject_symlink(&target_path.with_extension("toml.bak"))?;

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

        let mut cfg_snap: Option<RedactedConfigSnapshot> = None;
        let mut applied = 0usize;
        for ch in &req.changes {
            if ch.section.trim() == "integrity" && ch.key.trim() == "key_file" && cfg_snap.is_none()
            {
                cfg_snap = Some(self.read_config_redacted()?);
            }
            apply_validated_config_change(&mut doc, ch, data_dir, cfg_snap.as_ref())?;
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

        // Cross-validate final `[integrity].key_file` against final `[backup].dest`,
        // `[backup].transcript_dest`, and `[backup].vault_dir` so backup/vault edits
        // (or patch ordering) can never encompass the external HMAC key!
        if let Some(raw_kf) = doc
            .get("integrity")
            .and_then(|v| v.as_table())
            .and_then(|t| t.get("key_file"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let touches_key_or_backup = req.changes.iter().any(|c| {
                let sec = c.section.trim();
                let key = c.key.trim();
                (sec == "integrity" && key == "key_file")
                    || (sec == "backup" && matches!(key, "dest" | "transcript_dest" | "vault_dir"))
            });
            if touches_key_or_backup {
                let home = user_home_dir();
                let expanded = expand_tilde_path(raw_kf, home.as_deref());
                if Path::new(raw_kf)
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                    || expanded
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    anyhow::bail!("[integrity].key_file cannot contain parent traversal (`..`)");
                }
                if !expanded.is_absolute() {
                    anyhow::bail!(
                        "[integrity].key_file must be an absolute path (e.g. ~/.config/kiroku/hmac.key)"
                    );
                }
                reject_symlink(&expanded)?;
                let resolved_key = resolve_lexical_canonical(&expanded)?;
                let mut effective_cfg = match cfg_snap {
                    Some(s) => s,
                    None => self.read_config_redacted()?,
                };
                if let Some(backup_tbl) = doc.get("backup").and_then(|v| v.as_table()) {
                    effective_cfg.backup_dests_configured = backup_tbl
                        .get("dest")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    effective_cfg.backup_transcript_dests = backup_tbl
                        .get("transcript_dest")
                        .and_then(|v| v.as_array())
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|x| x.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default();
                    effective_cfg.backup_vault_dir = backup_tbl
                        .get("vault_dir")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string);
                } else {
                    effective_cfg.backup_dests_configured.clear();
                    effective_cfg.backup_transcript_dests.clear();
                    effective_cfg.backup_vault_dir = None;
                }
                validate_safe_hmac_key_path(
                    &resolved_key,
                    data_dir,
                    &effective_cfg,
                    home.as_deref(),
                )?;
            }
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
        let db_path = self.refresh_db_path_in_data_dir();
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let config_exists = data_dir.join("config.toml").is_file();
        let kiroku_bin = locate_kiroku_binary(data_dir).map(|p| p.to_string_lossy().into_owned());
        let os_username = std::env::var("USER")
            .or_else(|_| std::env::var("USERNAME"))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (db_exists, episodes, raw_turns) = match self
            .daemon_rpc_typed::<SetupDbProbe>("chronicle/setup_db_probe", serde_json::json!({}))
        {
            Ok(probe) => (probe.db_exists, probe.episodes, probe.raw_turns),
            Err(_) => (is_nonempty_db_file(&db_path), 0, 0),
        };

        let existing_prompts = load_existing_backfill_prompts(data_dir);
        let harnesses = self.probe_harnesses_local();
        // Align with `boot_preflight().needs_onboarding`: existing CLI DBs without `config.toml` do NOT need onboarding.
        let needs_onboarding = !db_exists;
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
            harnesses,
        })
    }

    /// Bootstrap Kiroku via `kiroku init` with allowlisted embed model & options.
    pub fn run_kiroku_init(&self, req: &InitRequest) -> Result<InitResult> {
        self.run_kiroku_init_with_progress(req, |_| {})
    }

    /// Bootstrap Kiroku via `kiroku init`, emitting 250ms `ModelDownloadProgress` ticks
    /// against `<data_dir>/models` whenever an ONNX model download is active.
    pub fn run_kiroku_init_with_progress<F>(
        &self,
        req: &InitRequest,
        on_progress: F,
    ) -> Result<InitResult>
    where
        F: FnMut(ModelDownloadProgress) + Send + 'static,
    {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;

        let agent = req.agent_id.trim();
        if !is_safe_slug(agent) {
            anyhow::bail!("invalid default lineage id {agent:?}");
        }
        let embed_preset_opt = req
            .embed_model
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty());
        if let Some(ref ep) = embed_preset_opt
            && !matches!(
                ep.as_str(),
                "balanced" | "fast" | "multilingual" | "heavy" | "http" | "none"
            )
        {
            anyhow::bail!("unsupported embed model preset {ep:?}");
        }
        let interval = req.watcher_interval_secs.clamp(10, 3600);

        let mut cmd = external_command(&bin);
        cmd.arg("--data-dir")
            .arg(data_dir)
            .arg("init")
            .args(["--agent", agent]);
        if let Some(ref ep) = embed_preset_opt {
            cmd.args(["--embed-model", ep]);
        }
        cmd.args(["--watcher-interval", &interval.to_string()]);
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
        if let Some(ort) = find_existing_ort_dylib(data_dir) {
            cmd.env("ORT_DYLIB_PATH", ort);
        }
        cmd.stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());

        let models_dir = data_dir.join("models");
        let baseline_bytes = dir_size_bytes(&models_dir);
        let poller_spec = match embed_preset_opt.as_deref() {
            Some("none" | "http") => None,
            Some(p) => BUILTIN_ONNX_MODELS.iter().find(|m| m.preset == p),
            None if !data_dir.join("config.toml").is_file() => {
                BUILTIN_ONNX_MODELS.iter().find(|m| m.preset == "balanced")
            }
            None => None,
        };
        let active_poller = poller_spec.and_then(|spec| {
            let mdir = models_dir.join(spec.dir_slug);
            let already_installed =
                mdir.join(spec.onnx_local_name).is_file() && mdir.join("tokenizer.json").is_file();
            if already_installed {
                None
            } else {
                let expected = spec.approx_disk_mb.max(1) * 1024 * 1024;
                Some(spawn_model_download_progress_poller(
                    models_dir.clone(),
                    spec.preset.to_string(),
                    baseline_bytes,
                    expected,
                    on_progress,
                ))
            }
        });

        let out_res = cmd
            .spawn()
            .with_context(|| format!("failed to launch {}", bin.display()))
            .and_then(|child| child.wait_with_output().map_err(Into::into));
        if let Some((stop_poll, poll_handle)) = active_poller {
            stop_poll.store(true, Ordering::SeqCst);
            let _ = poll_handle.join();
        }
        let out = out_res?;
        if !out.status.success() {
            anyhow::bail!("kiroku init failed: {}", cli_error_detail(&out));
        }

        // Reconcile any changed config keys when `config.toml` already exists (e.g. `RE-RUN INIT`
        // without `--force-config`) plus `defaults.timezone` and cleared `user.aliases`.
        if let Ok(snap) = self.read_config_redacted()
            && snap.exists
            && snap.config_error.is_none()
        {
            let mut changes: Vec<ConfigChange> = Vec::new();
            if snap.default_agent_id != agent {
                changes.push(ConfigChange {
                    section: "defaults".into(),
                    key: "agent_id".into(),
                    value: Some(serde_json::json!(agent)),
                });
            }
            if let Some(tz) = req
                .timezone
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                && snap.timezone != tz
            {
                changes.push(ConfigChange {
                    section: "defaults".into(),
                    key: "timezone".into(),
                    value: Some(serde_json::json!(tz)),
                });
            }
            if snap.watcher_enabled != req.watcher_enabled {
                changes.push(ConfigChange {
                    section: "watcher".into(),
                    key: "enabled".into(),
                    value: Some(serde_json::json!(req.watcher_enabled)),
                });
            }
            if snap.watcher_interval_secs != interval {
                changes.push(ConfigChange {
                    section: "watcher".into(),
                    key: "interval_secs".into(),
                    value: Some(serde_json::json!(interval)),
                });
            }
            if snap.user_aliases != aliases {
                changes.push(ConfigChange {
                    section: "user".into(),
                    key: "aliases".into(),
                    value: Some(serde_json::json!(aliases)),
                });
            }
            if !changes.is_empty() {
                self.save_config_patch(&ConfigSaveRequest {
                    expected_sha256: snap.config_sha256,
                    changes,
                    sleep_agents: None,
                    reload_daemon: probe_daemon_live(data_dir).0,
                })?;
            }
        }

        self.refresh_db_path_in_data_dir();
        let synced_ver =
            detect_binary_version(&bin).unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_string());
        let _ = write_last_synced_version(data_dir, &synced_ver);
        let _ = write_desktop_state(data_dir, env!("CARGO_PKG_VERSION"), true);

        let parsed: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_default();
        let fallback_model = embed_preset_opt
            .or_else(|| self.read_config_redacted().ok().map(|c| c.embedder_model))
            .unwrap_or_else(|| "balanced".to_string());
        let embed_model = parsed
            .get("embed_model")
            .and_then(|v| v.as_str())
            .unwrap_or(&fallback_model)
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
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
            let home = user_home_dir().unwrap_or_default();
            let named_profile_exists = !home.as_os_str().is_empty()
                && !ag.eq_ignore_ascii_case("default")
                && !ag.eq_ignore_ascii_case("hermes")
                && home.join(".hermes").join("profiles").join(ag).is_dir();
            let cfg = self.read_config_redacted().ok();
            let configured_profiles: Vec<String> = cfg
                .as_ref()
                .map(|c| c.paths_hermes_profiles.clone())
                .unwrap_or_default();

            let check_hermes_json = |stdout: &str, ctx_label: &str| -> Result<()> {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(stdout) {
                    if let Some(err) = val
                        .get("apply_error")
                        .and_then(|v| v.as_str())
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        anyhow::bail!("install-hermes-plugin{ctx_label} failed: {err}");
                    }
                    if val.get("applied").and_then(|v| v.as_bool()) == Some(false) {
                        anyhow::bail!(
                            "install-hermes-plugin{ctx_label} did not apply changes: {stdout}"
                        );
                    }
                }
                Ok(())
            };

            if named_profile_exists {
                let out = external_command(&bin)
                    .arg("--data-dir")
                    .arg(data_dir)
                    .args([
                        "install-hermes-plugin",
                        "--profile",
                        ag,
                        "--agent-id",
                        ag,
                        "--budget",
                        &budget_clamped.to_string(),
                        "--apply",
                    ])
                    .output()
                    .with_context(|| format!("failed to launch {}", bin.display()))?;
                if !out.status.success() {
                    anyhow::bail!(
                        "install-hermes-plugin (--profile {ag}) failed: {}",
                        cli_error_detail(&out)
                    );
                }
                let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
                check_hermes_json(&detail, &format!(" (--profile {ag})"))?;
                return Ok(CliActionResult {
                    ok: true,
                    summary: format!(
                        "Installed native Hermes MemoryProvider plugin (profile={ag}, agent={ag})"
                    ),
                    detail: (!detail.is_empty()).then_some(detail),
                });
            }

            let mut details = Vec::new();
            let valid_profiles: Vec<String> = configured_profiles
                .iter()
                .map(|s| s.trim().to_string())
                .filter(|p| !p.is_empty() && is_safe_slug(p))
                .collect();
            if !valid_profiles.is_empty() {
                for p in &valid_profiles {
                    let mut cmd = external_command(&bin);
                    cmd.arg("--data-dir").arg(data_dir).args([
                        "install-hermes-plugin",
                        "--profile",
                        p,
                        "--budget",
                        &budget_clamped.to_string(),
                        "--apply",
                    ]);
                    if valid_profiles.len() == 1
                        || p.eq_ignore_ascii_case(ag)
                        || (!ag.eq_ignore_ascii_case("default")
                            && !ag.eq_ignore_ascii_case("hermes"))
                    {
                        cmd.args(["--agent-id", ag]);
                    }
                    let out = cmd
                        .output()
                        .with_context(|| format!("failed to launch {}", bin.display()))?;
                    if !out.status.success() {
                        anyhow::bail!(
                            "install-hermes-plugin (--profile {p}) failed: {}",
                            cli_error_detail(&out)
                        );
                    }
                    let txt = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    check_hermes_json(&txt, &format!(" (--profile {p})"))?;
                    details.push(txt);
                }
                return Ok(CliActionResult {
                    ok: true,
                    summary: format!(
                        "Installed native Hermes MemoryProvider plugin for profile(s): {} (agent={ag})",
                        valid_profiles.join(", ")
                    ),
                    detail: Some(details.join("\n")),
                });
            }
            let discovered_profiles = if !home.as_os_str().is_empty() {
                probe_hermes_profile_lineages(&home)
            } else {
                Vec::new()
            };
            let mut cmd = external_command(&bin);
            cmd.arg("--data-dir")
                .arg(data_dir)
                .arg("install-hermes-plugin");
            if discovered_profiles.len() <= 1 {
                cmd.args(["--all-profiles", "--agent-id", ag]);
            } else if ag.eq_ignore_ascii_case("default") || ag.eq_ignore_ascii_case("hermes") {
                cmd.arg("--all-profiles");
            } else {
                cmd.args(["--profile", "default", "--agent-id", ag]);
            }
            cmd.args(["--budget", &budget_clamped.to_string(), "--apply"]);
            let out = cmd
                .output()
                .with_context(|| format!("failed to launch {}", bin.display()))?;
            if !out.status.success() {
                anyhow::bail!("install-hermes-plugin failed: {}", cli_error_detail(&out));
            }
            let detail = String::from_utf8_lossy(&out.stdout).trim().to_string();
            check_hermes_json(&detail, "")?;
            return Ok(CliActionResult {
                ok: true,
                summary: format!("Installed native Hermes MemoryProvider plugin (agent={ag})"),
                detail: (!detail.is_empty()).then_some(detail),
            });
        }

        if matches!(h_norm, "codex" | "grok") {
            let home =
                user_home_dir().ok_or_else(|| anyhow::anyhow!("cannot determine home dir"))?;
            let target = home.join(format!(".{h_norm}")).join("config.toml");
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            reject_symlink(&target)?;
            let raw = if target.exists() {
                std::fs::read_to_string(&target)?
            } else {
                String::new()
            };
            let mut doc = raw
                .parse::<toml_edit::DocumentMut>()
                .with_context(|| format!("failed to parse {}", target.display()))?;
            if !doc.contains_key("mcp_servers") {
                let mut t = toml_edit::Table::new();
                t.set_implicit(true);
                doc["mcp_servers"] = toml_edit::Item::Table(t);
            }
            let mcp_servers = doc["mcp_servers"].as_table_mut().ok_or_else(|| {
                anyhow::anyhow!("[mcp_servers] in {} is not a table", target.display())
            })?;
            if !mcp_servers.contains_key("kiroku") {
                mcp_servers["kiroku"] = toml_edit::Item::Table(toml_edit::Table::new());
            }
            let kiroku_tbl = mcp_servers["kiroku"]
                .as_table_mut()
                .ok_or_else(|| anyhow::anyhow!("[mcp_servers.kiroku] is not a table"))?;
            kiroku_tbl["command"] = toml_edit::value(bin.to_string_lossy().as_ref());
            let mut args_arr = toml_edit::Array::new();
            args_arr.push("mcp");
            kiroku_tbl["args"] = toml_edit::value(args_arr);
            if h_norm == "grok" {
                kiroku_tbl["enabled"] = toml_edit::value(true);
            }
            if !kiroku_tbl.contains_key("env") {
                kiroku_tbl["env"] = toml_edit::Item::Table(toml_edit::Table::new());
            }
            let env_tbl = kiroku_tbl["env"]
                .as_table_mut()
                .ok_or_else(|| anyhow::anyhow!("[mcp_servers.kiroku.env] is not a table"))?;
            env_tbl["KIROKU_DATA_DIR"] = toml_edit::value(data_dir.to_string_lossy().as_ref());
            env_tbl["KIROKU_AGENT_ID"] = toml_edit::value(ag);
            env_tbl["KIROKU_BRIEF_BUDGET"] = toml_edit::value(budget_clamped.to_string());

            write_safe_backup(&target, "toml.kiroku.bak")?;
            write_private_atomic(&target, doc.to_string().as_bytes())?;
            return Ok(CliActionResult {
                ok: true,
                summary: format!("Wired MCP for {h_norm} (agent={ag})"),
                detail: Some(format!("Updated {}", target.display())),
            });
        }

        if h_norm == "opencode" {
            let home =
                user_home_dir().ok_or_else(|| anyhow::anyhow!("cannot determine home dir"))?;
            let primary = home.join(".config").join("opencode").join("opencode.jsonc");
            let fallback = home.join(".config").join("opencode").join("opencode.json");
            let target =
                if primary.symlink_metadata().is_ok() || fallback.symlink_metadata().is_err() {
                    primary
                } else {
                    fallback
                };
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            reject_symlink(&target)?;
            let mut doc: serde_json::Value = if target.exists() {
                let raw = std::fs::read_to_string(&target)?;
                let cleaned = strip_jsonc_comments_and_trailing_commas(&raw);
                let parsed: serde_json::Value = serde_json::from_str(&cleaned)
                    .with_context(|| format!("failed to parse {}", target.display()))?;
                if jsonc_has_comments(&raw) {
                    if let Some(spliced) =
                        splice_opencode_kiroku_env_in_place(&raw, ag, &budget_clamped.to_string())
                    {
                        write_safe_backup(&target, "kiroku.bak")?;
                        write_private_atomic(&target, spliced.as_bytes())?;
                        return Ok(CliActionResult {
                            ok: true,
                            summary: format!("Wired MCP for opencode (agent={ag})"),
                            detail: Some(format!(
                                "Updated {} in place (preserved JSONC comments)",
                                target.display()
                            )),
                        });
                    }
                    anyhow::bail!(
                        "opencode.jsonc contains comments; refusing to strip comments — paste the snippet from COPY CFG or use opencode.json"
                    );
                }
                parsed
            } else {
                serde_json::json!({})
            };
            let root = doc
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("{} must be a JSON object", target.display()))?;
            let mcp_obj = root
                .entry("mcp".to_string())
                .or_insert_with(|| serde_json::json!({}))
                .as_object_mut()
                .ok_or_else(|| anyhow::anyhow!("'mcp' in {} is not an object", target.display()))?;
            let entry = serde_json::json!({
                "type": "local",
                "command": [bin.to_string_lossy(), "mcp"],
                "enabled": true,
                "environment": {
                    "KIROKU_DATA_DIR": data_dir.to_string_lossy(),
                    "KIROKU_AGENT_ID": ag,
                    "KIROKU_BRIEF_BUDGET": budget_clamped.to_string(),
                }
            });
            let use_servers_nest = mcp_obj.get("servers").and_then(|v| v.as_object()).is_some();
            if use_servers_nest {
                if let Some(srvs) = mcp_obj.get_mut("servers").and_then(|v| v.as_object_mut()) {
                    srvs.insert("kiroku".to_string(), entry);
                }
            } else {
                mcp_obj.insert("kiroku".to_string(), entry);
            }
            write_safe_backup(&target, "kiroku.bak")?;
            let rendered = serde_json::to_string_pretty(&doc)? + "\n";
            write_private_atomic(&target, rendered.as_bytes())?;
            return Ok(CliActionResult {
                ok: true,
                summary: format!("Wired MCP for opencode (agent={ag})"),
                detail: Some(format!("Updated {}", target.display())),
            });
        }

        let out = external_command(&bin)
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
        parse_install_mcp_cli_result(h_norm, ag, &detail)
    }

    /// Sync embedded `SKILL.md`, Hermes `MemoryProvider`, and fenced protocol blocks across harnesses.
    pub fn run_sync_harnesses(&self, init_markers: bool) -> Result<CliActionResult> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let mut cmd = external_command(&bin);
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let out = external_command(&bin)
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
                let model_harnesses: Vec<String> = m
                    .get("harnesses")
                    .and_then(|v| v.as_array())
                    .map(|hs| {
                        hs.iter()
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
                        harnesses: Vec::new(),
                    });
                entry.sessions += sessions;
                entry.turns += turns;
                entry.is_fallback = entry.is_fallback || is_fallback;
                for w in workspaces {
                    if !entry.workspaces.contains(&w) {
                        entry.workspaces.push(w);
                    }
                }
                for h in model_harnesses {
                    if !entry.harnesses.contains(&h) {
                        entry.harnesses.push(h);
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let mode = match req.mode.trim().to_ascii_lowercase().as_str() {
            "single" => "single",
            "multi-lineage" | "multi" => "multi-lineage",
            other => anyhow::bail!("unsupported backfill mode {other:?}"),
        };
        let mut cmd = external_command(&bin);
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
                        let text = read_confined_backfill_prompt(data_dir, Path::new(p))?;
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let mut cmd = external_command(&bin);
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
        // (`kiroku verify --forensic`, never resealing!).
        let forensic_diff = if !ok {
            let mut dcmd = external_command(&bin);
            dcmd.arg("--data-dir")
                .arg(data_dir)
                .arg("verify")
                .arg("--forensic");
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
        if token_path.symlink_metadata().is_err() {
            anyhow::bail!(
                "HTTP bearer token file not found at {} (start the daemon with http.enabled = true to auto-generate it).",
                format_config_path_display(&token_path)
            );
        }
        let raw = read_file_nofollow_string(&token_path)
            .with_context(|| format!("failed to read {}", token_path.display()))?;
        let token = raw.trim().to_string();
        if token.is_empty() {
            anyhow::bail!(
                "HTTP bearer token file {} is empty",
                format_config_path_display(&token_path)
            );
        }
        copy_secret_to_os_clipboard(&token)?;
        record_ephemeral_clipboard_secret(Some(token.clone()));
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
    /// Rejects paths inside `<data_dir>`, backup/vault roots, world-writable directories, or any
    /// Git repository, writes atomically with `0600` (`O_CREAT | O_EXCL | O_NOFOLLOW`), and never
    /// returns key bytes over IPC.
    pub fn provision_hmac_key(&self, req: &HmacProvisionRequest) -> Result<HmacProvisionResult> {
        let db_path = self.db_path();
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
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
        if Path::new(&raw_target)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
            || expanded
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            anyhow::bail!("HMAC key path cannot contain parent traversal (`..`)");
        }
        if !expanded.is_absolute() {
            anyhow::bail!(
                "HMAC key path must be an absolute path (e.g. ~/.config/kiroku/hmac.key)"
            );
        }
        reject_symlink(&expanded)?;
        let resolved = resolve_lexical_canonical(&expanded)?;
        validate_safe_hmac_key_path(&resolved, data_dir, &cfg, home.as_deref())?;

        let created_new = if resolved.symlink_metadata().is_ok() {
            reject_symlink(&resolved)?;
            if !req.use_existing {
                anyhow::bail!(
                    "Refusing to overwrite existing key file at {} — choose a new path or select 'Use existing key file'.",
                    format_config_path_display(&resolved)
                );
            }
            if let Some(parent) = resolved.parent() {
                ensure_safe_hmac_parent_dir(parent, data_dir)?;
            }
            let existing = read_file_nofollow_string(&resolved).with_context(|| {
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
                ensure_safe_hmac_parent_dir(parent, data_dir)?;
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
        let save_res = self.save_config_patch(&ConfigSaveRequest {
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

        if req.run_reseal && is_nonempty_db_file(&db_path) {
            let bin = require_kiroku_binary(data_dir)?;
            if let Ok(bk) = self.run_backup_now() {
                backup_summary = Some(bk.summary);
            }
            let out = external_command(&bin)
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
            let restart_res = self.daemon_control("restart")?;
            if !restart_res.ok {
                anyhow::bail!(
                    "HMAC key provisioned & chains resealed, but daemon restart failed: {}",
                    restart_res.detail
                );
            }
            if let Ok(v) = self.run_chain_verify(true) {
                verified_ok = v.ok;
            }
        } else if probe_daemon_live(data_dir).0 || daemon_lock_is_held(data_dir) {
            let restart_res = self.daemon_control("restart")?;
            if !restart_res.ok {
                anyhow::bail!(
                    "HMAC key configured at {}, but daemon restart failed: {}",
                    stored_path,
                    restart_res.detail
                );
            }
        }

        Ok(HmacProvisionResult {
            key_path: resolved.display().to_string(),
            key_path_display: stored_path,
            created_new,
            config_updated: save_res.applied_changes > 0,
            backup_summary,
            reseal_ok,
            reseal_detail,
            verified_ok,
        })
    }

    /// Trigger a real WAL-safe online backup via `kiroku backup`, parsing structured JSON
    /// output (`skipped`, destination errors/unmounted drives, vault errors / `push_pending`).
    pub fn run_backup_now(&self) -> Result<BackupRunResult> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let out = external_command(&bin)
            .env("KIROKU_DATA_DIR", data_dir)
            .arg("--data-dir")
            .arg(data_dir)
            .arg("backup")
            .output()
            .with_context(|| format!("failed to launch {}", bin.display()))?;
        if !out.status.success() {
            anyhow::bail!("kiroku backup failed: {}", cli_error_detail(&out));
        }
        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        parse_backup_output_json(&stdout)
    }

    /// Regenerate and prune `<data_dir>/markdown/` via `kiroku sync-markdown`.
    pub fn run_sync_markdown(&self) -> Result<CliActionResult> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = locate_kiroku_binary(data_dir).ok_or_else(|| {
            anyhow::anyhow!(
                "kiroku server binary not found (checked {}/bin, ~/.local/bin, PATH)",
                data_dir.parent().unwrap_or(data_dir).display()
            )
        })?;
        let out = external_command(&bin)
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = locate_kiroku_binary(data_dir).ok_or_else(|| {
            anyhow::anyhow!(
                "kiroku server binary not found (checked {}/bin, ~/.local/bin, PATH)",
                data_dir.parent().unwrap_or(data_dir).display()
            )
        })?;
        let mut cmd = external_command(&bin);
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        match act.as_str() {
            "stop" => {
                let (was_live, _) = probe_daemon_live(data_dir);
                let lock_held = daemon_lock_is_held(data_dir);
                if !was_live && !lock_held {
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
                let still_locked = daemon_lock_is_held(data_dir);
                let running = still_live || still_locked;
                Ok(DaemonControlResult {
                    ok: stopped && !running,
                    action: act,
                    running,
                    pid,
                    detail: if !running {
                        "Daemon stopped cleanly.".to_string()
                    } else {
                        "Daemon shutdown requested; still draining.".to_string()
                    },
                })
            }
            "start" => {
                let (was_live, pid, proto) = probe_daemon_live_detail(data_dir);
                let lock_held = daemon_lock_is_held(data_dir);
                if was_live && proto >= 3 {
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
                let upgraded_legacy = (was_live && proto < 3) || (!was_live && lock_held);
                if upgraded_legacy {
                    let _ = stop_running_daemon(data_dir);
                }
                let (started, new_pid, warn) = spawn_detached_daemon(data_dir);
                Ok(DaemonControlResult {
                    ok: started,
                    action: act,
                    running: started,
                    pid: new_pid.clone(),
                    detail: warn.unwrap_or_else(|| {
                        format!(
                            "{}{}.",
                            if upgraded_legacy {
                                "Upgraded & restarted daemon"
                            } else {
                                "Daemon online"
                            },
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let mut cmd = external_command(&bin);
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
        let home = user_home_dir();
        self.apply_custom_mcp_json_with_home(req, home.as_deref())
    }

    fn apply_custom_mcp_json_with_home(
        &self,
        req: &CustomMcpApplyRequest,
        home: Option<&Path>,
    ) -> Result<CliActionResult> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let container = req.container_key.trim();
        if !matches!(container, "mcpServers" | "context_servers" | "mcp") {
            anyhow::bail!(
                "unsupported JSON container key '{container}'; expected mcpServers, context_servers, or mcp"
            );
        }
        let agent = req.agent_id.trim();
        if !agent.is_empty() && !is_safe_slug(agent) {
            anyhow::bail!("invalid agent_id '{agent}'");
        }
        let budget = req.budget.clamp(2048, 49152);
        let kiroku_bin = locate_kiroku_binary(data_dir)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| "kiroku".to_string());

        let mut actions: Vec<String> = Vec::new();

        // 1. Optional safe JSON merge into target MCP client config file (strictly confined under $HOME)
        if let Some(raw_path) = req
            .config_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let home_dir =
                home.ok_or_else(|| anyhow::anyhow!("cannot determine user home directory"))?;
            if Path::new(raw_path)
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                anyhow::bail!("MCP config path cannot contain parent traversal (`..`)");
            }
            let target = expand_tilde_path(raw_path, Some(home_dir));
            if target
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
            {
                anyhow::bail!("MCP config path cannot contain parent traversal (`..`)");
            }
            if !target.is_absolute() {
                anyhow::bail!("MCP config path must be absolute or start with ~/");
            }
            reject_symlink(&target)?;
            let canon_home =
                std::fs::canonicalize(home_dir).unwrap_or_else(|_| home_dir.to_path_buf());
            let resolved_target = resolve_lexical_canonical(&target)?;
            if resolved_target == canon_home || !resolved_target.starts_with(&canon_home) {
                anyhow::bail!(
                    "refusing to write MCP config outside user home directory ({}): {}",
                    canon_home.display(),
                    target.display()
                );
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

            let mut env_map = serde_json::Map::new();
            env_map.insert(
                "KIROKU_DATA_DIR".to_string(),
                serde_json::Value::String(data_dir.to_string_lossy().to_string()),
            );
            if !agent.is_empty() {
                env_map.insert(
                    "KIROKU_AGENT_ID".to_string(),
                    serde_json::Value::String(agent.to_string()),
                );
            }
            env_map.insert(
                "KIROKU_BRIEF_BUDGET".to_string(),
                serde_json::Value::String(budget.to_string()),
            );
            let env_val = serde_json::Value::Object(env_map);

            let entry = if container == "context_servers" {
                // Zed context_servers schema
                serde_json::json!({
                    "command": {
                        "path": kiroku_bin,
                        "args": ["--data-dir", data_dir.to_string_lossy(), "mcp"],
                        "env": env_val,
                    }
                })
            } else if container == "mcp" {
                // OpenCode-style local MCP schema
                serde_json::json!({
                    "type": "local",
                    "command": [kiroku_bin, "--data-dir", data_dir.to_string_lossy(), "mcp"],
                    "environment": env_val,
                    "enabled": true,
                })
            } else {
                // Standard MCP JSON schema (Windsurf, Cline, Roo Code, Claude Desktop, Cursor, etc.)
                serde_json::json!({
                    "command": kiroku_bin,
                    "args": ["--data-dir", data_dir.to_string_lossy(), "mcp"],
                    "env": env_val,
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
            write_safe_backup(&target, "json.kiroku.bak")?;
            let rendered = serde_json::to_string_pretty(&doc)? + "\n";
            write_private_atomic(&target, rendered.as_bytes())?;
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let out = external_command(&bin)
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let bin = require_kiroku_binary(data_dir)?;
        let out = external_command(&bin)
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let cli_version = detect_kiroku_cli_version(data_dir);
        let (check_enabled, _, interval_hours) = read_updates_config(data_dir);
        let repo = CANONICAL_UPDATE_REPO;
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
            .redirects(0)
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
                    let parsed = parse_github_release_json(&body, repo, &current, cli_version);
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let current = env!("CARGO_PKG_VERSION").to_string();
        let repo = CANONICAL_UPDATE_REPO;
        let user_agent = format!("kiroku-chronicle/{current}");
        let mut steps: Vec<ReconcileStep> = Vec::new();

        let url = format!("https://api.github.com/repos/{repo}/releases/tags/{canonical_tag}");
        let agent = ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(std::time::Duration::from_secs(6))
            .timeout_read(std::time::Duration::from_secs(30))
            .build();
        let body: serde_json::Value = agent
            .get(&url)
            .set("User-Agent", &user_agent)
            .set("Accept", "application/vnd.github+json")
            .call()
            .map_err(|e| anyhow::anyhow!("failed to fetch release {canonical_tag}: {e}"))?
            .into_json()
            .map_err(|e| anyhow::anyhow!("failed to parse release {canonical_tag}: {e}"))?;

        let rel = parse_github_release_json(&body, repo, &current, None);

        // 1. Pre-update WAL-safe backup (best-effort if backup destinations are configured)
        match self.run_backup_now() {
            Ok(res) if res.ok => steps.push(ReconcileStep {
                id: "backup".into(),
                label: "Pre-update WAL backup".into(),
                status: "ok".into(),
                detail: res.summary,
            }),
            Ok(res) if res.skipped => steps.push(ReconcileStep {
                id: "backup".into(),
                label: "Pre-update WAL backup".into(),
                status: "skipped".into(),
                detail: res.summary,
            }),
            Ok(res) => steps.push(ReconcileStep {
                id: "backup".into(),
                label: "Pre-update WAL backup".into(),
                status: "warn".into(),
                detail: res.error.unwrap_or(res.summary),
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

        if !is_trusted_release_download_url(&asset.download_url, repo, &canonical_tag, &asset.name)
        {
            anyhow::bail!(
                "refusing untrusted installer asset URL: {}",
                asset.download_url
            );
        }

        // 2. Download installer asset into <data_dir>/updates/<tag>/<asset.name>
        let updates_dir = data_dir.join("updates").join(&canonical_tag);
        std::fs::create_dir_all(&updates_dir)?;
        reject_symlink(&updates_dir)?;
        let safe_name = Path::new(&asset.name)
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| is_safe_release_asset_name(s))
            .ok_or_else(|| anyhow::anyhow!("invalid installer asset filename"))?;
        let dest = updates_dir.join(safe_name);
        reject_symlink(&dest)?;
        let tmp = updates_dir.join(format!("{safe_name}.part.{}", std::process::id()));
        if tmp.symlink_metadata().is_ok() {
            reject_symlink(&tmp)?;
            let _ = std::fs::remove_file(&tmp);
        }

        let resp = open_pinned_github_release_stream(
            &agent,
            &asset.download_url,
            &user_agent,
            repo,
            &canonical_tag,
        )
        .with_context(|| format!("download failed for {safe_name}"))?;
        // Stream installer to disk with O_NOFOLLOW | O_EXCL (`create_new(true)`) and a hard 512 MiB cap
        const MAX_INSTALLER_BYTES: u64 = 512 * 1024 * 1024;
        let mut reader = resp.into_reader();
        let mut part_opts = std::fs::OpenOptions::new();
        part_opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            part_opts.mode(0o600);
            part_opts.custom_flags(libc::O_NOFOLLOW);
        }
        let mut out_file = part_opts
            .open(&tmp)
            .with_context(|| format!("failed to create staging file {}", tmp.display()))?;
        let mut hasher = Sha256::new();
        let mut buf = [0u8; 64 * 1024];
        let mut written: u64 = 0;
        loop {
            let n = match std::io::Read::read(&mut reader, &mut buf) {
                Ok(n) => n,
                Err(e) => {
                    drop(out_file);
                    let _ = std::fs::remove_file(&tmp);
                    return Err(e.into());
                }
            };
            if n == 0 {
                break;
            }
            written = written.saturating_add(n as u64);
            if written > MAX_INSTALLER_BYTES {
                drop(out_file);
                let _ = std::fs::remove_file(&tmp);
                anyhow::bail!("refusing installer exceeding 512 MiB limit");
            }
            if let Err(e) = std::io::Write::write_all(&mut out_file, &buf[..n]) {
                drop(out_file);
                let _ = std::fs::remove_file(&tmp);
                return Err(e.into());
            }
            hasher.update(&buf[..n]);
        }
        out_file.sync_all()?;
        drop(out_file);

        // 3. Fail-closed SHA-256 verification against the release SHA256SUMS manifest (CLI parity)
        let actual_sha = {
            let mut out = String::with_capacity(64);
            for b in hasher.finalize() {
                use std::fmt::Write as _;
                let _ = write!(&mut out, "{b:02x}");
            }
            out
        };
        let Some(ref sums_url) = asset.sha256_url else {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!(
                "refusing to install {safe_name}: release {canonical_tag} is missing SHA256SUMS manifest"
            );
        };
        let sums_name = sums_url.rsplit('/').next().unwrap_or("");
        if !is_trusted_release_download_url(sums_url, repo, &canonical_tag, sums_name) {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!("refusing untrusted SHA256SUMS URL: {sums_url}");
        }
        let sums_resp = match open_pinned_github_release_stream(
            &agent,
            sums_url,
            &user_agent,
            repo,
            &canonical_tag,
        ) {
            Ok(r) => r,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(anyhow::anyhow!("failed to download SHA256SUMS: {e}"));
            }
        };
        let sums_txt = sums_resp.into_string().map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            anyhow::anyhow!("invalid SHA256SUMS encoding: {e}")
        })?;
        let expected = match find_expected_sha256(&sums_txt, safe_name) {
            Ok(h) => h,
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                return Err(e);
            }
        };
        if !expected.eq_ignore_ascii_case(&actual_sha) {
            let _ = std::fs::remove_file(&tmp);
            anyhow::bail!(
                "SHA-256 mismatch for {safe_name} (expected {expected}, got {actual_sha})"
            );
        }
        let sha_verified = true;
        reject_symlink(&dest)?;
        std::fs::rename(&tmp, &dest)?;
        steps.push(ReconcileStep {
            id: "download".into(),
            label: format!("Download {safe_name}"),
            status: "ok".into(),
            detail: format!("SHA-256 verified ({}…)", &actual_sha[..12]),
        });

        // 4. Clean daemon stop (fail-closed!) + stage post-update handoff marker so next boot runs reconciliation
        if probe_daemon_live(data_dir).0 || daemon_lock_is_held(data_dir) {
            let stopped = stop_running_daemon(data_dir);
            if !stopped || probe_daemon_live(data_dir).0 || daemon_lock_is_held(data_dir) {
                anyhow::bail!(
                    "refusing to launch installer for {canonical_tag}: running Kiroku daemon did not stop cleanly; stop the daemon manually and retry"
                );
            }
            steps.push(ReconcileStep {
                id: "daemon_stop".into(),
                label: "Drain & stop daemon".into(),
                status: "ok".into(),
                detail: "Shared daemon drained and stopped cleanly.".into(),
            });
        }

        let pending = serde_json::json!({
            "from_version": current,
            "to_version": clean_ver,
            "changelog_md": rel.changelog_md,
            "release_url": rel.release_url,
            "staged_at": now_unix_secs(),
        });
        let _ = write_private_atomic(
            &data_dir.join(".desktop_pending_update.json"),
            serde_json::to_string_pretty(&pending)
                .unwrap_or_default()
                .as_bytes(),
        );

        // 5. Launch native OS installer
        let launched = launch_os_installer(&dest).is_ok();
        let install_hint = platform_install_instructions(&dest, launched);
        steps.push(ReconcileStep {
            id: "launch_installer".into(),
            label: "Launch native installer".into(),
            status: if launched { "ok" } else { "warn" }.into(),
            detail: install_hint.clone(),
        });

        Ok(AppUpdateInstallResult {
            ok: true,
            tag: canonical_tag,
            downloaded_path: Some(dest.to_string_lossy().to_string()),
            sha256_verified: sha_verified,
            installer_launched: launched,
            opened_release_page: false,
            steps,
            summary: format!("Installer ready for v{clean_ver} — {install_hint}"),
        })
    }

    /// Inspect whether Desktop just upgraded (or has a CLI/daemon version skew) and needs
    /// the rigorous post-update reconciliation pipeline.
    pub fn check_post_update_state(&self) -> Result<PostUpdateState> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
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
            if let Some(ref prev_v) = prev {
                if is_newer_semver(&current, prev_v) {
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
                let _ = write_desktop_state(data_dir, &current, false);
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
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
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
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

fn read_last_synced_version(data_dir: &Path) -> Option<String> {
    let path = data_dir.join(".desktop_state.json");
    let raw = std::fs::read_to_string(&path).ok()?;
    let obj = serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&raw).ok()?;
    obj.get("last_synced_version")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn write_last_synced_version(data_dir: &Path, version: &str) -> Result<()> {
    std::fs::create_dir_all(data_dir)?;
    let path = data_dir.join(".desktop_state.json");
    let mut obj = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&s).ok())
        .unwrap_or_default();
    obj.insert("last_synced_version".into(), serde_json::json!(version));
    obj.insert("last_synced_at".into(), serde_json::json!(now_unix_secs()));
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    std::fs::write(&tmp, serde_json::to_string_pretty(&obj)?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

fn is_safe_sleep_log_filename(name: &str) -> bool {
    name.starts_with("sleep-")
        && name.ends_with(".log")
        && name.len() <= 160
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn sleep_pid_is_alive(pid: u64) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let Ok(p) = i32::try_from(pid) else {
            return false;
        };
        let rc = unsafe { libc::kill(p, 0) };
        if rc == 0 {
            return true;
        }
        matches!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::EPERM)
        )
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        true
    }
}

fn verify_allowed_path_in_data_dir(canonical_root: &Path, candidate: &Path) -> Result<PathBuf> {
    let canonical_target = std::fs::canonicalize(candidate)
        .with_context(|| format!("path does not exist: {}", candidate.display()))?;
    if !canonical_target.starts_with(canonical_root) {
        anyhow::bail!(
            "refusing to open path outside data_dir: {}",
            candidate.display()
        );
    }
    let logs_dir = canonical_root.join("logs");
    let allowed = [
        canonical_root.to_path_buf(),
        canonical_root.join("config.toml"),
        logs_dir.clone(),
        logs_dir.join("daemon-startup.log"),
    ];
    let is_allowed_sleep_log = canonical_target.parent() == Some(logs_dir.as_path())
        && canonical_target
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(is_safe_sleep_log_filename);
    if !is_allowed_sleep_log && !allowed.iter().any(|p| p == &canonical_target) {
        anyhow::bail!(
            "refusing to open non-allowlisted path inside data_dir: {}",
            canonical_target.display()
        );
    }
    Ok(canonical_target)
}

const CANONICAL_UPDATE_REPO: &str = "GBMilady/kiroku";

fn read_updates_config(data_dir: &Path) -> (bool, String, u64) {
    let mut enabled = true;
    let repo = CANONICAL_UPDATE_REPO.to_string();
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
    }
    (enabled, repo, interval_hours)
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

fn external_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(target_os = "linux")]
    {
        cmd.env_remove("LD_LIBRARY_PATH");
    }
    cmd
}

fn external_host_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = external_command(program);
    #[cfg(target_os = "linux")]
    {
        cmd.env_remove("GIO_MODULE_DIR")
            .env_remove("GSETTINGS_SCHEMA_DIR")
            .env_remove("GTK_PATH")
            .env_remove("GTK_EXE_PREFIX")
            .env_remove("GDK_PIXBUF_MODULE_FILE")
            .env_remove("GDK_PIXBUF_MODULEDIR");
    }
    cmd
}

fn simplify_windows_verbatim_path(path: &Path) -> PathBuf {
    let Some(s) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(unc_tail) = s
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| s.strip_prefix(r"\\?\unc\"))
    {
        return PathBuf::from(format!(r"\\{unc_tail}"));
    }
    if let Some(drive_tail) = s.strip_prefix(r"\\?\") {
        let bytes = drive_tail.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return PathBuf::from(drive_tail);
        }
    }
    path.to_path_buf()
}

fn spawn_model_download_progress_poller<F>(
    watch_models_dir: PathBuf,
    preset_label: String,
    baseline_bytes: u64,
    expected_bytes: u64,
    mut on_progress: F,
) -> (Arc<AtomicBool>, std::thread::JoinHandle<()>)
where
    F: FnMut(ModelDownloadProgress) + Send + 'static,
{
    let stop_poll = Arc::new(AtomicBool::new(false));
    let stop_poll_worker = Arc::clone(&stop_poll);
    let handle = std::thread::spawn(move || {
        use std::time::{Duration, Instant};
        let mut last_bytes: u64 = 0;
        let mut last_tick = Instant::now();
        let mut ewma_bps: f64 = 0.0;
        let target_total = expected_bytes.max(1);
        on_progress(ModelDownloadProgress {
            preset: preset_label.clone(),
            downloaded_bytes: 0,
            total_bytes: target_total,
            percent: 0.0,
            speed_bps: 0.0,
            eta_secs: None,
            phase: "downloading".to_string(),
        });
        while !stop_poll_worker.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(250));
            if stop_poll_worker.load(Ordering::SeqCst) {
                break;
            }
            let now = Instant::now();
            let dt = now.duration_since(last_tick).as_secs_f64().max(0.05);
            let cur_bytes = dir_size_bytes(&watch_models_dir).saturating_sub(baseline_bytes);
            let delta = cur_bytes.saturating_sub(last_bytes);
            let inst_bps = (delta as f64) / dt;
            if delta > 0 {
                ewma_bps = if ewma_bps <= 1.0 {
                    inst_bps
                } else {
                    0.35 * inst_bps + 0.65 * ewma_bps
                };
            } else {
                ewma_bps *= 0.85;
            }
            last_bytes = cur_bytes;
            last_tick = now;

            let pct = ((cur_bytes as f64 / target_total as f64) * 100.0).clamp(0.0, 99.0);
            let phase = if cur_bytes >= target_total.saturating_mul(97) / 100 {
                "verifying"
            } else {
                "downloading"
            };
            let eta = if ewma_bps > 4096.0 && cur_bytes < target_total {
                Some(((target_total - cur_bytes) as f64 / ewma_bps).ceil() as u64)
            } else {
                None
            };
            on_progress(ModelDownloadProgress {
                preset: preset_label.clone(),
                downloaded_bytes: cur_bytes,
                total_bytes: target_total,
                percent: pct,
                speed_bps: if ewma_bps > 512.0 { ewma_bps } else { 0.0 },
                eta_secs: eta,
                phase: phase.to_string(),
            });
        }
    });
    (stop_poll, handle)
}

fn parse_install_mcp_cli_result(
    harness: &str,
    agent_id: &str,
    stdout: &str,
) -> Result<CliActionResult> {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(stdout) {
        if let Some(err) = val
            .get("apply_error")
            .or_else(|| val.get("error"))
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            anyhow::bail!("install-mcp ({harness}) failed: {err}");
        }
        if let Some(harnesses_obj) = val.get("harnesses").and_then(|v| v.as_object()) {
            let mut errs: Vec<String> = Vec::new();
            let mut applied_count = 0usize;
            for (h_key, entry) in harnesses_obj {
                if let Some(err) = entry
                    .get("apply_error")
                    .or_else(|| entry.get("error"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    errs.push(format!("{h_key}: {err}"));
                }
                if entry.get("applied").and_then(|v| v.as_bool()) == Some(true) {
                    applied_count += 1;
                }
            }
            if !errs.is_empty() {
                anyhow::bail!("install-mcp ({harness}) error: {}", errs.join("; "));
            }
            if !harness.eq_ignore_ascii_case("all") {
                if let Some(target_entry) = harnesses_obj
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(harness))
                    .map(|(_, v)| v)
                    && target_entry.get("applied").and_then(|v| v.as_bool()) == Some(false)
                {
                    let hint = target_entry
                        .get("note")
                        .or_else(|| target_entry.get("auto_allow_note"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("CLI did not apply MCP configuration changes");
                    anyhow::bail!("install-mcp ({harness}) did not apply changes: {hint}");
                }
            } else if !harnesses_obj.is_empty() && applied_count == 0 {
                anyhow::bail!(
                    "install-mcp (all) did not apply changes to any detected harness config"
                );
            }
        }
    }
    Ok(CliActionResult {
        ok: true,
        summary: format!("Wired MCP for {harness} (agent={agent_id})"),
        detail: (!stdout.is_empty()).then(|| stdout.to_string()),
    })
}

fn parse_backup_output_json(stdout: &str) -> Result<BackupRunResult> {
    let trimmed = stdout.trim();
    let raw: serde_json::Value = serde_json::from_str(trimmed)
        .with_context(|| format!("invalid JSON output from `kiroku backup`: {trimmed}"))?;

    let skipped = raw
        .get("skipped")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let reason = raw
        .get("reason")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);

    if skipped {
        let msg = match reason.as_deref() {
            Some(r) => format!("Backup skipped ({r})"),
            None => "Backup skipped".to_string(),
        };
        return Ok(BackupRunResult {
            ok: false,
            skipped: true,
            reason,
            warnings: Vec::new(),
            error: None,
            summary: msg,
            detail: trimmed.to_string(),
            raw,
        });
    }

    let mut errors: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    if let Some(top_err) = raw
        .get("error")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        errors.push(top_err.to_string());
    }
    if let Some(top_warns) = raw.get("warnings").and_then(|v| v.as_array()) {
        for w in top_warns.iter().filter_map(|x| x.as_str()) {
            let wt = w.trim();
            if !wt.is_empty() {
                warnings.push(wt.to_string());
            }
        }
    }

    let inspect_dest_section = |section: &serde_json::Value,
                                label: &str,
                                require_at_least_one_ok: bool,
                                errors: &mut Vec<String>,
                                warnings: &mut Vec<String>| {
        if section.get("status").and_then(|v| v.as_str()) == Some("error") {
            let msg = section
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("backup failed");
            errors.push(format!("{label}: {msg}"));
        }
        if let Some(arr) = section.get("destinations").and_then(|v| v.as_array()) {
            let mut ok_count = 0usize;
            let mut unmounted_count = 0usize;
            for item in arr {
                let dst = item
                    .get("destination")
                    .or_else(|| item.get("root"))
                    .or_else(|| item.get("path"))
                    .and_then(|v| v.as_str())
                    .unwrap_or(label);
                match item.get("status").and_then(|v| v.as_str()) {
                    Some("ok") => ok_count += 1,
                    Some("skipped_unmounted") => {
                        unmounted_count += 1;
                        warnings.push(format!("{label} skipped unmounted destination: {dst}"));
                    }
                    Some(st) => {
                        let msg = item.get("error").and_then(|v| v.as_str()).unwrap_or(st);
                        errors.push(format!("{dst}: {msg}"));
                    }
                    None => {
                        if let Some(err_s) = item.get("error").and_then(|v| v.as_str()) {
                            errors.push(format!("{dst}: {err_s}"));
                        } else {
                            ok_count += 1;
                        }
                    }
                }
            }
            if require_at_least_one_ok && !arr.is_empty() && ok_count == 0 && unmounted_count > 0 {
                errors.push(format!(
                    "No {label} destinations were mounted (0 snapshots written)"
                ));
            }
        }
    };

    if let Some(chron) = raw.get("chronicle") {
        inspect_dest_section(chron, "chronicle", true, &mut errors, &mut warnings);
    } else if raw.get("destinations").is_some() || raw.get("status").is_some() {
        inspect_dest_section(&raw, "chronicle", true, &mut errors, &mut warnings);
    }

    if let Some(replays) = raw.get("transcript_replays") {
        inspect_dest_section(
            replays,
            "transcript_replays",
            false,
            &mut errors,
            &mut warnings,
        );
    }

    if let Some(vault) = raw.get("offsite_vault") {
        let v_status = vault.get("status").and_then(|v| v.as_str());
        if v_status == Some("error") {
            let msg = vault
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("offsite vault sync failed");
            errors.push(format!("offsite_vault: {msg}"));
        }
        if vault.get("push_pending").and_then(|v| v.as_bool()) == Some(true) {
            let hint = vault
                .get("push_error")
                .or_else(|| vault.get("warning"))
                .or_else(|| vault.get("reason"))
                .and_then(|v| v.as_str())
                .unwrap_or("remote push pending");
            warnings.push(format!(
                "Offsite vault committed locally; push pending ({hint})"
            ));
        }
        if let Some(vw) = vault.get("warnings").and_then(|v| v.as_array()) {
            for w in vw.iter().filter_map(|x| x.as_str()) {
                let wt = w.trim();
                if !wt.is_empty() {
                    warnings.push(wt.to_string());
                }
            }
        }
    }

    let ok = errors.is_empty();
    let error = (!errors.is_empty()).then(|| errors.join("; "));
    let summary = if let Some(ref e) = error {
        format!("Backup failed: {e}")
    } else if !warnings.is_empty() {
        format!(
            "WAL-safe backup completed with {} warning(s)",
            warnings.len()
        )
    } else {
        "WAL-safe backup snapshot created".to_string()
    };

    Ok(BackupRunResult {
        ok,
        skipped: false,
        reason,
        warnings,
        error,
        summary,
        detail: trimmed.to_string(),
        raw,
    })
}

fn detect_binary_version(bin: &Path) -> Option<String> {
    let out = external_command(bin).arg("--version").output().ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout);
    s.split_whitespace().find_map(sanitize_semver_tag)
}

fn detect_kiroku_cli_version(data_dir: &Path) -> Option<String> {
    let bin = locate_kiroku_binary(data_dir)?;
    detect_binary_version(&bin)
}

fn percent_decode_utf8(raw: &str) -> Option<String> {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let hex_val = |b: u8| -> Option<u8> {
        match b {
            b'0'..=b'9' => Some(b - b'0'),
            b'a'..=b'f' => Some(b - b'a' + 10),
            b'A'..=b'F' => Some(b - b'A' + 10),
            _ => None,
        }
    };
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = bytes.get(i + 1).copied().and_then(hex_val)?;
            let lo = bytes.get(i + 2).copied().and_then(hex_val)?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn is_safe_release_asset_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && !name.contains("..")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('?')
        && !name.contains('#')
        && !name.chars().any(|c| c.is_control())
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
    if !is_safe_release_asset_name(asset_name) {
        return false;
    }
    let Some(decoded_asset) = percent_decode_utf8(asset_name) else {
        return false;
    };
    if !is_safe_release_asset_name(&decoded_asset) {
        return false;
    }
    let prefix = format!("https://github.com/{safe_repo}/releases/download/{tag}/");
    let Some(tail) = url.strip_prefix(&prefix) else {
        return false;
    };
    if tail.is_empty()
        || tail.contains('/')
        || tail.contains('\\')
        || tail.contains('?')
        || tail.contains('#')
        || tail.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return false;
    }
    let Some(decoded_tail) = percent_decode_utf8(tail) else {
        return false;
    };
    if !is_safe_release_asset_name(&decoded_tail) {
        return false;
    }
    tail == asset_name || decoded_tail == decoded_asset
}

fn is_trusted_final_asset_url(url: &str, safe_repo: &str, tag: &str) -> bool {
    let gh_prefix = format!("https://github.com/{safe_repo}/releases/download/{tag}/");
    url.starts_with(&gh_prefix)
        || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/")
}

fn open_pinned_github_release_stream(
    agent: &ureq::Agent,
    url: &str,
    user_agent: &str,
    safe_repo: &str,
    canonical_tag: &str,
) -> Result<ureq::Response> {
    let call_once = |target_url: &str| {
        agent
            .get(target_url)
            .set("User-Agent", user_agent)
            .set("Accept", "application/octet-stream")
            .call()
            .map_err(Box::new)
    };
    let resp = match call_once(url) {
        Ok(r) if matches!(r.status(), 301 | 302 | 303 | 307 | 308) => {
            let loc = r
                .header("Location")
                .ok_or_else(|| anyhow::anyhow!("redirect missing Location header for {url}"))?;
            if !is_trusted_final_asset_url(loc, safe_repo, canonical_tag) {
                anyhow::bail!("refusing release redirect to untrusted host: {loc}");
            }
            call_once(loc)
                .map_err(|e| anyhow::anyhow!("release download failed after CDN redirect: {e}"))?
        }
        Ok(r) => r,
        Err(e) => anyhow::bail!("release download request failed: {e}"),
    };
    if !(200..300).contains(&resp.status()) {
        anyhow::bail!(
            "unexpected HTTP status {} while downloading {url}",
            resp.status()
        );
    }
    Ok(resp)
}

fn find_expected_sha256(sums_text: &str, filename: &str) -> Result<String> {
    if !is_safe_release_asset_name(filename) {
        anyhow::bail!("invalid asset filename {filename:?}");
    }
    let target_decoded = percent_decode_utf8(filename).unwrap_or_else(|| filename.to_string());
    if !is_safe_release_asset_name(&target_decoded) {
        anyhow::bail!("invalid decoded asset filename {target_decoded:?}");
    }
    let mut found: Option<String> = None;
    for (idx, raw_line) in sums_text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some(ws_pos) = line.find(char::is_whitespace) else {
            anyhow::bail!("malformed SHA256SUMS line {}: missing filename", idx + 1);
        };
        let hash_raw = &line[..ws_pos];
        let rest = line[ws_pos..].trim_start();
        let clean_name = rest.strip_prefix('*').unwrap_or(rest).trim();
        let hash = hash_raw.to_ascii_lowercase();
        if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
            anyhow::bail!(
                "malformed SHA256SUMS line {}: invalid 64-hex SHA-256",
                idx + 1
            );
        }
        if !is_safe_release_asset_name(clean_name) {
            anyhow::bail!(
                "malformed SHA256SUMS line {}: unsafe filename {:?}",
                idx + 1,
                clean_name
            );
        }
        let entry_decoded =
            percent_decode_utf8(clean_name).unwrap_or_else(|| clean_name.to_string());
        if clean_name == filename || entry_decoded == target_decoded {
            if let Some(ref prev) = found
                && prev != &hash
            {
                anyhow::bail!("conflicting duplicate SHA256SUMS entries for {filename}");
            }
            found = Some(hash);
        }
    }
    found.ok_or_else(|| {
        anyhow::anyhow!("SHA256SUMS manifest does not contain an entry for {filename}")
    })
}

fn select_platform_installer_asset(assets: &[serde_json::Value]) -> Option<UpdateAssetInfo> {
    select_platform_installer_asset_for(assets, std::env::consts::OS, std::env::consts::ARCH)
}

fn select_platform_installer_asset_for(
    assets: &[serde_json::Value],
    target_os: &str,
    target_arch: &str,
) -> Option<UpdateAssetInfo> {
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

    let arch_hints: &[&str] = if target_arch == "aarch64" {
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
        let arch_match = arch_hints.iter().any(|h| lc.contains(h));
        if !arch_match {
            continue;
        }
        let score: Option<i32> = match target_os {
            "macos" => lc.ends_with(".dmg").then_some(100),
            "windows" => {
                // Score current-user NSIS `-setup.exe` ABOVE `.msi` so elevation-free user installs win.
                if lc.ends_with("-setup.exe") {
                    Some(110)
                } else if lc.ends_with(".msi") {
                    Some(95)
                } else if lc.ends_with(".exe") {
                    Some(80)
                } else {
                    None
                }
            }
            "linux" => {
                if lc.ends_with(".appimage") {
                    Some(100)
                } else if lc.ends_with(".deb") {
                    Some(88)
                } else if lc.ends_with(".rpm") {
                    Some(85)
                } else {
                    None
                }
            }
            _ => None,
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

fn validate_verified_github_url(url: &str) -> Result<()> {
    const PINNED_REPO_PREFIX: &str = "https://github.com/GBMilady/kiroku/";
    let has_bad_chars = |s: &str| -> bool {
        s.contains("..")
            || s.contains('\\')
            || s.chars().any(|c| {
                c.is_control()
                    || c.is_whitespace()
                    || matches!(c, '"' | '\'' | '<' | '>' | '|' | '&' | '^' | '`' | '$')
            })
    };
    let has_encoded_traversal_or_sep = |s: &str| -> bool {
        let lc = s.to_ascii_lowercase();
        lc.contains("%2e") || lc.contains("%2f") || lc.contains("%5c")
    };
    if !url.starts_with(PINNED_REPO_PREFIX)
        || url.len() > 2048
        || has_bad_chars(url)
        || has_encoded_traversal_or_sep(url)
    {
        anyhow::bail!("refusing to open URL outside {PINNED_REPO_PREFIX}");
    }
    let Some(decoded) = percent_decode_utf8(url) else {
        anyhow::bail!("refusing to open malformed percent-encoded URL");
    };
    if !decoded.starts_with(PINNED_REPO_PREFIX)
        || has_bad_chars(&decoded)
        || has_encoded_traversal_or_sep(&decoded)
        || decoded[PINNED_REPO_PREFIX.len()..]
            .split(['?', '#'])
            .next()
            .unwrap_or("")
            .split('/')
            .any(|seg| seg == "." || seg == "..")
    {
        anyhow::bail!("refusing to open URL outside {PINNED_REPO_PREFIX}");
    }
    Ok(())
}

pub fn open_verified_github_url(url: &str) -> Result<()> {
    validate_verified_github_url(url)?;
    #[cfg(target_os = "macos")]
    {
        external_host_command("open").arg(url).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        external_host_command("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        external_host_command("xdg-open").arg(url).spawn()?;
    }
    Ok(())
}

fn platform_install_instructions(path: &Path, launched: bool) -> String {
    let disp = simplify_windows_verbatim_path(path);
    let lc = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lc.ends_with(".dmg") {
        if launched {
            format!(
                "Mounted {} — drag Kiroku Chronicle to Applications, then relaunch.",
                disp.display()
            )
        } else {
            format!(
                "Saved {} — double-click the DMG, drag Kiroku Chronicle to Applications, and relaunch.",
                disp.display()
            )
        }
    } else if lc.ends_with("-setup.exe") || lc.ends_with(".exe") || lc.ends_with(".msi") {
        if launched {
            format!(
                "Launched {} — complete the Windows installer wizard and relaunch Kiroku Chronicle.",
                disp.display()
            )
        } else {
            format!(
                "Saved to {} — run the installer to complete the update.",
                disp.display()
            )
        }
    } else if lc.ends_with(".appimage") {
        if launched {
            format!(
                "Launched updated AppImage at {} — quit this older window and move the AppImage to your preferred folder if desired.",
                disp.display()
            )
        } else {
            format!(
                "Saved executable AppImage to {} — run it directly (`chmod +x` applied).",
                disp.display()
            )
        }
    } else if lc.ends_with(".deb") {
        if launched {
            format!(
                "Opened {} — finish installing in Software Center (or run `sudo apt install \"{}\"`), then relaunch.",
                disp.display(),
                disp.display()
            )
        } else {
            format!(
                "Saved to {} — install via `sudo apt install \"{}\"` and relaunch.",
                disp.display(),
                disp.display()
            )
        }
    } else if lc.ends_with(".rpm") {
        if launched {
            format!(
                "Opened {} — finish installing in Software Center (or run `sudo dnf install \"{}\"`), then relaunch.",
                disp.display(),
                disp.display()
            )
        } else {
            format!(
                "Saved to {} — install via `sudo dnf install \"{}\"` and relaunch.",
                disp.display(),
                disp.display()
            )
        }
    } else if launched {
        format!(
            "Opened {} — complete installation and relaunch Kiroku Chronicle.",
            disp.display()
        )
    } else {
        format!(
            "Saved to {} — open manually to complete installation.",
            disp.display()
        )
    }
}

fn launch_os_installer(path: &Path) -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        external_host_command("open").arg(path).spawn()?;
    }
    #[cfg(target_os = "windows")]
    {
        let clean = simplify_windows_verbatim_path(path);
        external_host_command("explorer.exe").arg(&clean).spawn()?;
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::fs::PermissionsExt;
        let is_appimage = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("appimage"));
        if is_appimage {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
            external_host_command(path).spawn()?;
        } else {
            external_host_command("xdg-open").arg(path).spawn()?;
        }
    }
    Ok(())
}

/// Long-running background live event bridge following dynamic `DesktopStore` repoints:
/// - On Unix, subscribes directly to the live daemon Unix socket (`daemon/subscribe`) for instant
///   push notifications on every chronicle write, watcher tick, or sleep cycle.
/// - On Windows (or when Unix socket is absent and loopback HTTP IPC is active), subscribes to
///   mutually HMAC-authenticated loopback SSE (`GET /mcp` with `Accept: text/event-stream`).
/// - When the daemon is offline, monitors `chronicle.db` / `-wal` and daemon availability.
pub fn run_live_event_loop_for_store<F>(
    store: DesktopStore,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    on_event: F,
) where
    F: FnMut(LiveEvent),
{
    run_live_event_loop_dynamic(move || (store.data_dir(), store.db_path()), stop, on_event);
}

pub fn run_live_event_loop<F>(
    data_dir: PathBuf,
    db_path: PathBuf,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    on_event: F,
) where
    F: FnMut(LiveEvent),
{
    run_live_event_loop_dynamic(move || (data_dir.clone(), db_path.clone()), stop, on_event);
}

fn read_sse_bounded_line<R: std::io::BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<String>> {
    use std::io::{BufRead, Read};
    let mut buf = Vec::new();
    let n = reader
        .by_ref()
        .take((max_bytes + 1) as u64)
        .read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "SSE frame exceeded maximum allowed size",
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

#[allow(clippy::too_many_arguments)]
fn try_run_http_sse_live_subscriber<P, F>(
    data_dir: &Path,
    db_path: &Path,
    wal_path: &Path,
    stop: &std::sync::atomic::AtomicBool,
    paths_fn: &P,
    last_online: &mut Option<bool>,
    last_fs_sig: &mut ((u64, u64), (u64, u64)),
    file_sig: &dyn Fn(&Path) -> (u64, u64),
    on_event: &mut F,
) -> bool
where
    P: Fn() -> (PathBuf, PathBuf),
    F: FnMut(LiveEvent),
{
    use std::io::{BufReader, Write};
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    let Some((sock_addr, token)) = resolve_local_http_ipc_endpoint(data_dir) else {
        return false;
    };
    // Mutual HMAC preflight via `daemon/status` guarantees the listener holds our token (no port-squatter).
    let status_req = serde_json::json!({"jsonrpc":"2.0","id":0,"method":"daemon/status"});
    let Some(Ok(status_val)) = try_http_daemon_rpc(data_dir, "daemon/status", &status_req) else {
        return false;
    };
    let pid = status_val
        .get("pid")
        .and_then(|v| v.as_u64())
        .map(|p| p.to_string());
    let init_rev = status_val.get("rev").and_then(|v| v.as_u64()).unwrap_or(0);

    let Ok(mut stream) = std::net::TcpStream::connect_timeout(&sock_addr, Duration::from_secs(2))
    else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let (auth_hdr, _) = build_http_hmac_auth_header(&token, "GET", "/mcp", "default", b"");
    let raw_req = format!(
        "GET /mcp HTTP/1.1\r\nHost: {sock_addr}\r\nAccept: text/event-stream\r\nAuthorization: {auth_hdr}\r\nX-Kiroku-Agent-Id: default\r\nMCP-Protocol-Version: 2025-03-26\r\nConnection: close\r\n\r\n"
    );
    if stream.write_all(raw_req.as_bytes()).is_err() || stream.flush().is_err() {
        return false;
    }

    let mut reader = BufReader::new(stream);
    let Ok(Some(status_line)) = read_sse_bounded_line(&mut reader, 8 * 1024) else {
        return false;
    };
    if !status_line.starts_with("HTTP/1.1 200") && !status_line.starts_with("HTTP/1.0 200") {
        return false;
    }
    let mut header_count = 0usize;
    loop {
        match read_sse_bounded_line(&mut reader, 8 * 1024) {
            Ok(Some(hline)) => {
                if hline.trim().is_empty() {
                    break;
                }
                header_count += 1;
                if header_count > 64 {
                    return false;
                }
            }
            _ => return false,
        }
    }

    if *last_online != Some(true) {
        *last_online = Some(true);
        on_event(LiveEvent {
            kind: "daemon_status".to_string(),
            rev: init_rev,
            source: "daemon_http_sse".to_string(),
            daemon_online: true,
            daemon_pid: pid.clone(),
        });
    }

    while !stop.load(Ordering::SeqCst) {
        if paths_fn().0 != data_dir {
            break;
        }
        match read_sse_bounded_line(&mut reader, 64 * 1024) {
            Ok(None) => break,
            Ok(Some(line)) => {
                let trimmed = line.trim();
                if let Some(data_str) = trimmed.strip_prefix("data:")
                    && let Ok(ev) = serde_json::from_str::<serde_json::Value>(data_str.trim())
                    && ev.get("event").and_then(|v| v.as_str()) == Some("chronicle_changed")
                {
                    let ev_rev = ev.get("rev").and_then(|v| v.as_u64()).unwrap_or(init_rev);
                    let ev_pid = ev
                        .get("pid")
                        .and_then(|v| v.as_u64())
                        .map(|p| p.to_string())
                        .or_else(|| pid.clone());
                    *last_fs_sig = (file_sig(db_path), file_sig(wal_path));
                    on_event(LiveEvent {
                        kind: "chronicle_changed".to_string(),
                        rev: ev_rev,
                        source: "daemon_http_sse".to_string(),
                        daemon_online: true,
                        daemon_pid: ev_pid,
                    });
                }
            }
            Err(e)
                if matches!(
                    e.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if !probe_daemon_live(data_dir).0 {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    true
}

fn run_live_event_loop_dynamic<P, F>(
    paths_fn: P,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    mut on_event: F,
) where
    P: Fn() -> (PathBuf, PathBuf),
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

    let (mut cur_data_dir, mut cur_db_path) = paths_fn();
    let mut wal_path = PathBuf::from(format!("{}-wal", cur_db_path.display()));
    let mut last_fs_sig = (file_sig(&cur_db_path), file_sig(&wal_path));
    let mut last_online: Option<bool> = None;
    let mut local_rev: u64 = 0;

    while !stop.load(Ordering::SeqCst) {
        let (next_dir, next_db) = paths_fn();
        if next_dir != cur_data_dir || next_db != cur_db_path {
            cur_data_dir = next_dir;
            cur_db_path = next_db;
            wal_path = PathBuf::from(format!("{}-wal", cur_db_path.display()));
            last_fs_sig = (file_sig(&cur_db_path), file_sig(&wal_path));
            last_online = None;
            local_rev = local_rev.saturating_add(1);
        }

        #[cfg(unix)]
        {
            use std::io::{BufReader, Write};

            let mut connected = false;
            for sock in daemon_socket_candidates(&cur_data_dir) {
                if !sock.exists() {
                    continue;
                }
                if let Ok(mut stream) = connect_verified_unix_socket(&sock) {
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
                    let req = r#"{"default_agent_id":"default","thread_id":null,"request":{"jsonrpc":"2.0","id":0,"method":"daemon/subscribe"}}"#;
                    if stream.write_all(req.as_bytes()).is_ok()
                        && stream.write_all(b"\n").is_ok()
                        && stream.flush().is_ok()
                    {
                        let mut reader = BufReader::new(stream);
                        if let Ok(Some(line)) = read_bounded_line(&mut reader, 64 * 1024)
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
                                if paths_fn().0 != cur_data_dir {
                                    break;
                                }
                                match read_bounded_line(&mut reader, 64 * 1024) {
                                    Ok(None) => break,
                                    Ok(Some(line)) => {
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
                                            last_fs_sig =
                                                (file_sig(&cur_db_path), file_sig(&wal_path));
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
                                        if !probe_daemon_live(&cur_data_dir).0 {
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
                std::thread::sleep(Duration::from_millis(600));
                continue;
            }
        }

        // Windows (or Unix HTTP-only mode): try authenticated loopback HTTP SSE live subscriber!
        if try_run_http_sse_live_subscriber(
            &cur_data_dir,
            &cur_db_path,
            &wal_path,
            &stop,
            &paths_fn,
            &mut last_online,
            &mut last_fs_sig,
            &file_sig,
            &mut on_event,
        ) {
            std::thread::sleep(Duration::from_millis(600));
            continue;
        }

        // Daemon offline or legacy daemon without SSE: emit status transitions + file-level changes.
        let (online, pid) = probe_daemon_live(&cur_data_dir);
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
        let cur_sig = (file_sig(&cur_db_path), file_sig(&wal_path));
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
            if stop.load(Ordering::SeqCst) || paths_fn().0 != cur_data_dir {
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

fn read_confined_backfill_prompt(data_dir: &Path, candidate: &Path) -> Option<String> {
    let meta = candidate.symlink_metadata().ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return None;
    }
    let canon_extracted = std::fs::canonicalize(data_dir.join("extracted")).ok()?;
    let canon_prompt = std::fs::canonicalize(candidate).ok()?;
    if !canon_prompt.starts_with(&canon_extracted) {
        return None;
    }
    std::fs::read_to_string(&canon_prompt).ok()
}

fn load_existing_backfill_prompts(data_dir: &Path) -> Vec<BackfillPromptItem> {
    let prompts_dir = data_dir.join("extracted").join("backfill_prompts");
    let lineages_dir = data_dir.join("extracted").join("lineages");
    let legacy_digests_dir = data_dir.join("extracted").join("backfill_digests");
    if prompts_dir
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Vec::new();
    }
    let Ok(entries) = std::fs::read_dir(&prompts_dir) else {
        return Vec::new();
    };
    let mut out: Vec<BackfillPromptItem> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?;
            let lineage = name.strip_suffix("_backfill.md")?.to_string();
            let prompt_text = read_confined_backfill_prompt(data_dir, &p)?;
            let primary_digest = lineages_dir.join(format!("{lineage}_history.md"));
            let legacy_digest = legacy_digests_dir.join(format!("{lineage}_digest.md"));
            let digest_path = if primary_digest.is_file() {
                Some(primary_digest.to_string_lossy().into_owned())
            } else if legacy_digest.is_file() {
                Some(legacy_digest.to_string_lossy().into_owned())
            } else {
                None
            };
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
    let home = user_home_dir();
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

fn reject_symlink(path: &Path) -> Result<()> {
    if path
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        anyhow::bail!("refusing to operate on symlink: {}", path.display());
    }
    Ok(())
}

fn write_safe_backup(target: &Path, bak_ext: &str) -> Result<Option<PathBuf>> {
    let meta = match target.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("failed to stat {}", target.display())),
    };
    if meta.file_type().is_symlink() {
        anyhow::bail!("refusing to back up symlink: {}", target.display());
    }
    if !meta.is_file() {
        return Ok(None);
    }
    let bak = target.with_extension(bak_ext);
    reject_symlink(&bak)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut f = opts
        .open(target)
        .with_context(|| format!("failed to open {} for backup", target.display()))?;
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut f, &mut bytes)
        .with_context(|| format!("failed to read {} for backup", target.display()))?;
    write_private_atomic(&bak, &bytes)?;
    Ok(Some(bak))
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
        opts.custom_flags(libc::O_NOFOLLOW);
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
        let out = external_host_command(bin)
            .args(["status", "--json"])
            .output();
        if let Ok(o) = out {
            if o.status.success() {
                if let Some(st) = parse_tailscale_status_json(&String::from_utf8_lossy(&o.stdout)) {
                    return st;
                }
            } else {
                let ip_out = external_host_command(bin).args(["ip", "-4"]).output();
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
    if let Ok(o) = external_host_command("ifconfig").output()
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

fn ephemeral_clipboard_slot() -> &'static std::sync::Mutex<Option<String>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Option<String>>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(None))
}

fn record_ephemeral_clipboard_secret(secret: Option<String>) {
    if let Ok(mut guard) = ephemeral_clipboard_slot().lock() {
        *guard = secret;
    }
}

pub fn clear_ephemeral_clipboard_on_exit() {
    let pending = ephemeral_clipboard_slot()
        .lock()
        .ok()
        .and_then(|mut guard| guard.take());
    if let Some(secret) = pending {
        clear_os_clipboard_if_matches(&secret);
    }
}

fn copy_secret_to_os_clipboard(secret: &str) -> Result<()> {
    use std::io::Write;
    use std::process::Stdio;

    // On macOS, mark the pasteboard item concealed/transient (`org.nspasteboard.ConcealedType`)
    // via JXA reading from stdin (zero argv/env exposure) so clipboard managers ignore it,
    // falling back cleanly to `pbcopy` if `osascript` is unavailable.
    #[cfg(target_os = "macos")]
    {
        if !secret.is_empty() {
            const JXA_CONCEALED: &str = r#"ObjC.import('AppKit');
ObjC.import('Foundation');
const data = $.NSFileHandle.fileHandleWithStandardInput.readDataToEndOfFile;
const str = $.NSString.alloc.initWithDataEncoding(data, $.NSUTF8StringEncoding);
const pb = $.NSPasteboard.generalPasteboard;
pb.clearContents;
const item = $.NSPasteboardItem.alloc.init;
item.setStringForType(str, $('public.utf8-plain-text'));
item.setStringForType($(''), $('org.nspasteboard.ConcealedType'));
item.setStringForType($(''), $('org.nspasteboard.TransientType'));
item.setStringForType($(''), $('org.nspasteboard.AutoGeneratedType'));
pb.writeObjects($.NSArray.arrayWithObject(item));"#;
            if let Ok(mut child) = external_host_command("/usr/bin/osascript")
                .args(["-l", "JavaScript", "-e", JXA_CONCEALED])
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
        let attempts: &[(&str, &[&str])] = &[("pbcopy", &[])];
        for (bin, args) in attempts {
            if let Ok(mut child) = external_host_command(bin)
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
    }

    #[cfg(target_os = "windows")]
    {
        if let Ok(mut child) = external_host_command("clip")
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

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY")
            .filter(|v| !v.is_empty())
            .is_some();
        let wayland_attempts: &[(&str, &[&str])] = &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ];
        let x11_attempts: &[(&str, &[&str])] = &[
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
            ("wl-copy", &[]),
        ];
        let attempts = if on_wayland {
            wayland_attempts
        } else {
            x11_attempts
        };
        for (bin, args) in attempts {
            if let Ok(mut child) = external_host_command(bin)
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
    }

    anyhow::bail!("Could not access system clipboard utility")
}

fn clear_os_clipboard_if_matches(expected: &str) {
    #[cfg(target_os = "macos")]
    let current = external_host_command("pbpaste")
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string());

    #[cfg(all(unix, not(target_os = "macos")))]
    let current = {
        let on_wayland = std::env::var_os("WAYLAND_DISPLAY")
            .filter(|v| !v.is_empty())
            .is_some();
        let probes: &[(&str, &[&str])] = if on_wayland {
            &[
                ("wl-paste", &["-n"]),
                ("xclip", &["-o", "-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--output"]),
            ]
        } else {
            &[
                ("xclip", &["-o", "-selection", "clipboard"]),
                ("xsel", &["--clipboard", "--output"]),
                ("wl-paste", &["-n"]),
            ]
        };
        probes
            .iter()
            .find_map(|(bin, args)| {
                external_host_command(bin)
                    .args(*args)
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
            })
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
    };

    #[cfg(target_os = "windows")]
    let current: Option<String> = external_host_command("powershell")
        .args(["-NoProfile", "-Command", "Get-Clipboard -Raw"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .trim_end_matches(['\r', '\n'])
                .to_string()
        });

    if current.as_deref() == Some(expected) {
        #[cfg(all(unix, not(target_os = "macos")))]
        let cleared = {
            let wl_ok = std::env::var_os("WAYLAND_DISPLAY")
                .filter(|v| !v.is_empty())
                .is_some()
                && external_host_command("wl-copy")
                    .arg("--clear")
                    .status()
                    .is_ok_and(|s| s.success());
            wl_ok
                || external_host_command("xsel")
                    .args(["--clipboard", "--clear"])
                    .status()
                    .is_ok_and(|s| s.success())
        };
        #[cfg(not(all(unix, not(target_os = "macos"))))]
        let cleared = false;
        if !cleared {
            let _ = copy_secret_to_os_clipboard("");
        }
        record_ephemeral_clipboard_secret(None);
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
    reject_symlink(resolved_key)?;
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

fn read_file_nofollow_string(path: &Path) -> Result<String> {
    use std::io::Read;
    reject_symlink(path)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let f = opts
        .open(path)
        .with_context(|| format!("failed to open {}", path.display()))?;
    if !f.metadata()?.is_file() {
        anyhow::bail!("{} is not a regular file", path.display());
    }
    let mut buf = Vec::new();
    f.take(64 * 1024 + 1).read_to_end(&mut buf)?;
    if buf.len() > 64 * 1024 {
        anyhow::bail!("file {} exceeds 64 KiB safety limit", path.display());
    }
    String::from_utf8(buf).with_context(|| format!("{} is not valid UTF-8", path.display()))
}

fn ensure_safe_hmac_parent_dir(parent: &Path, data_dir: &Path) -> Result<()> {
    let existed = parent.symlink_metadata().is_ok();
    if existed {
        reject_symlink(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let meta = std::fs::metadata(parent)
                .with_context(|| format!("failed to stat {}", parent.display()))?;
            if !meta.is_dir() {
                anyhow::bail!("HMAC key parent {} is not a directory", parent.display());
            }
            if (meta.mode() & 0o002) != 0 {
                anyhow::bail!(
                    "Refusing to place HMAC key inside world-writable directory ({})",
                    parent.display()
                );
            }
            let my_uid = unsafe { libc::geteuid() };
            if meta.uid() != my_uid {
                anyhow::bail!(
                    "Refusing to place HMAC key inside directory owned by uid {} ({})",
                    meta.uid(),
                    parent.display()
                );
            }
        }
    } else {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create key directory {}", parent.display()))?;
    }

    // NEVER chmod a pre-existing directory outside `<data_dir>` or `~/.config/kiroku`
    // (protects `~`, `~/.config`, etc. from unexpected permission mutations).
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let canon_parent = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        let in_data_dir = std::fs::canonicalize(data_dir)
            .ok()
            .is_some_and(|cd| canon_parent.starts_with(&cd));
        let in_kiroku_cfg_dir = os_kiroku_config_dir()
            .map(|kd| std::fs::canonicalize(&kd).unwrap_or(kd))
            .is_some_and(|kd| canon_parent.starts_with(&kd));
        if !existed || in_data_dir || in_kiroku_cfg_dir {
            let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = data_dir;
    }
    Ok(())
}

fn write_new_restricted_key_file(path: &Path, content: &[u8]) -> Result<()> {
    use std::io::Write;
    reject_symlink(path)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
        opts.custom_flags(libc::O_NOFOLLOW);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("failed to create key file {}", path.display()))?;
    f.write_all(content)
        .with_context(|| format!("failed to write key file {}", path.display()))?;
    f.sync_all()
        .with_context(|| format!("failed to fsync key file {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
    }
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

fn validate_http_bind(raw: &str) -> Result<()> {
    let s = raw.trim();
    if s.is_empty() {
        anyhow::bail!("[http].bind cannot be empty");
    }
    let (host, port_str, is_bracketed) = if let Some(rest) = s.strip_prefix('[') {
        let (h, p) = rest.split_once("]:").ok_or_else(|| {
            anyhow::anyhow!("[http].bind must be formatted as host:port (e.g. [::1]:47717)")
        })?;
        (h, p, true)
    } else {
        let (h, p) = s.rsplit_once(':').ok_or_else(|| {
            anyhow::anyhow!("[http].bind must be formatted as host:port (e.g. 127.0.0.1:47717)")
        })?;
        if h.contains(':') {
            anyhow::bail!("[http].bind IPv6 hosts must be bracketed (e.g. [::1]:47717)");
        }
        (h, p, false)
    };
    let port: u16 = port_str
        .parse()
        .map_err(|_| anyhow::anyhow!("[http].bind port must be in 1..=65535"))?;
    if port == 0 {
        anyhow::bail!("[http].bind port must be in 1..=65535");
    }
    let host_allowed = if is_bracketed {
        host.parse::<std::net::Ipv6Addr>()
            .is_ok_and(|v6| v6.is_loopback())
    } else if host.eq_ignore_ascii_case("localhost") {
        true
    } else if let Ok(v4) = host.parse::<std::net::Ipv4Addr>() {
        let o = v4.octets();
        v4.is_loopback() || (o[0] == 100 && (64..=127).contains(&o[1]))
    } else {
        false
    };
    if !host_allowed {
        anyhow::bail!(
            "[http].bind host '{host}' is not allowed; must be loopback (127.0.0.1, ::1, localhost) or Tailscale CGNAT IPv4 (100.64.0.0/10)"
        );
    }
    Ok(())
}

fn validate_http_token_file(raw: &str, data_dir: &Path) -> Result<()> {
    if Path::new(raw)
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        anyhow::bail!("[http].token_file cannot contain parent traversal (`..`)");
    }
    let home = user_home_dir();
    let expanded = expand_tilde_path(raw, home.as_deref());
    let candidate = if expanded.is_absolute() {
        expanded
    } else {
        data_dir.join(expanded)
    };
    if candidate
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        anyhow::bail!("[http].token_file cannot contain parent traversal (`..`)");
    }
    reject_symlink(&candidate)?;
    let canon_data = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let resolved = resolve_lexical_canonical(&candidate)?;
    if resolved == canon_data || !resolved.starts_with(&canon_data) {
        anyhow::bail!(
            "[http].token_file must resolve strictly inside data_dir ({})",
            canon_data.display()
        );
    }
    // Reject symlinks on any existing intermediate path component inside data_dir.
    if let Ok(rel) = candidate.strip_prefix(data_dir) {
        let mut cur = data_dir.to_path_buf();
        for comp in rel.components() {
            cur.push(comp);
            reject_symlink(&cur)?;
        }
    }
    Ok(())
}

fn apply_validated_config_change(
    doc: &mut toml_edit::DocumentMut,
    ch: &ConfigChange,
    data_dir: &Path,
    cfg_snap: Option<&RedactedConfigSnapshot>,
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
                    "sleep",
                    "sandbox_dir" | "pass2_timeout_secs" | "pass2_timeout_mode"
                )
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
        ("embedder", "idle_unload_secs") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=86400).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 86400");
            }
            toml_edit::value(n)
        }
        ("embedder", "http_url") => {
            let s = json_as_str(val, &field)?.trim();
            if s.is_empty() {
                if let Some(tbl) = doc.get_mut(sec).and_then(|v| v.as_table_mut()) {
                    tbl.remove(key);
                }
                return Ok(());
            }
            validate_embedder_http_url(s)?;
            toml_edit::value(s)
        }
        ("embedder", "model" | "query_prefix" | "doc_prefix" | "model_sha256" | "ort_sha256") => {
            toml_edit::value(json_as_str(val, &field)?)
        }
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
        ("sleep", "enabled" | "shared_workspace") => toml_edit::value(json_as_bool(val, &field)?),
        ("sleep", "sandbox_dir") => {
            let s = json_as_str(val, &field)?.trim();
            if s.is_empty() {
                if let Some(tbl) = doc.get_mut(sec).and_then(|v| v.as_table_mut()) {
                    tbl.remove(key);
                }
                return Ok(());
            }
            if s.chars().any(|c| c.is_control())
                || Path::new(s)
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                || s.split(['/', '\\']).any(|seg| seg == "..")
            {
                anyhow::bail!("[sleep].sandbox_dir cannot contain parent traversal (`..`)");
            }
            toml_edit::value(s)
        }
        ("sleep", "interval_hours") => {
            let n = json_as_i64(val, &field)?;
            if !(1..=720).contains(&n) {
                anyhow::bail!("{field} must be between 1 and 720");
            }
            toml_edit::value(n)
        }
        ("sleep", "idle_mins") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=1440).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 1440");
            }
            toml_edit::value(n)
        }
        ("sleep", "timeout_secs" | "pass2_timeout_secs") => {
            let n = json_as_i64(val, &field)?;
            if !(30..=86_400).contains(&n) {
                anyhow::bail!("{field} must be between 30 and 86400");
            }
            toml_edit::value(n)
        }
        ("sleep", "timeout_mode" | "pass2_timeout_mode") => {
            let s = json_as_str(val, &field)?.trim().to_ascii_lowercase();
            if !matches!(s.as_str(), "soft" | "hard") {
                anyhow::bail!("{field} must be one of soft, hard");
            }
            toml_edit::value(s)
        }
        ("sleep", "soft_grace_secs" | "startup_stall_secs") => {
            let n = json_as_i64(val, &field)?;
            if !(0..=7200).contains(&n) {
                anyhow::bail!("{field} must be between 0 and 7200");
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
        ("backup", "vault_dir") => {
            let s = json_as_str(val, &field)?.trim();
            if s.is_empty() {
                if let Some(tbl) = doc.get_mut(sec).and_then(|v| v.as_table_mut()) {
                    tbl.remove(key);
                }
                return Ok(());
            }
            validate_backup_vault_dir(s, data_dir)?;
            toml_edit::value(s)
        }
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
        ("integrity", "key_file") => {
            let s = json_as_str(val, &field)?.trim();
            if !s.is_empty() {
                if Path::new(s)
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    anyhow::bail!("[integrity].key_file cannot contain parent traversal (`..`)");
                }
                let home = user_home_dir();
                let expanded = expand_tilde_path(s, home.as_deref());
                if expanded
                    .components()
                    .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    anyhow::bail!("[integrity].key_file cannot contain parent traversal (`..`)");
                }
                if !expanded.is_absolute() {
                    anyhow::bail!(
                        "[integrity].key_file must be an absolute path (e.g. ~/.config/kiroku/hmac.key)"
                    );
                }
                reject_symlink(&expanded)?;
                let resolved = resolve_lexical_canonical(&expanded)?;
                let mut effective_cfg = cfg_snap
                    .ok_or_else(|| {
                        anyhow::anyhow!(
                            "missing config snapshot for [integrity].key_file validation"
                        )
                    })?
                    .clone();
                if let Some(backup_tbl) = doc.get("backup").and_then(|v| v.as_table()) {
                    if let Some(arr) = backup_tbl.get("dest").and_then(|v| v.as_array()) {
                        for item in arr.iter().filter_map(|x| x.as_str()) {
                            let st = item.to_string();
                            if !effective_cfg.backup_dests_configured.contains(&st) {
                                effective_cfg.backup_dests_configured.push(st);
                            }
                        }
                    }
                    if let Some(arr) = backup_tbl.get("transcript_dest").and_then(|v| v.as_array())
                    {
                        for item in arr.iter().filter_map(|x| x.as_str()) {
                            let st = item.to_string();
                            if !effective_cfg.backup_transcript_dests.contains(&st) {
                                effective_cfg.backup_transcript_dests.push(st);
                            }
                        }
                    }
                    if let Some(v) = backup_tbl.get("vault_dir").and_then(|v| v.as_str())
                        && !v.trim().is_empty()
                    {
                        effective_cfg.backup_vault_dir = Some(v.to_string());
                    }
                }
                validate_safe_hmac_key_path(&resolved, data_dir, &effective_cfg, home.as_deref())?;
            }
            toml_edit::value(s)
        }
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
        ("http", "bind") => {
            let s = json_as_str(val, &field)?.trim();
            validate_http_bind(s)?;
            toml_edit::value(s)
        }
        ("http", "token_file") => {
            let s = json_as_str(val, &field)?.trim();
            if !s.is_empty() {
                validate_http_token_file(s, data_dir)?;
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
            if !matches!(s.as_str(), "non_user_group" | "projects_only" | "off") {
                anyhow::bail!("{field} must be one of non_user_group, projects_only, off");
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
        if let Some(ts) = sa.timeout_secs {
            if !(30..=86_400).contains(&ts) {
                anyhow::bail!("timeout_secs for sleep agent {aid} must be between 30 and 86400");
            }
            tbl["timeout_secs"] = toml_edit::value(ts);
        }
        if let Some(tm) = sa
            .timeout_mode
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        {
            if !matches!(tm.as_str(), "soft" | "hard") {
                anyhow::bail!("invalid timeout_mode {tm:?} for sleep agent {aid}");
            }
            tbl["timeout_mode"] = toml_edit::value(tm);
        }
        if let Some(p2s) = sa.pass2_timeout_secs {
            if !(30..=86_400).contains(&p2s) {
                anyhow::bail!(
                    "pass2_timeout_secs for sleep agent {aid} must be between 30 and 86400"
                );
            }
            tbl["pass2_timeout_secs"] = toml_edit::value(p2s);
        }
        if let Some(p2m) = sa
            .pass2_timeout_mode
            .as_deref()
            .map(|s| s.trim().to_ascii_lowercase())
            .filter(|s| !s.is_empty())
        {
            if !matches!(p2m.as_str(), "soft" | "hard") {
                anyhow::bail!("invalid pass2_timeout_mode {p2m:?} for sleep agent {aid}");
            }
            tbl["pass2_timeout_mode"] = toml_edit::value(p2m);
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

fn daemon_lock_is_held(data_dir: &Path) -> bool {
    let lock_path = data_dir.join(".daemon.lock");
    if !lock_path.exists() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let Ok(file) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
        else {
            return false;
        };
        // SAFETY: Valid file descriptor owned by `file`. Non-blocking probe only.
        let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
        if rc == 0 {
            unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_UN) };
            return false;
        }
        let err = std::io::Error::last_os_error().raw_os_error();
        err == Some(libc::EWOULDBLOCK) || err == Some(libc::EAGAIN)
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

fn stop_running_daemon(data_dir: &Path) -> bool {
    use std::time::Duration;

    #[cfg(unix)]
    {
        use std::io::Write as _;
        let req = r#"{"default_agent_id":"default","thread_id":null,"request":{"jsonrpc":"2.0","id":0,"method":"daemon/shutdown"}}"#;
        for sock in daemon_socket_candidates(data_dir) {
            if !sock.exists() {
                continue;
            }
            if let Ok(mut stream) = connect_verified_unix_socket(&sock) {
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
    // Wait until BOTH the socket stops answering AND `.daemon.lock` is fully released
    // (the daemon closes its listener before draining active handlers, embeds, and WAL checkpoint).
    let mut stopped = false;
    for _ in 0..160 {
        if !probe_daemon_live(data_dir).0 && !daemon_lock_is_held(data_dir) {
            stopped = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    #[cfg(not(unix))]
    let _ = std::fs::remove_file(data_dir.join(".daemon.stop"));
    stopped
}

fn read_log_tail(path: &Path, max_chars: usize) -> Option<String> {
    let bytes = std::fs::read(path).ok()?;
    let raw = String::from_utf8_lossy(&bytes);
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let char_count = trimmed.chars().count();
    if char_count <= max_chars {
        Some(trimmed.to_string())
    } else {
        let skip = char_count - max_chars;
        let start_byte = trimmed
            .char_indices()
            .nth(skip)
            .map(|(idx, _)| idx)
            .unwrap_or(0);
        Some(trimmed[start_byte..].trim_start().to_string())
    }
}

fn spawn_detached_daemon(data_dir: &Path) -> (bool, Option<String>, Option<String>) {
    let Some(bin) = locate_kiroku_binary(data_dir) else {
        return (
            false,
            None,
            Some("kiroku server binary was not found to start the daemon.".to_string()),
        );
    };
    spawn_detached_daemon_with_bin(data_dir, &bin)
}

fn validate_embedder_http_url(raw: &str) -> Result<()> {
    let s = raw.trim();
    if s.is_empty() || s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        anyhow::bail!("[embedder].http_url must be a valid https:// or loopback http:// URL");
    }
    let lc = s.to_ascii_lowercase();
    let (is_https, after_scheme) = if lc.starts_with("https://") {
        (true, &s[8..])
    } else if lc.starts_with("http://") {
        (false, &s[7..])
    } else {
        anyhow::bail!(
            "[embedder].http_url must start with https:// or loopback http:// (got {s:?})"
        );
    };
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority_raw = &after_scheme[..authority_end];
    let host_port = match authority_raw.rfind('@') {
        Some(idx) => &authority_raw[idx + 1..],
        None => authority_raw,
    };
    if host_port.is_empty() {
        anyhow::bail!("[embedder].http_url is missing a host");
    }
    let (host, port_opt, is_bracketed_v6) = if let Some(rest) = host_port.strip_prefix('[') {
        let (h, tail) = rest
            .split_once(']')
            .ok_or_else(|| anyhow::anyhow!("[embedder].http_url has unclosed IPv6 bracket"))?;
        let p = if tail.is_empty() {
            None
        } else if let Some(ps) = tail.strip_prefix(':') {
            Some(
                ps.parse::<u16>()
                    .map_err(|_| anyhow::anyhow!("[embedder].http_url has invalid port"))?,
            )
        } else {
            anyhow::bail!("[embedder].http_url has malformed authority");
        };
        (h, p, true)
    } else if let Some((h, ps)) = host_port.rsplit_once(':') {
        if h.contains(':') {
            anyhow::bail!(
                "[embedder].http_url IPv6 literals must be bracketed (e.g. http://[::1]:18440/v1/embeddings)"
            );
        }
        let p = ps
            .parse::<u16>()
            .map_err(|_| anyhow::anyhow!("[embedder].http_url has invalid port"))?;
        (h, Some(p), false)
    } else {
        (host_port, None, false)
    };
    if host.is_empty() || port_opt == Some(0) {
        anyhow::bail!("[embedder].http_url has invalid host or port 0");
    }

    let host_lc = host.to_ascii_lowercase();
    let trimmed_host_lc = host_lc.trim_end_matches('.');
    if matches!(
        trimmed_host_lc,
        "metadata.google.internal" | "metadata" | "instance-data" | "100.100.100.200"
    ) {
        anyhow::bail!("[embedder].http_url refuses cloud metadata host '{host}'");
    }

    let is_forbidden_v4 = |v4: std::net::Ipv4Addr| -> bool {
        let o = v4.octets();
        v4.is_unspecified()
            || v4.is_link_local()
            || v4.is_broadcast()
            || o[0] == 0
            || (o[0] == 100 && o[1] == 100 && o[2] == 100 && o[3] == 200)
    };

    let mut is_loopback = false;
    if is_bracketed_v6 {
        let v6 = host
            .parse::<std::net::Ipv6Addr>()
            .map_err(|_| anyhow::anyhow!("[embedder].http_url has invalid IPv6 address"))?;
        let seg0 = v6.segments()[0];
        let is_v6_link_local = (seg0 & 0xffc0) == 0xfe80;
        let is_aws_imds_v6 = v6.segments() == [0xfd00, 0x0ec2, 0, 0, 0, 0, 0, 0x0254];
        if v6.is_unspecified()
            || is_v6_link_local
            || is_aws_imds_v6
            || v6.to_ipv4_mapped().is_some_and(is_forbidden_v4)
        {
            anyhow::bail!(
                "[embedder].http_url refuses link-local, unspecified, or metadata IPv6 address '{host}'"
            );
        }
        is_loopback = v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback());
    } else if let Ok(v4) = host.parse::<std::net::Ipv4Addr>() {
        if is_forbidden_v4(v4) {
            anyhow::bail!(
                "[embedder].http_url refuses link-local (169.254.0.0/16), unspecified, or metadata IPv4 address '{host}'"
            );
        }
        is_loopback = v4.is_loopback();
    } else if trimmed_host_lc == "localhost" {
        is_loopback = true;
    }

    if !is_https && !is_loopback {
        anyhow::bail!(
            "[embedder].http_url using cleartext http:// must target loopback (127.0.0.1, [::1], or localhost); use https:// for remote endpoints"
        );
    }
    Ok(())
}

fn validate_backup_vault_dir(raw: &str, data_dir: &Path) -> Result<()> {
    let s = raw.trim();
    if s.chars().any(|c| c.is_control())
        || Path::new(s)
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        || s.split(['/', '\\']).any(|seg| seg == "..")
    {
        anyhow::bail!("[backup].vault_dir cannot contain parent traversal (`..`)");
    }
    let home = user_home_dir();
    let expanded = expand_tilde_path(s, home.as_deref());
    let candidate = if expanded.is_absolute() {
        expanded
    } else {
        data_dir.join(expanded)
    };
    if candidate
        .components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        anyhow::bail!("[backup].vault_dir cannot contain parent traversal (`..`)");
    }
    let canon_data = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf());
    let resolved = resolve_lexical_canonical(&candidate)?;
    if resolved == canon_data || resolved.starts_with(&canon_data) {
        anyhow::bail!(
            "[backup].vault_dir cannot reside inside data_dir ({})",
            canon_data.display()
        );
    }
    Ok(())
}

fn spawn_detached_daemon_with_bin(
    data_dir: &Path,
    bin: &Path,
) -> (bool, Option<String>, Option<String>) {
    use std::time::Duration;

    // Guard against a just-exiting daemon still releasing `.daemon.lock` after closing its socket.
    for _ in 0..60 {
        if !daemon_lock_is_held(data_dir) {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let logs_dir = data_dir.join("logs");
    let _ = std::fs::create_dir_all(&logs_dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&logs_dir, std::fs::Permissions::from_mode(0o700));
    }
    let startup_log_path = logs_dir.join("daemon-startup.log");
    let stderr_stdio = {
        let mut opts = std::fs::OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&startup_log_path) {
            Ok(f) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = f.set_permissions(std::fs::Permissions::from_mode(0o600));
                }
                std::process::Stdio::from(f)
            }
            Err(_) => std::process::Stdio::null(),
        }
    };

    let mut cmd = external_command(bin);
    cmd.arg("--data-dir")
        .arg(data_dir)
        .arg("daemon")
        // Clear inherited env overrides so the daemon reads the latest config.toml.
        .env_remove("KIROKU_EMBEDDER")
        .env_remove("KIROKU_EMBED_MODEL")
        .env_remove("KIROKU_EMBED_DIMS")
        .env_remove("KIROKU_EMBED_EP")
        .env_remove("KIROKU_EMBED_EXECUTION_PROVIDER")
        .env_remove("KIROKU_EMBED_DEVICE_ID")
        .env_remove("KIROKU_EMBED_HTTP_URL")
        .env_remove("KIROKU_EMBED_HTTP_KEY")
        .env_remove("KIROKU_EMBED_MIN_SIMILARITY")
        .env_remove("KIROKU_EMBED_CHUNK_CHARS")
        .env_remove("KIROKU_EMBED_CHUNK_OVERLAP")
        .env_remove("KIROKU_EMBED_CHUNK_OVERLAP_CHARS")
        .env_remove("KIROKU_EMBED_QUERY_PREFIX")
        .env_remove("KIROKU_EMBED_DOC_PREFIX")
        .env_remove("KIROKU_EMBED_MODEL_SHA256")
        .env_remove("KIROKU_EMBED_ORT_SHA256")
        .env_remove("KIROKU_EMBED_STORAGE_QUANT")
        .env_remove("KIROKU_EMBED_IDLE_UNLOAD_SECS")
        .env_remove("KIROKU_EMBED_THREADS")
        .env_remove("KIROKU_ALLOW_UNVERIFIED_ONNX")
        .env_remove("KIROKU_TZ")
        .env_remove("KIROKU_VECTOR_CACHE_QUANT")
        .env_remove("NEON_CHRONICLE_EMBEDDER")
        .env_remove("NEON_CHRONICLE_EMBED_MODEL")
        .env_remove("NEON_CHRONICLE_EMBED_DIMS")
        .env_remove("NEON_CHRONICLE_EMBED_HTTP_URL")
        .env_remove("NEON_CHRONICLE_EMBED_HTTP_KEY")
        .env_remove("NEON_CHRONICLE_EMBED_MODEL_SHA256")
        .env_remove("NEON_CHRONICLE_EMBED_ORT_SHA256")
        .env_remove("NEON_CHRONICLE_EMBED_IDLE_UNLOAD_SECS")
        .env_remove("NEON_CHRONICLE_EMBED_THREADS")
        .env_remove("NEON_CHRONICLE_ALLOW_UNVERIFIED_ONNX")
        .env_remove("NEON_CHRONICLE_VECTOR_CACHE_QUANT")
        .env_remove("NEON_CHRONICLE_TZ")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(stderr_stdio);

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

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (false, None, Some(format!("Failed to start daemon: {e}"))),
    };

    let mut exited_status: Option<std::process::ExitStatus> = None;
    for _ in 0..140 {
        let (alive, pid) = probe_daemon_live(data_dir);
        if alive {
            return (true, pid, None);
        }
        if let Ok(Some(status)) = child.try_wait() {
            let (alive_now, pid_now) = probe_daemon_live(data_dir);
            if alive_now {
                return (true, pid_now, None);
            }
            exited_status = Some(status);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }

    let stderr_tail = read_log_tail(&startup_log_path, 400);
    let warn = match (exited_status, stderr_tail) {
        (Some(st), Some(tail)) => format!("Daemon exited early ({st}): {tail}"),
        (Some(st), None) => format!(
            "Daemon exited early ({st}). Check {}",
            startup_log_path.display()
        ),
        (None, Some(tail)) => format!("Daemon failed to come online: {tail}"),
        (None, None) => "Daemon start requested; still warming up.".to_string(),
    };
    (false, None, Some(warn))
}

fn reload_daemon_after_config_save(data_dir: &Path) -> (bool, Option<String>, Option<String>) {
    if probe_daemon_live(data_dir).0 || daemon_lock_is_held(data_dir) {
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

fn read_env_bin_override() -> Option<String> {
    std::env::var("KIROKU_BIN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn locate_bundled_sidecar() -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "kiroku.exe"
    } else {
        "kiroku"
    };
    let exe = std::env::current_exe().ok()?;
    let candidate = exe.parent()?.join(bin_name);
    candidate.is_file().then_some(candidate)
}

fn is_managed_or_ephemeral_cli_path(path: &Path) -> bool {
    let check_str = |s: &str| -> bool {
        s.contains("/Cellar/")
            || s.contains("/homebrew/Cellar/")
            || s.starts_with("/nix/store/")
            || s.contains(".app/Contents/MacOS/")
            || s.starts_with("/tmp/.mount_")
    };
    if check_str(&path.to_string_lossy()) {
        return true;
    }
    if let Ok(canon) = std::fs::canonicalize(path) {
        return check_str(&canon.to_string_lossy());
    }
    false
}

fn is_dangling_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok() && !path.exists()
}

fn user_standalone_cli_candidates() -> Vec<PathBuf> {
    #[cfg(unix)]
    {
        let mut out = Vec::new();
        if let Some(home) = user_home_dir() {
            for cand in [
                home.join("Kiroku").join("bin").join("kiroku"),
                home.join(".local").join("bin").join("kiroku"),
                home.join(".cargo").join("bin").join("kiroku"),
            ] {
                if !is_managed_or_ephemeral_cli_path(&cand) && !out.contains(&cand) {
                    out.push(cand);
                }
            }
        }
        out
    }
    #[cfg(windows)]
    {
        let mut out = Vec::new();
        if let Some(home) = user_home_dir() {
            for cand in [
                home.join("Kiroku").join("bin").join("kiroku.exe"),
                home.join(".cargo").join("bin").join("kiroku.exe"),
            ] {
                if !is_managed_or_ephemeral_cli_path(&cand) && !out.contains(&cand) {
                    out.push(cand);
                }
            }
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            let cand = PathBuf::from(local)
                .join("kiroku")
                .join("bin")
                .join("kiroku.exe");
            if !is_managed_or_ephemeral_cli_path(&cand) && !out.contains(&cand) {
                out.push(cand);
            }
        }
        out
    }
    #[cfg(not(any(unix, windows)))]
    {
        Vec::new()
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        if let Ok(c) = CString::new(dir.as_os_str().as_bytes()) {
            // SAFETY: `c` is a valid NUL-terminated path string.
            return unsafe { libc::access(c.as_ptr(), libc::W_OK) == 0 };
        }
        false
    }
    #[cfg(not(unix))]
    {
        dir.is_dir()
            && std::fs::metadata(dir)
                .map(|m| !m.permissions().readonly())
                .unwrap_or(false)
    }
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn is_cli_out_of_sync(sidecar: &Path, sidecar_ver: Option<&str>, candidate: &Path) -> bool {
    // Broken/dangling symlinks (e.g. pointing to a moved `.app` or unmounted AppImage) always need repair!
    if is_dangling_symlink(candidate) {
        return true;
    }
    if !candidate.is_file()
        || paths_refer_to_same_file(sidecar, candidate)
        || is_managed_or_ephemeral_cli_path(candidate)
    {
        return false;
    }
    let cand_ver = detect_binary_version(candidate);
    match (sidecar_ver, cand_ver.as_deref()) {
        (Some(sv), Some(cv)) => {
            // NEVER downgrade a newer standalone CLI! Only sync when sidecar is strictly newer semver.
            if parse_semver_tuple(sv).is_some() && parse_semver_tuple(cv).is_some() {
                return is_newer_semver(sv, cv);
            }
            sv != cv
        }
        (Some(_), None) => true,
        _ => match (std::fs::metadata(sidecar), std::fs::metadata(candidate)) {
            (Ok(sm), Ok(cm)) => sm.len() != cm.len(),
            _ => false,
        },
    }
}

fn find_out_of_sync_standalone_cli(sidecar: &Path, sidecar_ver: Option<&str>) -> Option<PathBuf> {
    for cand in user_standalone_cli_candidates() {
        if !cand.is_file() && !is_dangling_symlink(&cand) {
            continue;
        }
        if is_managed_or_ephemeral_cli_path(&cand) {
            continue;
        }
        if !cand.parent().is_some_and(is_dir_writable) {
            continue;
        }
        if is_cli_out_of_sync(sidecar, sidecar_ver, &cand) {
            return Some(cand);
        }
    }
    None
}

fn sync_standalone_cli_with_sidecar(sidecar: &Path) -> (Vec<String>, bool) {
    #[cfg(not(any(unix, windows)))]
    {
        let _ = sidecar;
        (Vec::new(), false)
    }

    #[cfg(windows)]
    {
        let mut notes = Vec::new();
        let mut had_warn = false;
        if !sidecar.is_file() {
            return (notes, had_warn);
        }
        let sidecar_ver = detect_binary_version(sidecar);
        let candidates = user_standalone_cli_candidates();
        let existing: Vec<PathBuf> = candidates
            .into_iter()
            .filter(|c| {
                (c.is_file() || is_dangling_symlink(c)) && !is_managed_or_ephemeral_cli_path(c)
            })
            .collect();

        if !existing.is_empty() {
            for cand in existing {
                if !is_cli_out_of_sync(sidecar, sidecar_ver.as_deref(), &cand) {
                    continue;
                }
                let Some(parent) = cand.parent() else {
                    continue;
                };
                if !is_dir_writable(parent) {
                    continue;
                }
                let Some(name) = cand.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                let pid = std::process::id();
                let staged = parent.join(format!("{name}.new.{pid}"));
                let backup = parent.join(format!("{name}.old.{pid}"));
                let _ = std::fs::remove_file(&staged);
                let _ = std::fs::remove_file(&backup);
                if let Ok(rd) = std::fs::read_dir(parent) {
                    let old_prefix = format!("{name}.old.");
                    for ent in rd.flatten() {
                        if ent
                            .file_name()
                            .to_str()
                            .is_some_and(|s| s.starts_with(&old_prefix))
                        {
                            let _ = std::fs::remove_file(ent.path());
                        }
                    }
                }
                let had_existing = cand.exists() || is_dangling_symlink(&cand);
                let res = std::fs::copy(sidecar, &staged).and_then(|_| {
                    if had_existing {
                        std::fs::rename(&cand, &backup)?;
                    }
                    match std::fs::rename(&staged, &cand) {
                        Ok(()) => {
                            if had_existing {
                                let _ = std::fs::remove_file(&backup);
                            }
                            Ok(())
                        }
                        Err(e) => {
                            if had_existing {
                                let _ = std::fs::rename(&backup, &cand);
                            }
                            Err(e)
                        }
                    }
                });
                match res {
                    Ok(()) => notes.push(format!("Synced CLI at {}", cand.display())),
                    Err(e) => {
                        let _ = std::fs::remove_file(&staged);
                        had_warn = true;
                        notes.push(format!("CLI sync skipped at {}: {e}", cand.display()));
                    }
                }
            }
        } else if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            let bin_dir = PathBuf::from(local).join("kiroku").join("bin");
            if std::fs::create_dir_all(&bin_dir).is_ok() && is_dir_writable(&bin_dir) {
                let dest = bin_dir.join("kiroku.exe");
                let staged = bin_dir.join(format!("kiroku.exe.new.{}", std::process::id()));
                let _ = std::fs::remove_file(&staged);
                match std::fs::copy(sidecar, &staged).and_then(|_| std::fs::rename(&staged, &dest))
                {
                    Ok(()) => notes.push(format!("Provisioned CLI at {}", dest.display())),
                    Err(e) => {
                        let _ = std::fs::remove_file(&staged);
                        had_warn = true;
                        notes.push(format!(
                            "CLI provisioning skipped at {}: {e}",
                            dest.display()
                        ));
                    }
                }
            }
        }
        (notes, had_warn)
    }

    #[cfg(unix)]
    {
        let mut notes = Vec::new();
        let mut had_warn = false;
        use std::os::unix::fs::PermissionsExt;
        let is_exec = std::fs::metadata(sidecar)
            .map(|m| m.is_file() && (m.permissions().mode() & 0o111 != 0))
            .unwrap_or(false);
        if !is_exec {
            return (notes, had_warn);
        }

        let sidecar_ver = detect_binary_version(sidecar);
        let candidates = user_standalone_cli_candidates();
        let existing: Vec<PathBuf> = candidates
            .into_iter()
            .filter(|c| {
                (c.is_file() || is_dangling_symlink(c)) && !is_managed_or_ephemeral_cli_path(c)
            })
            .collect();

        if !existing.is_empty() {
            for cand in existing {
                if !is_cli_out_of_sync(sidecar, sidecar_ver.as_deref(), &cand) {
                    continue;
                }
                let Some(parent) = cand.parent() else {
                    continue;
                };
                if !is_dir_writable(parent) {
                    continue;
                }
                let Some(name) = cand.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                // Keep recoverable `<name>.old` backup before AMFI-safe atomic stage-and-rename!
                let was_dangling = is_dangling_symlink(&cand);
                if !was_dangling && cand.is_file() {
                    let backup = parent.join(format!("{name}.old"));
                    if backup
                        .symlink_metadata()
                        .map(|m| !m.file_type().is_symlink())
                        .unwrap_or(true)
                        && std::fs::copy(&cand, &backup).is_ok()
                    {
                        let _ = std::fs::set_permissions(
                            &backup,
                            std::fs::Permissions::from_mode(0o755),
                        );
                    }
                }
                let staged = parent.join(format!("{name}.new.{}", std::process::id()));
                let _ = std::fs::remove_file(&staged);
                match std::fs::copy(sidecar, &staged)
                    .and_then(|_| {
                        std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))
                    })
                    .and_then(|_| {
                        #[cfg(target_os = "macos")]
                        auto_sign_macos_cli_if_available(&staged);
                        std::fs::rename(&staged, &cand)
                    }) {
                    Ok(()) => notes.push(format!(
                        "{} CLI at {}",
                        if was_dangling {
                            "Repaired dangling symlink for"
                        } else {
                            "Synced"
                        },
                        cand.display()
                    )),
                    Err(e) => {
                        let _ = std::fs::remove_file(&staged);
                        had_warn = true;
                        notes.push(format!("CLI sync skipped at {}: {e}", cand.display()));
                    }
                }
            }
        } else if let Some(home) = user_home_dir() {
            let local_bin = home.join(".local").join("bin");
            if std::fs::create_dir_all(&local_bin).is_ok() && is_dir_writable(&local_bin) {
                let link_path = local_bin.join("kiroku");
                let sidecar_ephemeral = sidecar.to_string_lossy().starts_with("/tmp/.mount_");
                if sidecar_ephemeral {
                    // AppImage mounts under `/tmp/.mount_*` vanish on exit — copy instead of symlinking!
                    let staged = local_bin.join(format!("kiroku.new.{}", std::process::id()));
                    let _ = std::fs::remove_file(&staged);
                    if std::fs::copy(sidecar, &staged)
                        .and_then(|_| {
                            std::fs::set_permissions(
                                &staged,
                                std::fs::Permissions::from_mode(0o755),
                            )
                        })
                        .and_then(|_| std::fs::rename(&staged, &link_path))
                        .is_ok()
                    {
                        notes.push(format!("Installed CLI at {}", link_path.display()));
                    } else {
                        let _ = std::fs::remove_file(&staged);
                    }
                } else if std::os::unix::fs::symlink(sidecar, &link_path).is_ok() {
                    notes.push(format!("Linked CLI at {}", link_path.display()));
                }
            }
        }

        (notes, had_warn)
    }
}

#[cfg(target_os = "macos")]
fn auto_sign_macos_cli_if_available(bin_path: &Path) {
    let parse_id = |raw: &str, allow_untrusted: bool| -> Option<String> {
        for line in raw.lines() {
            if !line.contains("\"Kiroku Local Dev\"") {
                continue;
            }
            if allow_untrusted
                && (line.contains("CSSMERR_TP_CERT_EXPIRED")
                    || line.contains("CSSMERR_TP_CERT_REVOKED"))
            {
                continue;
            }
            let mut parts = line.split_whitespace();
            let _idx = parts.next()?;
            let sha1 = parts.next()?;
            if sha1.len() == 40 && sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Some(sha1.to_string());
            }
        }
        None
    };

    let identity = std::env::var("KIROKU_CODESIGN_IDENTITY")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let valid_out = std::process::Command::new("security")
                .args(["find-identity", "-v", "-p", "codesigning"])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            if let Some(id) = parse_id(&valid_out, false) {
                return Some(id);
            }
            let all_out = std::process::Command::new("security")
                .args(["find-identity", "-p", "codesigning"])
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            parse_id(&all_out, true)
        });

    if let Some(id) = identity {
        let _ = std::process::Command::new("codesign")
            .args(["--force", "--sign", &id, "--identifier", "com.kiroku.cli"])
            .arg(bin_path)
            .output();
    }
}

fn is_ephemeral_appimage_mount_path(path: &Path) -> bool {
    let is_temp_mount = |s: &str| -> bool {
        s.starts_with("/tmp/.mount_") || s.starts_with("/tmp/appimage_extracted_")
    };
    if is_temp_mount(&path.to_string_lossy()) {
        return true;
    }
    if let Ok(canon) = std::fs::canonicalize(path) {
        return is_temp_mount(&canon.to_string_lossy());
    }
    false
}

fn provision_persistent_appimage_cli_if_needed(
    resolved: &Path,
    appimage_env_set: bool,
    home: Option<&Path>,
) -> Result<PathBuf> {
    let resolved_ephemeral = is_ephemeral_appimage_mount_path(resolved);
    if !appimage_env_set && !resolved_ephemeral {
        return Ok(resolved.to_path_buf());
    }
    let home_dir = home.ok_or_else(|| {
        anyhow::anyhow!("HOME is not set; cannot provision persistent ~/.local/bin/kiroku")
    })?;
    let local_bin = home_dir.join(".local").join("bin");
    let persistent = local_bin.join("kiroku");
    if !resolved_ephemeral && paths_refer_to_same_file(resolved, &persistent) {
        return Ok(persistent);
    }
    if !resolved_ephemeral && !appimage_env_set {
        return Ok(resolved.to_path_buf());
    }
    // If `APPIMAGE` is set, still keep an already-persistent system/cargo binary outside `/tmp/.mount_*`
    // unless `resolved` itself came from the ephemeral AppImage mount!
    if !resolved_ephemeral {
        return Ok(resolved.to_path_buf());
    }

    std::fs::create_dir_all(&local_bin)
        .with_context(|| format!("failed to create {}", local_bin.display()))?;
    let resolved_ver = detect_binary_version(resolved);
    let needs_install = if is_dangling_symlink(&persistent)
        || !persistent.is_file()
        || is_ephemeral_appimage_mount_path(&persistent)
    {
        true
    } else {
        is_cli_out_of_sync(resolved, resolved_ver.as_deref(), &persistent)
    };

    if needs_install {
        let staged = local_bin.join(format!("kiroku.new.{}", std::process::id()));
        let _ = std::fs::remove_file(&staged);
        let copy_res = std::fs::copy(resolved, &staged).and_then(|_| {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&staged, std::fs::Permissions::from_mode(0o755))?;
            }
            std::fs::rename(&staged, &persistent)
        });
        if let Err(e) = copy_res {
            let _ = std::fs::remove_file(&staged);
            return Err(e).with_context(|| {
                format!(
                    "failed to provision persistent daemon binary at {}",
                    persistent.display()
                )
            });
        }
    }

    Ok(persistent)
}

fn locate_kiroku_binary(data_dir: &Path) -> Option<PathBuf> {
    locate_kiroku_binary_opts(data_dir, true)
}

fn locate_kiroku_binary_opts(data_dir: &Path, include_env_override: bool) -> Option<PathBuf> {
    let bin_name = if cfg!(windows) {
        "kiroku.exe"
    } else {
        "kiroku"
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    // In dev/debug builds, honor explicit KIROKU_BIN first; in packaged release builds,
    // prefer the verified bundled sidecar first so an inherited KIROKU_BIN cannot hijack the app!
    #[cfg(debug_assertions)]
    if include_env_override && let Some(env_bin) = read_env_bin_override() {
        candidates.push(PathBuf::from(env_bin));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(exe_dir) = exe.parent()
    {
        candidates.push(exe_dir.join(bin_name));
    }
    #[cfg(not(debug_assertions))]
    if include_env_override && let Some(env_bin) = read_env_bin_override() {
        candidates.push(PathBuf::from(env_bin));
    }

    // Standalone CLI / Daemon install locations (`<data_dir>/bin`, `<root>/bin` when `<root>/data`, `%LOCALAPPDATA%\kiroku\bin`)
    candidates.push(data_dir.join("bin").join(bin_name));
    if data_dir
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("data"))
        && let Some(parent) = data_dir.parent()
    {
        candidates.push(parent.join("bin").join(bin_name));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        candidates.push(
            PathBuf::from(local)
                .join("kiroku")
                .join("bin")
                .join(bin_name),
        );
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
    let mut total = 0u64;
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        if ft.is_file() {
            if let Ok(m) = entry.metadata() {
                total = total.saturating_add(m.len());
            }
        } else if ft.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        }
    }
    total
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
        strip_jsonc_comments_and_trailing_commas(&raw)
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
        "claude" | "antigravity" | "agy" | "gemini" | "cursor" | "omp" | "pi" => {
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
            // opencode.jsonc may have comments or trailing commas; strip safely before JSON check
            let stripped = strip_jsonc_comments_and_trailing_commas(&raw);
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
    let mut push_unique = |p: PathBuf| {
        if !candidates.contains(&p) {
            candidates.push(p);
        }
    };
    if let Ok(env_sock) = std::env::var("KIROKU_SOCKET")
        && !env_sock.trim().is_empty()
    {
        push_unique(PathBuf::from(env_sock.trim()));
    }
    if let Ok(marker) = std::fs::read_to_string(data_dir.join(".daemon_socket"))
        && !marker.trim().is_empty()
    {
        push_unique(PathBuf::from(marker.trim()));
    }
    push_unique(data_dir.join("kiroku.sock"));
    push_unique(data_dir.join("chronicle.sock"));

    // Fallback & pre-v1.3.5 legacy `/tmp/kiroku-<uid>-<sha10>.sock` candidates
    // (every socket is verified for non-symlink socket inode + euid + peer credential in `connect_verified_unix_socket`).
    // SAFETY: geteuid() is an infallible POSIX syscall.
    let uid = unsafe { libc::geteuid() };
    let mut hashes: Vec<String> = vec![sha256_hex(data_dir.to_string_lossy().as_bytes())];
    if let Ok(canon) = std::fs::canonicalize(data_dir) {
        let ch = sha256_hex(canon.to_string_lossy().as_bytes());
        if !hashes.contains(&ch) {
            hashes.push(ch);
        }
    }
    if let Ok(xdg_rt) = std::env::var("XDG_RUNTIME_DIR")
        && !xdg_rt.trim().is_empty()
    {
        for h in &hashes {
            let short = &h[..10];
            push_unique(
                PathBuf::from(xdg_rt.trim())
                    .join("kiroku")
                    .join(format!("k-{short}.sock")),
            );
        }
    }
    for h in &hashes {
        let short = &h[..10];
        push_unique(PathBuf::from(format!("/tmp/kiroku-{uid}/k-{short}.sock")));
        push_unique(PathBuf::from(format!("/tmp/kiroku-{uid}-{short}/k.sock")));
        // Pre-v1.3.5 legacy flat `/tmp/kiroku-<uid>-<sha10>.sock`
        push_unique(PathBuf::from(format!("/tmp/kiroku-{uid}-{short}.sock")));
    }
    candidates
}

#[cfg(unix)]
fn connect_verified_unix_socket(sock: &Path) -> Result<std::os::unix::net::UnixStream> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let meta = std::fs::symlink_metadata(sock)
        .with_context(|| format!("socket metadata failed for {}", sock.display()))?;
    if meta.file_type().is_symlink() || !meta.file_type().is_socket() {
        anyhow::bail!("refusing non-socket or symlink path {}", sock.display());
    }
    // SAFETY: geteuid() is an infallible POSIX syscall.
    let my_uid = unsafe { libc::geteuid() };
    if meta.uid() != my_uid {
        anyhow::bail!(
            "refusing socket owned by uid {} (expected {my_uid})",
            meta.uid()
        );
    }
    let stream = std::os::unix::net::UnixStream::connect(sock)
        .with_context(|| format!("failed to connect to {}", sock.display()))?;
    verify_unix_peer_uid(&stream, my_uid)?;
    Ok(stream)
}

#[cfg(unix)]
fn verify_unix_peer_uid(stream: &std::os::unix::net::UnixStream, expected_uid: u32) -> Result<()> {
    use std::os::unix::io::AsRawFd;
    #[cfg(any(
        target_os = "macos",
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd"
    ))]
    {
        let mut uid: libc::uid_t = u32::MAX;
        let mut gid: libc::gid_t = u32::MAX;
        // SAFETY: valid fd and writable stack out-pointers.
        let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
        if rc != 0 {
            anyhow::bail!("getpeereid failed on daemon socket");
        }
        if uid != expected_uid {
            anyhow::bail!("daemon socket peer uid {uid} does not match current uid {expected_uid}");
        }
    }
    #[cfg(target_os = "linux")]
    {
        let mut cred = libc::ucred {
            pid: 0,
            uid: u32::MAX,
            gid: u32::MAX,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        // SAFETY: valid fd and properly sized ucred buffer.
        let rc = unsafe {
            libc::getsockopt(
                stream.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&mut cred as *mut libc::ucred).cast(),
                &mut len,
            )
        };
        if rc != 0 {
            anyhow::bail!("SO_PEERCRED failed on daemon socket");
        }
        if cred.uid != expected_uid {
            anyhow::bail!(
                "daemon socket peer uid {} does not match current uid {expected_uid}",
                cred.uid
            );
        }
    }
    Ok(())
}

#[cfg(unix)]
fn read_bounded_line<R: std::io::BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> std::io::Result<Option<String>> {
    use std::io::{BufRead, Read};
    let mut buf = Vec::new();
    let n = reader
        .by_ref()
        .take((max_bytes + 1) as u64)
        .read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "daemon RPC frame exceeded maximum allowed size",
        ));
    }
    let s = String::from_utf8(buf)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    Ok(Some(s))
}

const MAX_DAEMON_RPC_RESPONSE_BYTES: usize = 32 * 1024 * 1024;

impl DesktopStore {
    /// Issue a read-only JSON-RPC call to the sole database owner (`kiroku` daemon).
    /// - On Unix: verified peer-UID Unix domain socket (`daemon.sock` / `.daemon_socket`).
    /// - On Windows (or when Unix socket is absent and local HTTP listener is active):
    ///   mutually HMAC-authenticated loopback Streamable HTTP (`POST /mcp` via `.ipc_addr` / `.http_addr`).
    pub fn daemon_rpc(&self, method: &str, params: serde_json::Value) -> Result<serde_json::Value> {
        let data_dir_buf = self.data_dir();
        let data_dir = data_dir_buf.as_path();
        let req_obj = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": method,
            "params": params,
        });

        #[cfg(unix)]
        {
            use std::io::{BufReader, Write as _};
            use std::time::Duration;

            let envelope = serde_json::json!({
                "default_agent_id": "default",
                "thread_id": null,
                "request": req_obj,
            });
            let mut payload = serde_json::to_string(&envelope)?;
            payload.push('\n');

            let mut last_err: Option<anyhow::Error> = None;
            for sock in daemon_socket_candidates(data_dir) {
                if !sock.exists() {
                    continue;
                }
                match connect_verified_unix_socket(&sock) {
                    Ok(mut stream) => {
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(20)));
                        if let Err(e) = stream
                            .write_all(payload.as_bytes())
                            .and_then(|_| stream.flush())
                        {
                            last_err = Some(anyhow::anyhow!(
                                "failed writing `{method}` to {}: {e}",
                                sock.display()
                            ));
                            continue;
                        }
                        let mut reader = BufReader::new(stream);
                        match read_bounded_line(&mut reader, MAX_DAEMON_RPC_RESPONSE_BYTES) {
                            Ok(Some(line)) => {
                                let reply: serde_json::Value = serde_json::from_str(&line)
                                    .with_context(|| {
                                        format!("invalid JSON-RPC reply from daemon for `{method}`")
                                    })?;
                                let rpc = reply.get("response").unwrap_or(&reply);
                                return extract_jsonrpc_result(method, rpc);
                            }
                            Ok(None) => {
                                last_err = Some(anyhow::anyhow!(
                                    "daemon closed socket before replying to `{method}`"
                                ));
                            }
                            Err(e) => {
                                last_err = Some(anyhow::anyhow!(
                                    "failed reading `{method}` reply from daemon: {e}"
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        last_err = Some(e);
                    }
                }
            }
            // Fallback to mutually HMAC-authenticated local HTTP listener if active
            if let Some(res) = try_http_daemon_rpc(data_dir, method, &req_obj) {
                return res;
            }
            if let Some(err) = last_err {
                anyhow::bail!(
                    "Kiroku daemon socket RPC failed for `{method}` ({err}). Ensure the Kiroku daemon is running and up to date."
                );
            }
            anyhow::bail!(
                "Kiroku daemon is offline (no active socket in {}). Start the daemon to inspect this chronicle.",
                format_config_path_display(data_dir)
            );
        }

        #[cfg(not(unix))]
        {
            if let Some(res) = try_http_daemon_rpc(data_dir, method, &req_obj) {
                return res;
            }
            anyhow::bail!(
                "Kiroku daemon is offline or HTTP IPC listener is disabled in {}. Start the daemon to inspect this chronicle.",
                format_config_path_display(data_dir)
            );
        }
    }

    fn daemon_rpc_typed<T: serde::de::DeserializeOwned>(
        &self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<T> {
        let val = self.daemon_rpc(method, params)?;
        serde_json::from_value(val)
            .with_context(|| format!("failed to deserialize daemon RPC `{method}` response"))
    }
}

fn extract_jsonrpc_result(method: &str, rpc: &serde_json::Value) -> Result<serde_json::Value> {
    if let Some(err) = rpc.get("error").filter(|v| !v.is_null()) {
        let code = err.get("code").and_then(|v| v.as_i64()).unwrap_or(-32000);
        let msg = err
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("daemon RPC error");
        if code == -32601 {
            anyhow::bail!(
                "Running Kiroku daemon does not support `{method}` yet (upgrade/restart daemon to v1.5+): {msg}"
            );
        }
        anyhow::bail!("daemon RPC `{method}` error ({code}): {msg}");
    }
    Ok(rpc
        .get("result")
        .cloned()
        .unwrap_or(serde_json::Value::Null))
}

fn shared_local_http_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        ureq::AgentBuilder::new()
            .redirects(0)
            .timeout_connect(std::time::Duration::from_secs(2))
            .timeout(std::time::Duration::from_secs(20))
            .build()
    })
}

fn parse_loopback_http_addr(raw: &str) -> Option<std::net::SocketAddr> {
    let mut addr: std::net::SocketAddr = raw.trim().parse().ok()?;
    match addr.ip() {
        std::net::IpAddr::V4(v4) if v4.is_unspecified() => {
            addr.set_ip(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST));
        }
        std::net::IpAddr::V6(v6) if v6.is_unspecified() => {
            addr.set_ip(std::net::IpAddr::V6(std::net::Ipv6Addr::LOCALHOST));
        }
        _ => {}
    }
    let is_loopback = match addr.ip() {
        std::net::IpAddr::V4(v4) => v4.is_loopback(),
        std::net::IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    };
    is_loopback.then_some(addr)
}

fn ct_eq_bytes(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
    const BLOCK_SIZE: usize = 64;
    let mut key_block = [0u8; BLOCK_SIZE];
    if key.len() > BLOCK_SIZE {
        let hashed = Sha256::digest(key);
        key_block[..hashed.len()].copy_from_slice(&hashed);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }
    let mut ipad = [0x36u8; BLOCK_SIZE];
    let mut opad = [0x5cu8; BLOCK_SIZE];
    for i in 0..BLOCK_SIZE {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }
    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_hash);
    let digest = outer.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn generate_http_hmac_nonce() -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let mut rnd = [0u8; 16];
    if getrandom::getrandom(&mut rnd).is_ok() {
        let mut s = String::with_capacity(32);
        for b in rnd {
            use std::fmt::Write as _;
            let _ = write!(&mut s, "{b:02x}");
        }
        return s;
    }
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!(
        "{:016x}{:08x}{:08x}",
        now_unix_secs(),
        std::process::id(),
        seq
    )
}

fn build_http_hmac_auth_header(
    token: &str,
    http_method: &str,
    target: &str,
    agent_id_hdr: &str,
    body: &[u8],
) -> (String, String) {
    let ts = now_unix_secs() as i64;
    let nonce = generate_http_hmac_nonce();
    let body_sha = sha256_hex(body);
    let msg = format!(
        "kiroku-req-v1\n{ts}\n{nonce}\n{http_method}\n{target}\n{agent_id_hdr}\n{body_sha}"
    );
    let sig = hmac_sha256_hex(token.trim().as_bytes(), msg.as_bytes());
    (
        format!("KirokuHMAC-SHA256 ts={ts},nonce={nonce},sig={sig}"),
        nonce,
    )
}

fn compute_http_response_mac(token: &str, req_nonce: &str, status: u16, body: &[u8]) -> String {
    let body_sha = sha256_hex(body);
    let msg = format!("kiroku-resp-v1\n{req_nonce}\n{status}\n{body_sha}");
    hmac_sha256_hex(token.trim().as_bytes(), msg.as_bytes())
}

fn resolve_local_http_ipc_endpoint(data_dir: &Path) -> Option<(std::net::SocketAddr, String)> {
    // Check `<data_dir>/.ipc_addr` FIRST so when `[http].bind` is bound to a Tailscale CGNAT IP,
    // local Kiroku Chronicle Desktop still connects over the dedicated loopback IPC listener!
    let mut resolved_addr: Option<std::net::SocketAddr> = None;
    for fname in [".ipc_addr", ".http_addr"] {
        let addr_path = data_dir.join(fname);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let Ok(meta) = std::fs::symlink_metadata(&addr_path) else {
                continue;
            };
            if meta.file_type().is_symlink() || !meta.is_file() {
                continue;
            }
            // SAFETY: geteuid() is an infallible POSIX syscall.
            let my_uid = unsafe { libc::geteuid() };
            if meta.uid() != my_uid {
                continue;
            }
        }
        let Ok(raw_addr) = std::fs::read_to_string(&addr_path) else {
            continue;
        };
        if let Some(sa) = parse_loopback_http_addr(&raw_addr) {
            resolved_addr = Some(sa);
            break;
        }
    }
    let sock_addr = resolved_addr?;

    // Honor `KIROKU_HTTP_TOKEN` (and `NEON_CHRONICLE_HTTP_TOKEN`) before falling back to token_file.
    if let Ok(env_tok) =
        std::env::var("KIROKU_HTTP_TOKEN").or_else(|_| std::env::var("NEON_CHRONICLE_HTTP_TOKEN"))
    {
        let trimmed = env_tok.trim();
        if !trimmed.is_empty() {
            return Some((sock_addr, trimmed.to_string()));
        }
    }

    let token_path = {
        let cfg_path = data_dir.join("config.toml");
        let custom = std::fs::read_to_string(&cfg_path)
            .ok()
            .and_then(|raw| toml::from_str::<toml::Value>(&raw).ok())
            .and_then(|v| {
                v.get("http")
                    .and_then(|t| t.get("token_file"))
                    .and_then(|s| s.as_str())
                    .map(|s| s.trim().to_string())
            })
            .filter(|s| !s.is_empty());
        match custom {
            Some(p) => {
                let exp = expand_tilde_path(&p, user_home_dir().as_deref());
                if exp.is_absolute() {
                    exp
                } else {
                    data_dir.join(exp)
                }
            }
            None => data_dir.join(".http_token"),
        }
    };
    let token = read_file_nofollow_string(&token_path)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())?;
    Some((sock_addr, token))
}

fn validate_http_daemon_sig(data_dir: &Path, parsed: &serde_json::Value) -> Result<()> {
    let rpc = parsed.get("response").unwrap_or(parsed);
    let sig_opt = parsed
        .get("daemon_sig")
        .or_else(|| rpc.pointer("/result/daemon_sig"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let Some(sig) = sig_opt else {
        return Ok(());
    };
    let first_seg = sig.split(':').next().unwrap_or("");
    if sanitize_semver_tag(first_seg).is_none() {
        anyhow::bail!("HTTP daemon returned malformed daemon_sig '{sig}'");
    }
    if let Ok(expected_emb) = std::fs::read_to_string(data_dir.join(".daemon_embedder_sig")) {
        let exp = expected_emb.trim();
        let parts: Vec<&str> = sig.split(':').collect();
        if !exp.is_empty()
            && parts.len() >= 4
            && let Some(last) = parts.last().copied()
            && last.len() == 16
            && last.bytes().all(|b| b.is_ascii_hexdigit())
            && !last.eq_ignore_ascii_case(exp)
        {
            anyhow::bail!("HTTP daemon_sig embedder hash mismatch (expected {exp}, got {last})");
        }
    }
    Ok(())
}

fn try_http_daemon_rpc(
    data_dir: &Path,
    method: &str,
    req_obj: &serde_json::Value,
) -> Option<Result<serde_json::Value>> {
    use std::io::Read;

    let (sock_addr, token) = resolve_local_http_ipc_endpoint(data_dir)?;
    let body_bytes = match serde_json::to_vec(req_obj) {
        Ok(b) => b,
        Err(e) => return Some(Err(e.into())),
    };
    let url = format!("http://{sock_addr}/mcp");
    let (auth_hdr, req_nonce) =
        build_http_hmac_auth_header(&token, "POST", "/mcp", "default", &body_bytes);

    let send_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        shared_local_http_agent()
            .post(&url)
            .set("Authorization", &auth_hdr)
            .set("Content-Type", "application/json")
            .set("Accept", "application/json")
            .set("MCP-Protocol-Version", "2025-03-26")
            .set("X-Kiroku-Agent-Id", "default")
            .send_bytes(&body_bytes)
            .map_err(Box::new)
    }));

    let resp = match send_res {
        Ok(Ok(r)) => r,
        Ok(Err(boxed_err)) => match *boxed_err {
            ureq::Error::Status(code, r) => {
                let err_mac = r
                    .header("X-Kiroku-Response-Auth")
                    .or_else(|| r.header("x-kiroku-response-auth"))
                    .map(|s| s.trim().to_string());
                let mut err_bytes = Vec::new();
                let _ = r.into_reader().take(65_536).read_to_end(&mut err_bytes);
                let expected = compute_http_response_mac(&token, &req_nonce, code, &err_bytes);
                let mac_ok = err_mac.is_some_and(|m| {
                    ct_eq_bytes(
                        m.to_ascii_lowercase().as_bytes(),
                        expected.to_ascii_lowercase().as_bytes(),
                    )
                });
                if !mac_ok {
                    return Some(Err(anyhow::anyhow!(
                        "HTTP daemon RPC `{method}` returned HTTP {code} without valid X-Kiroku-Response-Auth"
                    )));
                }
                let err_txt = String::from_utf8_lossy(&err_bytes);
                return Some(Err(anyhow::anyhow!(
                    "HTTP daemon RPC `{method}` returned HTTP {code}: {}",
                    err_txt.trim()
                )));
            }
            e => {
                return Some(Err(anyhow::anyhow!(
                    "HTTP daemon RPC `{method}` to {url} failed: {e}"
                )));
            }
        },
        Err(_) => {
            return Some(Err(anyhow::anyhow!(
                "HTTP daemon RPC `{method}` connection closed abruptly"
            )));
        }
    };

    let status = resp.status();
    let resp_mac = resp
        .header("X-Kiroku-Response-Auth")
        .or_else(|| resp.header("x-kiroku-response-auth"))
        .map(|s| s.trim().to_string());
    let mut resp_bytes = Vec::new();
    if let Err(e) = resp
        .into_reader()
        .take((MAX_DAEMON_RPC_RESPONSE_BYTES + 1) as u64)
        .read_to_end(&mut resp_bytes)
    {
        return Some(Err(anyhow::anyhow!(
            "failed reading HTTP daemon RPC `{method}` body: {e}"
        )));
    }
    if resp_bytes.len() > MAX_DAEMON_RPC_RESPONSE_BYTES {
        return Some(Err(anyhow::anyhow!(
            "HTTP daemon RPC `{method}` response exceeded 32 MiB limit"
        )));
    }
    let expected_mac = compute_http_response_mac(&token, &req_nonce, status, &resp_bytes);
    let mac_valid = resp_mac.is_some_and(|m| {
        ct_eq_bytes(
            m.to_ascii_lowercase().as_bytes(),
            expected_mac.to_ascii_lowercase().as_bytes(),
        )
    });
    if !mac_valid {
        return Some(Err(anyhow::anyhow!(
            "HTTP daemon RPC `{method}` failed X-Kiroku-Response-Auth mutual HMAC verification"
        )));
    }

    let parsed: serde_json::Value = match serde_json::from_slice(&resp_bytes) {
        Ok(v) => v,
        Err(e) => {
            return Some(Err(anyhow::anyhow!(
                "invalid JSON from HTTP daemon RPC `{method}`: {e}"
            )));
        }
    };
    if let Err(e) = validate_http_daemon_sig(data_dir, &parsed) {
        return Some(Err(e));
    }
    let rpc = parsed.get("response").unwrap_or(&parsed);
    Some(extract_jsonrpc_result(method, rpc))
}

fn probe_daemon_live(data_dir: &Path) -> (bool, Option<String>) {
    let (live, pid, _) = probe_daemon_live_detail(data_dir);
    (live, pid)
}

fn probe_daemon_live_detail(data_dir: &Path) -> (bool, Option<String>, u64) {
    let pid_from_file = std::fs::read_to_string(data_dir.join("chronicle.pid"))
        .or_else(|_| std::fs::read_to_string(data_dir.join("kiroku.pid")))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());

    #[cfg(unix)]
    {
        use std::io::{BufReader, Write};
        use std::time::Duration;

        for sock in daemon_socket_candidates(data_dir) {
            if !sock.exists() {
                continue;
            }
            if let Ok(mut stream) = connect_verified_unix_socket(&sock) {
                let _ = stream.set_read_timeout(Some(Duration::from_millis(1500)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(1500)));
                let req = r#"{"default_agent_id":"default","thread_id":null,"request":{"jsonrpc":"2.0","id":0,"method":"daemon/version"}}"#;
                if stream.write_all(req.as_bytes()).is_ok()
                    && stream.write_all(b"\n").is_ok()
                    && stream.flush().is_ok()
                {
                    let mut reader = BufReader::new(stream);
                    if let Ok(Some(line)) = read_bounded_line(&mut reader, 64 * 1024)
                        && let Ok(val) = serde_json::from_str::<serde_json::Value>(&line)
                    {
                        let fallback_pid = std::fs::read_to_string(sock.with_extension("pid"))
                            .ok()
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .or(pid_from_file);
                        let pid = val["response"]["result"]["pid"]
                            .as_u64()
                            .map(|p| p.to_string())
                            .or(fallback_pid);
                        let proto = val["response"]["result"]["protocol_version"]
                            .as_u64()
                            .unwrap_or(2);
                        return (true, pid, proto);
                    }
                }
            }
        }
        // Fallback to mutually HMAC-authenticated loopback HTTP IPC if Unix socket is absent
        let status_req = serde_json::json!({"jsonrpc":"2.0","id":0,"method":"daemon/status"});
        if let Some(Ok(res)) = try_http_daemon_rpc(data_dir, "daemon/status", &status_req) {
            let pid = res
                .get("pid")
                .and_then(|v| v.as_u64())
                .map(|p| p.to_string())
                .or(pid_from_file);
            let proto = res
                .get("protocol_version")
                .and_then(|v| v.as_u64())
                .unwrap_or(2);
            return (true, pid, proto);
        }
        (false, None, 0)
    }
    #[cfg(not(unix))]
    {
        let hb_fresh = [
            data_dir.join("chronicle.heartbeat"),
            data_dir.join("kiroku.heartbeat"),
        ]
        .iter()
        .any(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age < std::time::Duration::from_secs(12))
        });
        let lock_held = daemon_lock_is_held(data_dir);
        let status_req = serde_json::json!({"jsonrpc":"2.0","id":0,"method":"daemon/status"});
        if let Some(Ok(res)) = try_http_daemon_rpc(data_dir, "daemon/status", &status_req) {
            let pid = res
                .get("pid")
                .and_then(|v| v.as_u64())
                .map(|p| p.to_string())
                .or(pid_from_file);
            let proto = res
                .get("protocol_version")
                .and_then(|v| v.as_u64())
                .unwrap_or(2);
            return (true, pid, proto);
        }
        // P0-4: Legacy Windows `v1.4.x` (`proto v2`) daemon holds `.daemon.lock` / fresh heartbeat
        // without an HTTP IPC listener — report `(true, pid_from_file, 2)` so splash upgrade sync
        // drains it via `.daemon.stop` and upgrades cleanly to `proto v3` without deadlocking!
        if hb_fresh || lock_held {
            return (true, pid_from_file, 2);
        }
        (false, None, 0)
    }
}

fn canonical_harness_slug(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "agy" | "antigravity" => "agy".to_string(),
        "claude" | "claude-code" | "claude_code" => "claude".to_string(),
        "codex" => "codex".to_string(),
        "opencode" | "open-code" => "opencode".to_string(),
        "grok" => "grok".to_string(),
        "hermes" | "hermes-agent" => "hermes".to_string(),
        "cursor" => "cursor".to_string(),
        "omp" | "pi" => "omp".to_string(),
        "t3" | "t3code" => "t3".to_string(),
        "herdr" => "herdr".to_string(),
        other => other.to_string(),
    }
}

fn lineage_head_token(lineage: &str) -> &str {
    lineage
        .trim()
        .split(['-', '_', '.', '/'])
        .next()
        .unwrap_or("")
}

fn is_agy_exclusive_lineage(lineage: &str) -> bool {
    matches!(
        lineage_head_token(&lineage.to_ascii_lowercase()),
        "neon" | "helium" | "titanium" | "carbon" | "argon" | "hydrogen"
    )
}

fn infer_harness_from_alias_key(alias_key: &str) -> Option<&'static str> {
    let k = alias_key.trim().to_ascii_lowercase();
    if k.is_empty() {
        return None;
    }
    if has_model_hint_token(&k, "claude")
        || has_model_hint_token(&k, "anthropic")
        || has_model_hint_token(&k, "opus")
        || has_model_hint_token(&k, "sonnet")
        || has_model_hint_token(&k, "haiku")
        || has_model_hint_token(&k, "fable")
        || has_model_hint_token(&k, "mythos")
    {
        return Some("claude");
    }
    if has_model_hint_token(&k, "gemini")
        || has_model_hint_token(&k, "antigravity")
        || has_model_hint_token(&k, "neon")
        || has_model_hint_token(&k, "helium")
        || has_model_hint_token(&k, "carbon")
        || has_model_hint_token(&k, "titanium")
        || has_model_hint_token(&k, "argon")
        || has_model_hint_token(&k, "hydrogen")
    {
        return Some("agy");
    }
    if has_model_hint_token(&k, "codex")
        || has_model_hint_token(&k, "openai")
        || has_model_hint_token(&k, "gpt")
        || has_model_hint_token(&k, "o1")
        || has_model_hint_token(&k, "o3")
        || has_model_hint_token(&k, "o4")
        || has_model_hint_token(&k, "astra")
        || has_model_hint_token(&k, "sol")
    {
        return Some("codex");
    }
    if has_model_hint_token(&k, "grok") || has_model_hint_token(&k, "xai") {
        return Some("grok");
    }
    None
}

fn is_multi_provider_harness(canon: &str) -> bool {
    matches!(canon, "opencode" | "cursor" | "omp" | "hermes")
}

fn is_orchestrator_harness(canon: &str) -> bool {
    matches!(canon, "t3" | "herdr")
}

fn strip_jsonc_comments_and_trailing_commas(raw: &str) -> String {
    // Pass 1: strip `//` and `/* ... */` comments outside JSON strings, preserving all UTF-8 scalar values.
    let mut no_comments = String::with_capacity(raw.len());
    let mut it = raw.char_indices().peekable();
    let mut in_str = false;
    let mut escaped = false;
    while let Some((_, ch)) = it.next() {
        if in_str {
            no_comments.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if ch == '"' {
            in_str = true;
            no_comments.push(ch);
            continue;
        }
        if ch == '/' && matches!(it.peek(), Some(&(_, '/'))) {
            it.next();
            for (_, c) in it.by_ref() {
                if c == '\n' {
                    no_comments.push('\n');
                    break;
                }
            }
            continue;
        }
        if ch == '/' && matches!(it.peek(), Some(&(_, '*'))) {
            it.next();
            while let Some((_, c)) = it.next() {
                if c == '\n' {
                    no_comments.push('\n');
                } else if c == '*' && matches!(it.peek(), Some(&(_, '/'))) {
                    it.next();
                    break;
                }
            }
            continue;
        }
        no_comments.push(ch);
    }

    // Pass 2: strip trailing commas before `}` or `]` outside strings, preserving all UTF-8 scalar values.
    let mut out = String::with_capacity(no_comments.len());
    in_str = false;
    escaped = false;
    for (idx, ch) in no_comments.char_indices() {
        if in_str {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if ch == '"' {
            in_str = true;
            out.push(ch);
            continue;
        }
        if ch == ',' {
            let rest = &no_comments[idx + 1..];
            if rest
                .chars()
                .find(|c| !c.is_ascii_whitespace())
                .is_some_and(|c| matches!(c, '}' | ']'))
            {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

fn jsonc_has_comments(raw: &str) -> bool {
    let mut it = raw.chars().peekable();
    let mut in_str = false;
    let mut escaped = false;
    while let Some(ch) = it.next() {
        if in_str {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_str = false;
            }
            continue;
        }
        if ch == '"' {
            in_str = true;
            continue;
        }
        if ch == '/' && matches!(it.peek(), Some('/' | '*')) {
            return true;
        }
    }
    false
}

fn skip_jsonc_ws_and_comments(s: &str, mut pos: usize) -> usize {
    let bytes = s.as_bytes();
    while pos < bytes.len() {
        let rest = &s[pos..];
        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch.is_ascii_whitespace() {
            pos += ch.len_utf8();
            continue;
        }
        if rest.starts_with("//") {
            pos += 2;
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
            }
            continue;
        }
        if rest.starts_with("/*") {
            pos += 2;
            while pos + 1 < bytes.len() && !(bytes[pos] == b'*' && bytes[pos + 1] == b'/') {
                pos += 1;
            }
            pos = (pos + 2).min(bytes.len());
            continue;
        }
        break;
    }
    pos
}

fn scan_jsonc_string(s: &str, start: usize) -> Option<(usize, String)> {
    if !s[start..].starts_with('"') {
        return None;
    }
    let mut escaped = false;
    for (rel_idx, ch) in s[start + 1..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            let end = start + 1 + rel_idx + 1;
            let decoded: String = serde_json::from_str(&s[start..end]).ok()?;
            return Some((end, decoded));
        }
    }
    None
}

fn scan_jsonc_value_span(s: &str, start: usize) -> Option<(usize, usize)> {
    let val_start = skip_jsonc_ws_and_comments(s, start);
    let first = s.get(val_start..)?.chars().next()?;
    match first {
        '"' => {
            let (end, _) = scan_jsonc_string(s, val_start)?;
            Some((val_start, end))
        }
        '{' | '[' => {
            let open = first;
            let close = if open == '{' { '}' } else { ']' };
            let mut depth = 0usize;
            let mut pos = val_start;
            while pos < s.len() {
                pos = skip_jsonc_ws_and_comments(s, pos);
                let ch = s.get(pos..).and_then(|r| r.chars().next())?;
                if ch == '"' {
                    let (end, _) = scan_jsonc_string(s, pos)?;
                    pos = end;
                    continue;
                }
                if ch == open {
                    depth += 1;
                } else if ch == close {
                    depth = depth.saturating_sub(1);
                    pos += ch.len_utf8();
                    if depth == 0 {
                        return Some((val_start, pos));
                    }
                    continue;
                }
                pos += ch.len_utf8();
            }
            None
        }
        _ => {
            let mut end = val_start;
            for (rel_idx, ch) in s[val_start..].char_indices() {
                if ch.is_ascii_whitespace() || matches!(ch, ',' | '}' | ']' | '/') {
                    end = val_start + rel_idx;
                    return (end > val_start).then_some((val_start, end));
                }
                end = val_start + rel_idx + ch.len_utf8();
            }
            (end > val_start).then_some((val_start, end))
        }
    }
}

fn find_jsonc_object_field_value(
    s: &str,
    obj_start: usize,
    obj_end: usize,
    target_key: &str,
    case_insensitive: bool,
) -> Option<(usize, usize)> {
    if !s.get(obj_start..obj_end)?.starts_with('{') {
        return None;
    }
    let mut pos = obj_start + 1;
    while pos < obj_end {
        pos = skip_jsonc_ws_and_comments(s, pos);
        if pos >= obj_end {
            return None;
        }
        if s[pos..obj_end].starts_with('}') {
            return None;
        }
        if s[pos..obj_end].starts_with(',') {
            pos += 1;
            continue;
        }
        let (key_end, key) = scan_jsonc_string(s, pos)?;
        pos = skip_jsonc_ws_and_comments(s, key_end);
        if !s.get(pos..obj_end)?.starts_with(':') {
            return None;
        }
        pos += 1;
        let (val_start, val_end) = scan_jsonc_value_span(s, pos)?;
        let matches = if case_insensitive {
            key.eq_ignore_ascii_case(target_key)
        } else {
            key == target_key
        };
        if matches {
            return Some((val_start, val_end));
        }
        pos = val_end;
    }
    None
}

fn splice_opencode_kiroku_env_in_place(raw: &str, agent_id: &str, budget: &str) -> Option<String> {
    let (root_s, root_e) = scan_jsonc_value_span(raw, 0)?;
    let kiroku_span = if let Some((mcp_s, mcp_e)) =
        find_jsonc_object_field_value(raw, root_s, root_e, "mcp", false)
    {
        if let Some((srvs_s, srvs_e)) =
            find_jsonc_object_field_value(raw, mcp_s, mcp_e, "servers", false)
        {
            find_jsonc_object_field_value(raw, srvs_s, srvs_e, "kiroku", true)
        } else {
            find_jsonc_object_field_value(raw, mcp_s, mcp_e, "kiroku", true)
        }
    } else if let Some((ms_s, ms_e)) =
        find_jsonc_object_field_value(raw, root_s, root_e, "mcpServers", false)
    {
        find_jsonc_object_field_value(raw, ms_s, ms_e, "kiroku", true)
    } else {
        None
    }?;
    let (k_s, k_e) = kiroku_span;
    let (env_s, env_e) = find_jsonc_object_field_value(raw, k_s, k_e, "environment", false)
        .or_else(|| find_jsonc_object_field_value(raw, k_s, k_e, "env", false))?;
    let agent_span = find_jsonc_object_field_value(raw, env_s, env_e, "KIROKU_AGENT_ID", false)?;
    let budget_span =
        find_jsonc_object_field_value(raw, env_s, env_e, "KIROKU_BRIEF_BUDGET", false)?;
    let agent_json = serde_json::to_string(agent_id).ok()?;
    let budget_json = serde_json::to_string(budget).ok()?;

    let mut edits = vec![(agent_span, agent_json), (budget_span, budget_json)];
    edits.sort_by_key(|a| std::cmp::Reverse(a.0.0));
    if edits[0].0.0 < edits[1].0.1 {
        return None;
    }
    let mut out = raw.to_string();
    for ((start, end), repl) in edits {
        out.replace_range(start..end, &repl);
    }
    // Verify the spliced document remains valid JSONC.
    let cleaned = strip_jsonc_comments_and_trailing_commas(&out);
    serde_json::from_str::<serde_json::Value>(&cleaned).ok()?;
    Some(out)
}

fn has_model_hint_token(model: &str, token: &str) -> bool {
    model
        .split(|c: char| !c.is_ascii_alphanumeric())
        .any(|part| part == token)
}

fn infer_lineage_from_model_hint(raw: &str) -> Option<&'static str> {
    let m = raw.trim().to_ascii_lowercase();
    if m.is_empty() {
        return None;
    }
    // Antigravity internal codenames (clamped strictly to Antigravity later)
    if has_model_hint_token(&m, "neon") {
        Some("neon")
    } else if has_model_hint_token(&m, "helium") {
        Some("helium")
    } else if has_model_hint_token(&m, "titanium") {
        Some("titanium")
    } else if has_model_hint_token(&m, "carbon") {
        Some("carbon")
    } else if has_model_hint_token(&m, "argon") {
        Some("argon")
    } else if has_model_hint_token(&m, "hydrogen") {
        Some("hydrogen")
    } else if m.contains("gemini") {
        Some("gemini")
    // OpenCode / SubQ / Qwen / open-weights families
    } else if m.contains("savant") {
        Some("savant")
    } else if m.contains("qwen") {
        Some("qwen")
    } else if m.contains("deepseek") {
        Some("deepseek")
    } else if m.contains("llama") {
        Some("llama")
    } else if has_model_hint_token(&m, "kimi") {
        Some("kimi")
    } else if has_model_hint_token(&m, "glm") {
        Some("glm")
    } else if m.contains("mistral") {
        Some("mistral")
    } else if m.contains("minimax") {
        Some("minimax")
    // Claude family
    } else if has_model_hint_token(&m, "mythos") || has_model_hint_token(&m, "fable") {
        Some("mythos")
    } else if has_model_hint_token(&m, "opus") {
        Some("opus")
    } else if has_model_hint_token(&m, "sonnet") {
        Some("sonnet")
    } else if has_model_hint_token(&m, "haiku") {
        Some("haiku")
    } else if m.contains("claude") || m.contains("anthropic") {
        Some("claude")
    // OpenAI / Codex family
    } else if has_model_hint_token(&m, "astra") {
        Some("astra")
    } else if has_model_hint_token(&m, "sol") {
        Some("sol")
    } else if has_model_hint_token(&m, "terra") {
        Some("terra")
    } else if has_model_hint_token(&m, "luna") {
        Some("luna")
    } else if m.contains("codex") {
        Some("codex")
    } else if m.contains("gpt") || m.contains("openai") {
        Some("openai")
    // Grok
    } else if m.contains("grok") {
        Some("grok")
    } else {
        None
    }
}

fn probe_opencode_config_lineages(
    cfg_path: &Path,
    aliases: &HashMap<String, String>,
) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |cand: &str| {
        let norm = cand.trim().to_ascii_lowercase();
        if !norm.is_empty() && !out.iter().any(|existing: &String| existing == &norm) {
            out.push(norm);
        }
    };
    let resolve_model = |raw: &str| -> Option<String> {
        let low = raw.trim().to_ascii_lowercase();
        if let Some(mapped) = aliases.get(&low) {
            return Some(mapped.clone());
        }
        infer_lineage_from_model_hint(&low).map(str::to_string)
    };
    let Ok(raw) = std::fs::read_to_string(cfg_path) else {
        return out;
    };
    let clean = strip_jsonc_comments_and_trailing_commas(&raw);
    let Ok(val) = serde_json::from_str::<serde_json::Value>(&clean) else {
        return out;
    };
    for key in ["model", "small_model"] {
        if let Some(m) = val.get(key).and_then(|v| v.as_str())
            && let Some(lin) = resolve_model(m)
        {
            push_unique(&lin);
        }
    }
    for prov_container in ["providers", "provider"] {
        if let Some(obj) = val.get(prov_container).and_then(|v| v.as_object()) {
            let mut prov_keys: Vec<&String> = obj.keys().collect();
            prov_keys.sort();
            for pk in prov_keys {
                let mut matched_in_provider = false;
                if let Some(models) = obj
                    .get(pk)
                    .and_then(|p| p.get("models"))
                    .and_then(|m| m.as_object())
                {
                    let mut model_keys: Vec<&String> = models.keys().collect();
                    model_keys.sort();
                    for mk in model_keys {
                        let combined = format!("{pk}/{mk}");
                        // User-defined [aliases] ALWAYS take priority over hardcoded model heuristics!
                        if let Some(lin) = resolve_model(&combined).or_else(|| resolve_model(mk)) {
                            push_unique(&lin);
                            matched_in_provider = true;
                        }
                    }
                }
                if !matched_in_provider && let Some(lin) = resolve_model(pk) {
                    push_unique(&lin);
                }
            }
        }
    }
    out
}

fn probe_hermes_profile_lineages(home: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let profiles_dir = home.join(".hermes").join("profiles");
    let Ok(rd) = std::fs::read_dir(&profiles_dir) else {
        return out;
    };
    let mut entries: Vec<(String, PathBuf)> = rd
        .flatten()
        .filter_map(|ent| {
            let path = ent.path();
            if !path.is_dir() {
                return None;
            }
            let name = ent
                .file_name()
                .to_string_lossy()
                .trim()
                .to_ascii_lowercase();
            if name.is_empty() || name.starts_with('.') {
                return None;
            }
            let is_real_profile = path.join("kiroku").join("config.json").is_file()
                || path.join("config.yaml").is_file()
                || path.join("profile.yaml").is_file();
            if !is_real_profile {
                return None;
            }
            Some((name, path))
        })
        .collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));

    for (name, path) in entries {
        if let Some((Some(ag), _)) =
            read_hermes_kiroku_budget(&path.join("kiroku").join("config.json"))
        {
            if !out.iter().any(|x| x == &ag) {
                out.push(ag);
            }
        } else if !out.iter().any(|x| x == &name) {
            out.push(name);
        }
    }
    out
}

fn lineage_default_owner(lineage: &str) -> Option<String> {
    let low = lineage.trim().to_ascii_lowercase();
    let head = lineage_head_token(&low);
    let raw = match head {
        "fable" => Some("claude"),
        "terra" | "luna" | "openai" => Some("codex"),
        other => default_harness_for_agent(&low).or_else(|| default_harness_for_agent(other)),
    };
    raw.map(canonical_harness_slug)
}

fn is_lineage_compatible_with_harness(
    target_canon: &str,
    lineage: &str,
    roster: &AgentRosterDb,
    explicitly_configured_on_target: bool,
) -> bool {
    let norm = lineage.trim().to_ascii_lowercase();
    if norm.is_empty() || matches!(norm.as_str(), "group" | "user" | "raw_index") {
        return false;
    }
    if norm == "default" {
        return true;
    }
    // Strict clamp: Antigravity-exclusive internal codenames never belong on other harnesses.
    if is_agy_exclusive_lineage(&norm) {
        return target_canon == "agy";
    }
    if is_orchestrator_harness(target_canon) {
        return false;
    }

    let def_owner = lineage_default_owner(&norm);
    let db_owner = roster
        .inferred_harnesses
        .get(&norm)
        .map(|h| canonical_harness_slug(h));

    if is_multi_provider_harness(target_canon) {
        if explicitly_configured_on_target {
            // Hermes-specific profile names still don't belong on non-Hermes harnesses unless observed there.
            if target_canon != "hermes"
                && def_owner.as_deref() == Some("hermes")
                && db_owner.as_deref() != Some(target_canon)
            {
                return false;
            }
            return true;
        }
        if let Some(ref db_h) = db_owner {
            if db_h != target_canon {
                return false;
            }
            return true;
        }
        if let Some(ref def_h) = def_owner
            && def_h != target_canon
        {
            return false;
        }
        return true;
    }

    // Single-vendor proprietary harnesses (`agy`, `claude`, `codex`, `grok`).
    if let Some(ref def_h) = def_owner
        && def_h != target_canon
    {
        return false;
    }
    if let Some(ref db_h) = db_owner
        && db_h != target_canon
        && def_owner.as_deref() != Some(target_canon)
    {
        return false;
    }
    true
}

fn harness_default_lineages(target_canon: &str) -> &'static [&'static str] {
    match target_canon {
        "claude" => &["claude", "opus", "sonnet", "haiku"],
        "agy" => &["gemini"],
        "codex" => &["codex"],
        "grok" => &["grok"],
        "hermes" => &["hermes"],
        _ => &[],
    }
}

#[allow(clippy::too_many_arguments)]
fn probe_available_lineages_for_harness(
    slug: &str,
    cfg_path: &Path,
    home: &Path,
    wired_agent_id: Option<&str>,
    agent_budgets: &HashMap<String, i64>,
    roster: &AgentRosterDb,
    aliases: &HashMap<String, String>,
    sleep_agents: &[(String, String)],
) -> Vec<String> {
    let target_canon = canonical_harness_slug(slug);
    let resolve_alias = |raw: &str| -> String {
        let low = raw.trim().to_ascii_lowercase();
        aliases.get(&low).cloned().unwrap_or(low)
    };
    let mut out: Vec<String> = Vec::new();
    let mut push_if_valid = |cand: &str, explicit: bool| {
        let norm = resolve_alias(cand);
        if is_lineage_compatible_with_harness(&target_canon, &norm, roster, explicit)
            && !out.iter().any(|existing| existing == &norm)
        {
            out.push(norm);
        }
    };

    // 1. Live wired_agent_id first if compatible with this harness.
    if let Some(wired) = wired_agent_id {
        push_if_valid(wired, true);
    }

    // 2. Explicit [[sleep.agents]] mappings assigned to this harness in config.toml.
    for (ag, h) in sleep_agents {
        if canonical_harness_slug(h) == target_canon {
            push_if_valid(ag, true);
        }
    }

    // 3. Per-agent wired budgets on this harness (deterministic order; defer "default" to end).
    let mut budget_keys: Vec<&String> = agent_budgets.keys().collect();
    budget_keys.sort();
    for k in budget_keys {
        if !k.eq_ignore_ascii_case("default") {
            push_if_valid(k, true);
        }
    }

    // 4. Disk-probed harness config (OpenCode providers/models with [aliases]-first priority, Hermes profiles).
    if target_canon == "opencode" {
        for lin in probe_opencode_config_lineages(cfg_path, aliases) {
            push_if_valid(&lin, true);
        }
    } else if target_canon == "hermes" && !home.as_os_str().is_empty() {
        for lin in probe_hermes_profile_lineages(home) {
            push_if_valid(&lin, true);
        }
    }

    // 4b. Explicit [aliases] entries whose model/alias key belongs to this harness
    //     (supports version-split lineages like `"claude-opus-5-5" = "opus-5-5"` and custom names!).
    let mut alias_targets: Vec<String> = aliases
        .iter()
        .filter_map(|(k, v)| {
            if infer_harness_from_alias_key(k) == Some(target_canon.as_str()) {
                Some(v.trim().to_ascii_lowercase())
            } else {
                None
            }
        })
        .collect();
    alias_targets.sort();
    for ag in alias_targets {
        push_if_valid(&ag, true);
    }

    // 5. DB-observed lineages whose inferred_harnesses matches this harness.
    let mut db_matched: Vec<String> = roster
        .inferred_harnesses
        .iter()
        .filter_map(|(ag, h)| {
            if canonical_harness_slug(h) == target_canon {
                Some(ag.trim().to_ascii_lowercase())
            } else {
                None
            }
        })
        .collect();
    db_matched.sort();
    for ag in db_matched {
        push_if_valid(&ag, false);
    }

    // 6. DB-known lineages (from episodes/core_memory) whose family default belongs to this harness.
    let mut db_family: Vec<String> = roster
        .agent_ids
        .iter()
        .filter_map(|ag| {
            let norm = resolve_alias(ag);
            if lineage_default_owner(&norm).as_deref() == Some(target_canon.as_str()) {
                Some(norm)
            } else {
                None
            }
        })
        .collect();
    db_family.sort();
    for ag in db_family {
        push_if_valid(&ag, false);
    }

    drop(push_if_valid);

    // 7. Fall back to stock harness defaults ONLY when no configured/observed lineages exist yet
    //    (prevents phantom unmapped names like `haiku`/`claude`/`gemini` cluttering real rosters!).
    if out.is_empty() {
        for def in harness_default_lineages(&target_canon) {
            let norm = resolve_alias(def);
            if is_lineage_compatible_with_harness(&target_canon, &norm, roster, false)
                && !out.iter().any(|existing| existing == &norm)
            {
                out.push(norm);
            }
        }
    }

    // 8. Only emit "default" if the harness has ZERO configured/probed lineages yet
    //    (each harness's default lineage must be one of its own available models, never an incompatible global fallback!).
    if out.is_empty() {
        out.push("default".to_string());
    }

    out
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

fn find_existing_ort_dylib(data_dir: &Path) -> Option<PathBuf> {
    let home = user_home_dir();
    if let Ok(raw) = std::env::var("ORT_DYLIB_PATH")
        && !raw.trim().is_empty()
    {
        let p = expand_tilde_path(raw.trim(), home.as_deref());
        if p.is_file() {
            return Some(p);
        }
    }
    let lib_name = if cfg!(target_os = "macos") {
        "libonnxruntime.dylib"
    } else if cfg!(target_os = "windows") {
        "onnxruntime.dll"
    } else {
        "libonnxruntime.so"
    };
    let mut candidates: Vec<PathBuf> = vec![data_dir.join("lib").join(lib_name)];
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        candidates.push(parent.join("lib").join(lib_name));
    }
    if let Some(bin) = locate_kiroku_binary(data_dir)
        && let Some(parent) = bin.parent()
    {
        candidates.push(parent.join("lib").join(lib_name));
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME")
        && !xdg.trim().is_empty()
    {
        candidates.push(
            expand_tilde_path(xdg.trim(), home.as_deref())
                .join("kiroku")
                .join("lib")
                .join(lib_name),
        );
    }
    if cfg!(windows)
        && let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty())
    {
        candidates.push(
            PathBuf::from(local)
                .join("kiroku")
                .join("lib")
                .join(lib_name),
        );
    }
    if let Some(ref h) = home {
        candidates.push(
            h.join(".local")
                .join("share")
                .join("kiroku")
                .join("lib")
                .join(lib_name),
        );
        candidates.push(h.join("Kiroku").join("data").join("lib").join(lib_name));
    }
    for sys_dir in [
        "/opt/homebrew/lib",
        "/usr/local/lib",
        "/usr/lib/x86_64-linux-gnu",
        "/usr/lib/aarch64-linux-gnu",
        "/usr/lib",
    ] {
        candidates.push(Path::new(sys_dir).join(lib_name));
    }
    candidates.into_iter().find(|p| p.is_file())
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
        for rig in ["helium", "titanium", "carbon", "argon", "hydrogen"] {
            assert_eq!(default_harness_for_agent(rig), Some("agy"));
        }

        let dir = temp_dir("avatars");
        std::fs::create_dir_all(dir.join("avatars")).unwrap();
        let db = dir.join("chronicle.db");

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

        // Works cleanly even when the daemon is offline (graceful fallback to config + local avatars).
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

    #[test]
    fn test_embedder_catalog_disk_detection_and_allowlist() {
        let dir = temp_dir("embedder_cat");
        let db = dir.join("chronicle.db");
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
                    timeout_secs: None,
                    timeout_mode: None,
                    pass2_timeout_secs: None,
                    pass2_timeout_mode: None,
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
        std::fs::write(&db, b"placeholder").unwrap();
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
            find_expected_sha256(sums, "Kiroku-Chronicle_1.6.0_aarch64.dmg")
                .ok()
                .as_deref(),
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

        // Custom unlisted MCP JSON merge rejects paths outside $HOME and preserves existing servers cleanly inside home
        let custom_cfg = dir.join("windsurf_mcp.json");
        std::fs::write(
            &custom_cfg,
            r#"{"mcpServers":{"other":{"command":"echo","args":["hi"]}}}"#,
        )
        .unwrap();
        if let Some(real_home) = user_home_dir()
            && !std::fs::canonicalize(&dir)
                .unwrap_or_else(|_| dir.clone())
                .starts_with(
                    std::fs::canonicalize(&real_home).unwrap_or_else(|_| real_home.clone()),
                )
        {
            assert!(
                store
                    .apply_custom_mcp_json(&CustomMcpApplyRequest {
                        config_path: Some(custom_cfg.to_string_lossy().to_string()),
                        container_key: "mcpServers".into(),
                        agent_id: "neon".into(),
                        budget: 16384,
                        extra_transcript_dir: None,
                    })
                    .is_err(),
                "custom MCP path outside $HOME must be rejected"
            );
        }
        let res = store
            .apply_custom_mcp_json_with_home(
                &CustomMcpApplyRequest {
                    config_path: Some(custom_cfg.to_string_lossy().to_string()),
                    container_key: "mcpServers".into(),
                    agent_id: "neon".into(),
                    budget: 16384,
                    extra_transcript_dir: None,
                },
                Some(&dir),
            )
            .unwrap();
        assert!(res.ok);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&custom_cfg).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            let bak = custom_cfg.with_extension("json.kiroku.bak");
            let bak_mode = std::fs::metadata(&bak).unwrap().permissions().mode() & 0o777;
            assert_eq!(bak_mode, 0o600);
        }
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

    #[cfg(unix)]
    #[test]
    fn test_daemon_rpc_unix_socket_end_to_end_and_error_handling() {
        use std::io::{BufRead, BufReader, Write as _};
        use std::os::unix::net::UnixListener;
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;

        // Keep path short so Unix sun_path fits well inside macOS's 104-byte limit.
        let dir = std::env::temp_dir().join(format!(
            "krpc-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(dir.join("avatars")).unwrap();
        let db_path = dir.join("chronicle.db");
        let sock_path = dir.join("kiroku.sock");

        // 1. Offline daemon returns a clear error for RPC reads while setup/identities degrade gracefully.
        let store = DesktopStore::new(db_path.clone());
        let offline_err = store.overview().unwrap_err().to_string();
        assert!(
            offline_err.contains("offline"),
            "unexpected offline error: {offline_err}"
        );
        let offline_setup = store.setup_status().unwrap();
        assert!(!offline_setup.db_exists);
        assert_eq!(offline_setup.episodes, 0);
        assert_eq!(offline_setup.raw_turns, 0);
        assert!(store.agent_identities().unwrap().is_empty());

        // Seed config override + local avatar PNG to test merge precedence with daemon roster.
        std::fs::write(
            dir.join("config.toml"),
            r#"
[[sleep.agents]]
agent_id = "alpha"
harness = "claude"
"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("avatars/alpha.png"),
            [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x01, 0x02],
        )
        .unwrap();

        // 2. Spin up a real Unix-domain mock daemon verified via getpeereid / SO_PEERCRED.
        let listener = UnixListener::bind(&sock_path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);
        let db_display = db_path.display().to_string();

        let server = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let mut writer = stream.try_clone().unwrap();
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            continue;
                        }
                        let env: serde_json::Value = serde_json::from_str(&line).unwrap();
                        let req = env.get("request").unwrap();
                        let id = req.get("id").cloned().unwrap_or(serde_json::json!(1));
                        let method = req["method"].as_str().unwrap_or("");
                        let params = req.get("params").cloned().unwrap_or(serde_json::json!({}));

                        let rpc_resp = match method {
                            "daemon/version" => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": { "version": "1.5.0", "pid": 42424 }
                            }),
                            "chronicle/overview" => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "db_path": db_display,
                                    "db_size_bytes": 1048576,
                                    "db_size_mb": 1.0,
                                    "episodes": 12,
                                    "chapters": 3,
                                    "facts_active": 7,
                                    "facts_total": 9,
                                    "raw_turns": 150,
                                    "causal_links": 18,
                                    "core_sections": 4,
                                    "chain_scopes": 2,
                                    "latest_chain_head": "abcdef0123",
                                    "latest_chain_algo": "hmac-sha256",
                                    "latest_occurred_at": "2026-12-25T01:00:00Z",
                                    "earliest_date": "2026-12-01",
                                    "latest_date": "2026-12-25",
                                    "lineages": [{
                                        "agent_id": "alpha",
                                        "display_name": "Alpha",
                                        "episodes": 12,
                                        "chapters": 3,
                                        "pct": 100.0
                                    }],
                                    "daily_activity": [],
                                    "rss_mb": 0.0,
                                    "has_rigor_schema": true,
                                    "rigor_tagged_count": 5,
                                    "rigor_open_cues": 1,
                                    "known_categories": ["engineering"],
                                    "known_projects": ["kiroku"]
                                }
                            }),
                            "chronicle/list_episodes" => {
                                assert_eq!(params["author"], "alpha");
                                assert_eq!(params["category"], "engineering");
                                assert_eq!(params["epistemic_status"], "confirmed");
                                assert_eq!(params["query"], "rpc");
                                assert_eq!(params["limit"], 25);
                                assert_eq!(params["offset"], 5);
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": [{
                                        "id": "ep-1",
                                        "occurred_at": "2026-12-25T01:00:00Z",
                                        "local_date": "2026-12-25",
                                        "title": "Zero-SQLite RPC",
                                        "narrative": "Routed every read over daemon IPC.",
                                        "snippet": "Routed every read over daemon IPC.",
                                        "author_agent": "alpha",
                                        "category": "engineering",
                                        "significance": "high",
                                        "mood": null,
                                        "pinned": true,
                                        "tags": ["ipc"],
                                        "people": [],
                                        "projects": ["kiroku"],
                                        "link_count": 2,
                                        "epistemic_status": "confirmed",
                                        "investigation_status": "active",
                                        "evidence_basis": "observed_directly",
                                        "evidence_ref": "test:rpc",
                                        "rival_refutation": null,
                                        "reconsider_if": null
                                    }]
                                })
                            }
                            "chronicle/search" => {
                                assert_eq!(params["query"], "ipc");
                                assert_eq!(params["kind"], "episode");
                                assert_eq!(params["limit"], 10);
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": {
                                        "query": "ipc",
                                        "total": 1,
                                        "counts": { "episode": 1, "chapter": 0, "fact": 0, "core": 0, "raw": 0 },
                                        "hits": [{
                                            "kind": "episode",
                                            "id": "ep-1",
                                            "title": "Zero-SQLite RPC",
                                            "excerpt": "Routed every read over daemon IPC.",
                                            "author_agent": "alpha",
                                            "date": "2026-12-25",
                                            "occurred_at": "2026-12-25T01:00:00Z",
                                            "meta": "engineering",
                                            "score": 160
                                        }]
                                    }
                                })
                            }
                            "chronicle/raw_turn_content" => {
                                assert_eq!(params["id"], "raw-99");
                                serde_json::json!({
                                    "jsonrpc": "2.0",
                                    "id": id,
                                    "result": { "content": "full decompressed transcript turn" }
                                })
                            }
                            "chronicle/ops_db_snapshot" => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "integrity_heads": [{
                                        "scope": "alpha",
                                        "head_seq": 42,
                                        "head_hash": "deadbeef01",
                                        "algo": "hmac-sha256",
                                        "updated_at": "2026-12-25T01:00:00Z",
                                        "pending_sessions": 3,
                                        "unconsolidated_episodes": 2
                                    }],
                                    "backlog": [{
                                        "agent_id": "alpha",
                                        "pending_sessions": 3,
                                        "unconsolidated_episodes": 2
                                    }],
                                    "schema_version": 5,
                                    "db_size_bytes": 1048576,
                                    "pending_sessions_hint": 3,
                                    "unconsolidated_episodes_hint": 2,
                                    "activity_30d": [{
                                        "date": "2026-12-25",
                                        "total": 4,
                                        "by_lineage": { "alpha": 4 }
                                    }]
                                }
                            }),
                            "chronicle/agent_roster_db" => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "agent_ids": ["alpha", "beta"],
                                    "inferred_harnesses": {
                                        "alpha": "codex",
                                        "beta": "hermes"
                                    },
                                    "inferred_profiles": {
                                        "beta": "scout"
                                    }
                                }
                            }),
                            "chronicle/setup_db_probe" => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "result": {
                                    "db_exists": true,
                                    "episodes": 12,
                                    "raw_turns": 150
                                }
                            }),
                            "chronicle/unimplemented_method" => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": { "code": -32601, "message": "unknown method" }
                            }),
                            "chronicle/boom" => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": { "code": -32000, "message": "simulated backend failure" }
                            }),
                            other => serde_json::json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": { "code": -32601, "message": format!("unexpected method: {other}") }
                            }),
                        };
                        let wrapped = serde_json::json!({ "response": rpc_resp });
                        let _ = writeln!(writer, "{wrapped}");
                        let _ = writer.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        // Exercise DesktopStore methods over the verified Unix socket!
        let ov = store.overview().unwrap();
        assert_eq!(ov.episodes, 12);
        assert_eq!(ov.latest_chain_head, "abcdef0123");
        assert!(ov.has_rigor_schema);
        assert_eq!(ov.known_projects, vec!["kiroku"]);

        let eps = store
            .list_episodes(
                Some("rpc"),
                Some("alpha"),
                Some("engineering"),
                Some("confirmed"),
                25,
                5,
            )
            .unwrap();
        assert_eq!(eps.len(), 1);
        assert_eq!(eps[0].id, "ep-1");
        assert!(eps[0].pinned);

        let search = store.spotlight_search("ipc", Some("episode"), 10).unwrap();
        assert_eq!(search.total, 1);
        assert_eq!(search.hits[0].id, "ep-1");

        assert_eq!(
            store.raw_turn_content("raw-99").unwrap(),
            "full decompressed transcript turn"
        );

        let ops = store.ops_snapshot().unwrap();
        assert_eq!(ops.schema_version, 5);
        assert!(ops.daemon_socket_present);
        assert_eq!(ops.daemon_pid.as_deref(), Some("42424"));
        assert_eq!(ops.pending_sessions_hint, 3);
        assert_eq!(ops.unconsolidated_episodes_hint, 2);
        assert_eq!(ops.integrity_heads.len(), 1);
        assert_eq!(ops.integrity_heads[0].pending_sessions, 3);
        assert_eq!(ops.activity_30d.len(), 1);
        for h in &ops.harnesses {
            assert!(
                !h.sample_snippet.contains("--agent-id neon")
                    && !h.sample_snippet.contains("--agent-id astra"),
                "personal crew name leaked in harness snippet: {}",
                h.sample_snippet
            );
        }

        let ids = store.agent_identities().unwrap();
        let alpha = ids.iter().find(|a| a.agent_id == "alpha").unwrap();
        // Explicit config.toml harness ("claude") wins over daemon-inferred ("codex").
        assert_eq!(alpha.harness.as_deref(), Some("claude"));
        assert_eq!(alpha.avatar_source.as_deref(), Some("kiroku_avatars"));
        let beta = ids.iter().find(|a| a.agent_id == "beta").unwrap();
        assert_eq!(beta.harness.as_deref(), Some("hermes"));
        assert_eq!(beta.profile.as_deref(), Some("scout"));

        let st = store.setup_status().unwrap();
        assert!(st.db_exists);
        assert_eq!(st.episodes, 12);
        assert_eq!(st.raw_turns, 150);

        // Error propagation: -32601 old-daemon hint + -32000 server error.
        let err_old = store
            .daemon_rpc("chronicle/unimplemented_method", serde_json::json!({}))
            .unwrap_err()
            .to_string();
        assert!(
            err_old.contains("upgrade/restart daemon to v1.5+"),
            "missing v1.5+ hint: {err_old}"
        );
        let err_srv = store
            .daemon_rpc("chronicle/boom", serde_json::json!({}))
            .unwrap_err()
            .to_string();
        assert!(
            err_srv.contains("-32000") && err_srv.contains("simulated backend failure"),
            "unexpected server error: {err_srv}"
        );

        stop.store(true, Ordering::SeqCst);
        let _ = server.join();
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

    #[test]
    fn test_select_existing_db_candidate_precedence() {
        let root = temp_dir("db_precedence");
        let stale_xdg = root.join("xdg");
        let real_portable = root.join("portable");
        std::fs::create_dir_all(&stale_xdg).unwrap();
        std::fs::create_dir_all(&real_portable).unwrap();

        let stale_legacy = stale_xdg.join("kiroku.db");
        let real_chronicle = real_portable.join("chronicle.db");
        std::fs::write(&stale_legacy, b"stale").unwrap();
        std::fs::write(&real_chronicle, b"real").unwrap();

        // Canonical `chronicle.db` beats unconfigured legacy `kiroku.db` even when listed later
        let picked =
            select_existing_db_candidate(&[stale_legacy.clone(), real_chronicle.clone()], None)
                .expect("should select candidate");
        assert_eq!(picked, real_chronicle);

        // Configured directory (`config.toml`) beats unconfigured canonical DB
        std::fs::write(stale_xdg.join("config.toml"), b"[defaults]\n").unwrap();
        let stale_chronicle = stale_xdg.join("chronicle.db");
        std::fs::write(&stale_chronicle, b"configured").unwrap();
        let picked2 =
            select_existing_db_candidate(&[real_chronicle.clone(), stale_chronicle.clone()], None)
                .expect("should prefer configured dir");
        assert_eq!(picked2, stale_chronicle);

        // Empty list returns None (falls back to canonical default_target for fresh install)
        assert!(select_existing_db_candidate(&[root.join("missing.db")], None).is_none());

        #[cfg(unix)]
        {
            use std::os::unix::io::AsRawFd;
            let lock_file = std::fs::OpenOptions::new()
                .create(true)
                .truncate(false)
                .read(true)
                .write(true)
                .open(real_portable.join(".daemon.lock"))
                .unwrap();
            assert!(!daemon_lock_is_held(&real_portable));
            let rc = unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            assert_eq!(rc, 0);
            assert!(daemon_lock_is_held(&real_portable));
            unsafe { libc::flock(lock_file.as_raw_fd(), libc::LOCK_UN) };
            drop(lock_file);
            assert!(!daemon_lock_is_held(&real_portable));
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_probe_available_lineages_per_harness_clamping() {
        let root = temp_dir("harness_lineages");
        let opencode_cfg = root.join("opencode.jsonc");
        std::fs::write(
            &opencode_cfg,
            r#"{
              // Active OpenCode config with inline comments & trailing commas
              "model": "subq/subq-savant-1.4",
              "providers": {
                "subq": {
                  "settings": { "baseURL": "https://api.subq.ai/v1" },
                  "models": {
                    "subq-savant-1.4": {},
                    "subq-savant-latest": {},
                  },
                },
                "qwen4": {
                  "models": {
                    "qwen4-cyber": {},
                  },
                },
              },
            }"#,
        )
        .unwrap();

        // Populate fake Hermes profiles (real + empty soak + hidden .deleted)
        let hermes_profiles = root.join(".hermes").join("profiles");
        std::fs::create_dir_all(hermes_profiles.join("leona").join("kiroku")).unwrap();
        std::fs::write(
            hermes_profiles
                .join("leona")
                .join("kiroku")
                .join("config.json"),
            r#"{"agent_id": "leona", "brief_budget": 32768}"#,
        )
        .unwrap();
        std::fs::create_dir_all(hermes_profiles.join("nell")).unwrap();
        std::fs::write(
            hermes_profiles.join("nell").join("config.yaml"),
            "model: x\n",
        )
        .unwrap();
        std::fs::create_dir_all(hermes_profiles.join(".deleted")).unwrap();
        std::fs::write(
            hermes_profiles.join(".deleted").join("config.yaml"),
            "deleted: true\n",
        )
        .unwrap();
        std::fs::create_dir_all(hermes_profiles.join("hmsoak-empty-1")).unwrap();

        let roster = AgentRosterDb {
            agent_ids: vec![
                "neon".into(),
                "helium".into(),
                "carbon".into(),
                "opus".into(),
                "mythos".into(),
                "astra".into(),
                "grok".into(),
                "savant".into(),
                "leona".into(),
                "group".into(),
                "user".into(),
                "raw_index".into(),
            ],
            inferred_harnesses: HashMap::from([
                ("neon".into(), "agy".into()),
                ("helium".into(), "antigravity".into()),
                ("carbon".into(), "agy".into()),
                ("opus".into(), "claude".into()),
                ("mythos".into(), "claude-code".into()),
                ("astra".into(), "codex".into()),
                ("grok".into(), "grok".into()),
                ("savant".into(), "open-code".into()),
                ("leona".into(), "hermes-agent".into()),
            ]),
            inferred_profiles: HashMap::from([("leona".into(), "leona".into())]),
        };

        let aliases = HashMap::from([
            ("claude".to_string(), "mythos".to_string()),
            ("gemini".to_string(), "neon".to_string()),
            ("opencode".to_string(), "savant".to_string()),
        ]);
        let sleep_agents = vec![
            ("neon".to_string(), "agy".to_string()),
            ("opus".to_string(), "claude".to_string()),
            ("mythos".to_string(), "claude".to_string()),
        ];

        // 1. OpenCode resolves to savant + qwen (NO bogus global `default`) and NEVER lists neon/helium/carbon/opus/astra/leona
        let oc = probe_available_lineages_for_harness(
            "opencode",
            &opencode_cfg,
            &root,
            Some("savant"),
            &HashMap::new(),
            &roster,
            &aliases,
            &sleep_agents,
        );
        assert_eq!(oc, vec!["savant", "qwen"]);
        for forbidden in [
            "neon", "helium", "carbon", "opus", "mythos", "astra", "leona", "group", "user",
            "default",
        ] {
            assert!(
                !oc.iter().any(|x| x == forbidden),
                "opencode must NOT contain {forbidden}, got: {oc:?}"
            );
        }

        // 2. Strict clamp: even if someone mis-wired `KIROKU_AGENT_ID=neon` or versioned `neon-4-5` into other harnesses,
        //    Antigravity-exclusive codenames are STILL excluded!
        for slug in [
            "opencode",
            "open-code",
            "claude",
            "claude-code",
            "codex",
            "grok",
            "cursor",
            "omp",
            "pi",
            "hermes",
            "hermes-agent",
        ] {
            let list = probe_available_lineages_for_harness(
                slug,
                &opencode_cfg,
                &root,
                Some("neon-4-5"),
                &HashMap::from([("neon".to_string(), 8192)]),
                &roster,
                &aliases,
                &sleep_agents,
            );
            assert!(
                !list
                    .iter()
                    .any(|x| { x == "neon" || x == "neon-4-5" || x == "helium" || x == "carbon" }),
                "harness {slug} must strictly exclude Antigravity codenames, got: {list:?}"
            );
        }

        // 3. Antigravity (`antigravity` / `agy`) includes real mapped neon/helium/carbon and omits phantom stock `gemini` & `default`
        let agy = probe_available_lineages_for_harness(
            "antigravity",
            &root.join("missing.json"),
            &root,
            Some("neon"),
            &HashMap::new(),
            &roster,
            &aliases,
            &sleep_agents,
        );
        assert_eq!(agy[0], "neon");
        assert!(agy.contains(&"helium".to_string()));
        assert!(agy.contains(&"carbon".to_string()));
        assert!(!agy.contains(&"gemini".to_string()));
        assert!(!agy.contains(&"default".to_string()));
        assert!(!agy.contains(&"opus".to_string()));
        assert!(!agy.contains(&"savant".to_string()));

        // 4. Claude Code puts wired `mythos` first, includes DB/sleep `opus`, and omits phantom `haiku`/`claude`/`default`
        let cc = probe_available_lineages_for_harness(
            "claude-code",
            &root.join("missing.json"),
            &root,
            Some("mythos"),
            &HashMap::new(),
            &roster,
            &aliases,
            &sleep_agents,
        );
        assert_eq!(cc, vec!["mythos", "opus"]);

        // 4b. Version-split lineages (`opus-5-5`, `opus-5-6`) and custom alias names (`minerva`) resolve cleanly from [aliases]!
        let split_aliases = HashMap::from([
            ("claude-opus-5-5".to_string(), "opus-5-5".to_string()),
            ("claude-opus-5-6".to_string(), "opus-5-6".to_string()),
            ("claude-sonnet-5-1".to_string(), "minerva".to_string()),
            ("qwen4/qwen4-cyber".to_string(), "nei-chan".to_string()),
        ]);
        let cc_split = probe_available_lineages_for_harness(
            "claude",
            &root.join("missing.json"),
            &root,
            None,
            &HashMap::new(),
            &AgentRosterDb::default(),
            &split_aliases,
            &[],
        );
        assert_eq!(cc_split, vec!["minerva", "opus-5-5", "opus-5-6"]);
        // OpenCode honors [aliases] BEFORE hardcoded model heuristics (`qwen4/qwen4-cyber` -> `nei-chan`!)
        let oc_split = probe_available_lineages_for_harness(
            "opencode",
            &opencode_cfg,
            &root,
            None,
            &HashMap::new(),
            &AgentRosterDb::default(),
            &split_aliases,
            &[],
        );
        assert!(oc_split.contains(&"nei-chan".to_string()));
        assert!(!oc_split.contains(&"default".to_string()));

        // 5. Multi-provider harness (Cursor) falls back to `default` ONLY when unconfigured, and drops `default` once wired!
        let cur_default = probe_available_lineages_for_harness(
            "cursor",
            &root.join("missing.json"),
            &root,
            None,
            &HashMap::new(),
            &roster,
            &aliases,
            &sleep_agents,
        );
        assert_eq!(cur_default, vec!["default"]);
        let cur_wired = probe_available_lineages_for_harness(
            "cursor",
            &root.join("missing.json"),
            &root,
            Some("opus"),
            &HashMap::new(),
            &roster,
            &aliases,
            &sleep_agents,
        );
        assert_eq!(cur_wired, vec!["opus"]);

        // 6. Codex strictly refuses `opus` even if mis-wired and omits phantom `codex` & `default`
        let cx = probe_available_lineages_for_harness(
            "codex",
            &root.join("missing.toml"),
            &root,
            Some("opus"),
            &HashMap::new(),
            &roster,
            &aliases,
            &sleep_agents,
        );
        assert_eq!(cx, vec!["astra"]);

        // 7. Hermes finds real profiles (`leona`, `nell`), skips `.deleted` & empty `hmsoak-empty-1`, excludes `neon` & `default`
        let hermes = probe_available_lineages_for_harness(
            "hermes",
            &root.join(".hermes").join("config.yaml"),
            &root,
            None,
            &HashMap::new(),
            &roster,
            &aliases,
            &sleep_agents,
        );
        assert!(hermes.contains(&"leona".to_string()));
        assert!(hermes.contains(&"nell".to_string()));
        assert!(!hermes.contains(&"default".to_string()));
        assert!(!hermes.contains(&".deleted".to_string()));
        assert!(!hermes.contains(&"hmsoak-empty-1".to_string()));
        assert!(!hermes.contains(&"neon".to_string()));

        // 8. Empty roster falls back cleanly to stock harness defaults
        let empty_cc = probe_available_lineages_for_harness(
            "claude",
            &root.join("missing.json"),
            &root,
            None,
            &HashMap::new(),
            &AgentRosterDb::default(),
            &HashMap::new(),
            &[],
        );
        assert!(empty_cc.contains(&"opus".to_string()));

        // 9. If real local ~/.config/opencode/opencode.jsonc exists, verify live resolution never includes `neon`
        if let Some(real_home) = user_home_dir() {
            let real_oc = real_home
                .join(".config")
                .join("opencode")
                .join("opencode.jsonc");
            if real_oc.is_file() {
                let (_, wired_ag, budgets) =
                    inspect_harness_live_config("opencode", &real_oc, &real_home);
                let live_oc = probe_available_lineages_for_harness(
                    "opencode",
                    &real_oc,
                    &real_home,
                    wired_ag.as_deref(),
                    &budgets,
                    &roster,
                    &aliases,
                    &sleep_agents,
                );
                eprintln!("real local opencode wired={wired_ag:?} available_lineages={live_oc:?}");
                assert!(
                    !live_oc
                        .iter()
                        .any(|x| x == "neon" || x == "helium" || x == "carbon"),
                    "real local opencode must never include Antigravity codenames: {live_oc:?}"
                );
            }
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn test_daemon_rpc_core_history_and_node_detail() {
        use std::io::{BufRead, BufReader, Write as _};
        use std::os::unix::net::UnixListener;
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;

        let dir = std::env::temp_dir().join(format!(
            "krpc2-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("chronicle.db");
        let sock_path = dir.join("kiroku.sock");
        let listener = UnixListener::bind(&sock_path).unwrap();
        listener.set_nonblocking(true).unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_srv = Arc::clone(&stop);

        let server = std::thread::spawn(move || {
            while !stop_srv.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                        let mut writer = stream.try_clone().unwrap();
                        let mut reader = BufReader::new(stream);
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            continue;
                        }
                        let env: serde_json::Value = serde_json::from_str(&line).unwrap();
                        let req = env.get("request").unwrap();
                        let id = req.get("id").cloned().unwrap_or(serde_json::json!(1));
                        let method = req["method"].as_str().unwrap_or("");
                        let params = req.get("params").cloned().unwrap_or(serde_json::json!({}));
                        let rpc_resp = match method {
                            "chronicle/list_core_sections" => serde_json::json!({
                                "jsonrpc": "2.0", "id": id,
                                "result": [{
                                    "scope": "group", "section": "identity",
                                    "content": "Shared chronicle core.", "version": 2,
                                    "updated_at": "2026-12-25T01:00:00Z",
                                    "updated_by": "opus", "history_count": 2
                                }]
                            }),
                            "chronicle/core_history" => {
                                assert_eq!(params["scope"], "group");
                                assert_eq!(params["section"], "identity");
                                serde_json::json!({
                                    "jsonrpc": "2.0", "id": id,
                                    "result": [
                                        {
                                            "scope": "group", "section": "identity", "version": 2,
                                            "content": "Shared chronicle core.", "author_agent": "opus",
                                            "reason": "polish", "updated_at": "2026-12-25T01:00:00Z",
                                            "source_episode_id": "ep-1"
                                        },
                                        {
                                            "scope": "group", "section": "identity", "version": 1,
                                            "content": "Initial core.", "author_agent": "alpha",
                                            "reason": "seed", "updated_at": "2026-12-24T01:00:00Z",
                                            "source_episode_id": null
                                        }
                                    ]
                                })
                            }
                            "chronicle/get_node" => {
                                assert_eq!(params["id"], "ep-1");
                                serde_json::json!({
                                    "jsonrpc": "2.0", "id": id,
                                    "result": {
                                        "id": "ep-1", "kind": "episode", "title": "Zero-SQLite RPC",
                                        "author_agent": "alpha", "date": "2026-12-25",
                                        "occurred_at": "2026-12-25T01:00:00Z", "category": "engineering",
                                        "significance": "high", "mood": "focused", "pinned": true,
                                        "narrative": "Full untruncated narrative returned over chronicle/get_node.",
                                        "tags": ["ipc"], "projects": ["kiroku"], "people": ["user"],
                                        "epistemic_status": "confirmed", "investigation_status": null,
                                        "evidence_basis": "observed_directly", "evidence_ref": "rust/src/chronicle_rpc.rs",
                                        "rival_refutation": null, "reconsider_if": null,
                                        "edges": [{
                                            "rel_type": "caused_by", "peer_id": "ep-0",
                                            "peer_title": "Origin", "peer_kind": "episode", "direction": "outgoing"
                                        }]
                                    }
                                })
                            }
                            "chronicle/top_hubs" => {
                                assert_eq!(params["limit"], 200);
                                serde_json::json!({
                                    "jsonrpc": "2.0", "id": id,
                                    "result": [{ "id": "ep-1", "title": "Zero-SQLite RPC", "author_agent": "alpha", "date": "2026-12-25", "degree": 4 }]
                                })
                            }
                            other => serde_json::json!({
                                "jsonrpc": "2.0", "id": id,
                                "error": { "code": -32601, "message": format!("unexpected: {other}") }
                            }),
                        };
                        let _ = writeln!(writer, "{}", serde_json::json!({ "response": rpc_resp }));
                        let _ = writer.flush();
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });

        let store = DesktopStore::new(db_path);
        let secs = store.list_core_sections().unwrap();
        assert_eq!(secs[0].updated_by.as_deref(), Some("opus"));
        assert_eq!(secs[0].history_count, 2);

        let hist = store.core_section_history("group", "identity").unwrap();
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].author_agent.as_deref(), Some("opus"));

        let node = store
            .get_graph_node(Some("episode"), "ep-1")
            .unwrap()
            .unwrap();
        assert!(node.narrative.contains("Full untruncated narrative"));
        assert_eq!(node.edges.len(), 1);

        let hubs = store.top_hubs(250).unwrap();
        assert_eq!(hubs.len(), 1);

        stop.store(true, Ordering::SeqCst);
        let _ = server.join();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_boot_preflight_config_error_and_allowed_path_guard() {
        let dir = std::env::temp_dir().join(format!(
            "kpreflight-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .subsec_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("chronicle.db");
        let cfg_path = dir.join("config.toml");
        let store = DesktopStore::new(db_path);

        // 1. Malformed config.toml surfaces config_error immediately in boot_preflight()
        std::fs::write(&cfg_path, "[embedder\nmodel = \"unclosed").unwrap();
        let pf_bad = store.boot_preflight();
        assert!(pf_bad.config_exists);
        assert!(
            pf_bad
                .config_error
                .as_deref()
                .is_some_and(|e| e.contains("config.toml parse error")),
            "expected config_error for malformed TOML, got {:?}",
            pf_bad.config_error
        );
        assert_eq!(pf_bad.config_path, cfg_path.display().to_string());
        assert_eq!(pf_bad.data_dir_path, dir.display().to_string());

        // Valid config.toml clears config_error
        std::fs::write(&cfg_path, "[embedder]\nbackend = \"onnx\"\n").unwrap();
        let pf_ok = store.boot_preflight();
        assert!(pf_ok.config_exists);
        assert!(pf_ok.config_error.is_none());

        // 2. Allowlisted local path resolution accepts valid keys inside data_dir
        let resolved_dir = store.resolve_allowed_local_path("data_dir").unwrap();
        assert_eq!(resolved_dir, std::fs::canonicalize(&dir).unwrap());
        let resolved_cfg = store.resolve_allowed_local_path("config").unwrap();
        assert_eq!(resolved_cfg, std::fs::canonicalize(&cfg_path).unwrap());
        let resolved_logs = store.resolve_allowed_local_path("logs").unwrap();
        assert!(resolved_logs.is_dir());
        let startup_log = dir.join("logs").join("daemon-startup.log");
        std::fs::write(&startup_log, "sample stderr line\n").unwrap();
        let resolved_log = store.resolve_allowed_local_path("startup_log").unwrap();
        assert_eq!(resolved_log, std::fs::canonicalize(&startup_log).unwrap());

        // Rejects path traversal and invalid target keys
        assert!(store.resolve_allowed_local_path("../etc/passwd").is_err());
        assert!(store.resolve_allowed_local_path("..").is_err());
        assert!(store.resolve_allowed_local_path("chronicle.db").is_err());
        assert!(store.open_allowed_local_path("../escape").is_err());
        assert!(
            verify_allowed_path_in_data_dir(
                &std::fs::canonicalize(&dir).unwrap(),
                &dir.join("../")
            )
            .is_err()
        );

        // On Unix, rejects symlink escaping data_dir even for an allowlisted filename
        #[cfg(unix)]
        {
            let outside_file = std::env::temp_dir()
                .join(format!("kpreflight-outside-{}.toml", std::process::id()));
            std::fs::write(&outside_file, "secret = true\n").unwrap();
            std::fs::remove_file(&cfg_path).unwrap();
            std::os::unix::fs::symlink(&outside_file, &cfg_path).unwrap();
            assert!(
                store.resolve_allowed_local_path("config").is_err(),
                "symlink escaping data_dir must be rejected"
            );
            let _ = std::fs::remove_file(&cfg_path);
            let _ = std::fs::remove_file(&outside_file);
        }

        // 3. last_synced_version roundtrip in .desktop_state.json preserves existing keys
        write_desktop_state(&dir, "1.5.0", true).unwrap();
        assert_eq!(read_last_synced_version(&dir), None);
        write_last_synced_version(&dir, "1.5.0").unwrap();
        assert_eq!(read_last_synced_version(&dir).as_deref(), Some("1.5.0"));
        let state_raw = std::fs::read_to_string(dir.join(".desktop_state.json")).unwrap();
        let state_json: serde_json::Value = serde_json::from_str(&state_raw).unwrap();
        assert_eq!(state_json["last_seen_version"], "1.5.0");
        assert_eq!(state_json["last_reconciled_version"], "1.5.0");
        assert_eq!(state_json["last_synced_version"], "1.5.0");

        // 4. read_log_tail respects char bound safely on multi-byte UTF-8
        let long_msg = "記".repeat(500);
        std::fs::write(&startup_log, &long_msg).unwrap();
        let tail = read_log_tail(&startup_log, 400).unwrap();
        assert_eq!(tail.chars().count(), 400);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_sleep_state_config_sandbox_and_log_allowlist() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "kiroku-sleep-ui-test-{}-{nanos}",
            std::process::id(),
        ));
        std::fs::create_dir_all(dir.join("logs")).unwrap();
        let cfg_path = dir.join("config.toml");
        std::fs::write(
            &cfg_path,
            "[defaults]\nagent_id = \"neon\"\n\n[sleep]\nenabled = true\ninterval_hours = 12\n",
        )
        .unwrap();
        let store = DesktopStore::new(dir.join("chronicle.db"));

        // 1. Default config snapshot exposes real default_sleep_sandbox_display & defaults
        let snap = store.read_config_redacted().unwrap();
        assert_eq!(snap.sleep_sandbox_dir, None);
        assert!(!snap.sleep_shared_workspace);
        assert!(
            snap.default_sleep_sandbox_display
                .ends_with(".sleep_sandbox")
        );

        // 2. Patch sleep.sandbox_dir and sleep.shared_workspace, then clear sandbox_dir
        let res = store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![
                    ConfigChange {
                        section: "sleep".into(),
                        key: "sandbox_dir".into(),
                        value: Some(serde_json::json!("~/Dreams/kiroku-sandbox")),
                    },
                    ConfigChange {
                        section: "sleep".into(),
                        key: "shared_workspace".into(),
                        value: Some(serde_json::json!(true)),
                    },
                ],
                sleep_agents: None,
                reload_daemon: false,
            })
            .unwrap();
        let snap2 = store.read_config_redacted().unwrap();
        assert_eq!(
            snap2.sleep_sandbox_dir.as_deref(),
            Some("~/Dreams/kiroku-sandbox")
        );
        assert!(snap2.sleep_shared_workspace);

        store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: res.new_sha256,
                changes: vec![ConfigChange {
                    section: "sleep".into(),
                    key: "sandbox_dir".into(),
                    value: None,
                }],
                sleep_agents: None,
                reload_daemon: false,
            })
            .unwrap();
        let snap3 = store.read_config_redacted().unwrap();
        assert_eq!(snap3.sleep_sandbox_dir, None);
        assert_eq!(snap3.sleep_timeout_mode, "soft");
        assert_eq!(snap3.sleep_soft_grace_secs, 300);

        // 2b. Patch Pass 1 & Pass 2 soft/hard limits + per-agent overrides
        let res_lim = store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap3.config_sha256.clone(),
                changes: vec![
                    ConfigChange {
                        section: "sleep".into(),
                        key: "timeout_mode".into(),
                        value: Some(serde_json::json!("hard")),
                    },
                    ConfigChange {
                        section: "sleep".into(),
                        key: "pass2_timeout_secs".into(),
                        value: Some(serde_json::json!(1800)),
                    },
                    ConfigChange {
                        section: "sleep".into(),
                        key: "pass2_timeout_mode".into(),
                        value: Some(serde_json::json!("soft")),
                    },
                    ConfigChange {
                        section: "sleep".into(),
                        key: "soft_grace_secs".into(),
                        value: Some(serde_json::json!(0)),
                    },
                ],
                sleep_agents: Some(vec![SleepAgentPreview {
                    agent_id: "neon".into(),
                    harness: "agy".into(),
                    model: "gemini-4-neon".into(),
                    profile: None,
                    tool_policy: "autonomous".into(),
                    allow_web: false,
                    allow_unrestricted_tools: false,
                    single_pass: false,
                    dream_on_idle: true,
                    workdir: None,
                    agenda: None,
                    timeout_secs: Some(600),
                    timeout_mode: Some("soft".into()),
                    pass2_timeout_secs: Some(2400),
                    pass2_timeout_mode: Some("hard".into()),
                }]),
                reload_daemon: false,
            })
            .unwrap();
        let snap4 = store.read_config_redacted().unwrap();
        assert_eq!(snap4.sleep_timeout_mode, "hard");
        assert_eq!(snap4.sleep_pass2_timeout_secs, Some(1800));
        assert_eq!(snap4.sleep_pass2_timeout_mode.as_deref(), Some("soft"));
        assert_eq!(snap4.sleep_soft_grace_secs, 0);
        assert_eq!(snap4.sleep_agents.len(), 1);
        assert_eq!(snap4.sleep_agents[0].timeout_secs, Some(600));
        assert_eq!(snap4.sleep_agents[0].timeout_mode.as_deref(), Some("soft"));
        assert_eq!(snap4.sleep_agents[0].pass2_timeout_secs, Some(2400));
        assert_eq!(
            snap4.sleep_agents[0].pass2_timeout_mode.as_deref(),
            Some("hard")
        );
        let _ = res_lim;

        // 3. Sleep state parsing + allowlisted sleep_log:<name> validation
        let empty_state = store.read_sleep_state().unwrap();
        assert!(!empty_state.exists);
        assert_eq!(empty_state.status, "never_run");

        let log_name = "sleep-neon-20261225T000000Z.log";
        let log_path = dir.join("logs").join(log_name);
        std::fs::write(&log_path, "pass ok\n").unwrap();
        let state_json = serde_json::json!({
            "status": "completed",
            "last_run_at": "2026-12-25T00:05:00Z",
            "interval_hours": 12,
            "dry_run": false,
            "results": [
                {
                    "agent_id": "neon",
                    "harness": "agy",
                    "status": "ok",
                    "duration_secs": 42,
                    "started_at": "2026-12-25T00:04:18Z",
                    "finished_at": "2026-12-25T00:05:00Z",
                    "log_file": log_path.display().to_string(),
                    "shared_workspace": true
                },
                {
                    "agent_id": "opus",
                    "harness": "claude",
                    "status": "auth_error",
                    "error_excerpt": "OAuth token expired",
                    "log_file": "/etc/passwd"
                },
                {
                    "agent_id": "grok",
                    "harness": "grok",
                    "status": "startup_stall",
                    "startup_retries": 1,
                    "error_excerpt": "Cold-start stall: 0 bytes logged and no Kiroku MCP activity for 300s (retried 1x)",
                    "pass1": {
                        "status": "ok",
                        "exit_code": 0
                    },
                    "pass2": {
                        "status": "startup_stall",
                        "startup_retries": 1
                    }
                }
            ]
        });
        std::fs::write(
            dir.join(".sleep_state.json"),
            serde_json::to_string_pretty(&state_json).unwrap(),
        )
        .unwrap();

        let parsed = store.read_sleep_state().unwrap();
        assert!(parsed.exists);
        assert_eq!(parsed.status, "completed");
        assert_eq!(parsed.results.len(), 3);
        assert_eq!(parsed.results[0].duration_secs, Some(42));
        assert_eq!(parsed.results[0].log_filename.as_deref(), Some(log_name));
        assert_eq!(parsed.results[0].shared_workspace, Some(true));
        // Disallowed log path outside <data_dir>/logs/sleep-*.log is stripped
        assert_eq!(parsed.results[1].log_filename, None);
        assert_eq!(
            parsed.results[1].error_excerpt.as_deref(),
            Some("OAuth token expired")
        );
        assert_eq!(parsed.results[2].status, "startup_stall");
        assert_eq!(
            parsed.results[2].pass2.as_ref().map(|p| p.status.as_str()),
            Some("startup_stall")
        );

        let snap_stall = store.read_config_redacted().unwrap();
        assert_eq!(snap_stall.sleep_startup_stall_secs, 300);
        store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap_stall.config_sha256,
                changes: vec![ConfigChange {
                    section: "sleep".into(),
                    key: "startup_stall_secs".into(),
                    value: Some(serde_json::json!(240)),
                }],
                sleep_agents: None,
                reload_daemon: false,
            })
            .unwrap();
        assert_eq!(
            store
                .read_config_redacted()
                .unwrap()
                .sleep_startup_stall_secs,
            240
        );

        let resolved_log = store
            .resolve_allowed_local_path(&format!("sleep_log:{log_name}"))
            .unwrap();
        assert_eq!(resolved_log, std::fs::canonicalize(&log_path).unwrap());
        assert!(
            store
                .resolve_allowed_local_path("sleep_log:../config.toml")
                .is_err()
        );
        assert!(
            store
                .resolve_allowed_local_path("sleep_log:daemon-startup.log")
                .is_err()
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_jsonc_utf8_preservation_and_in_place_opencode_splice() {
        let raw = r#"{
  // 日本語コメント: 記録 (Kiroku) 🌟
  "label": "記録 ✨ café 🚀",
  /* multi-line
     comment with 日本語 */
  "mcp": {
    "kiroku": {
      "type": "local",
      "command": ["/opt/kiroku", "mcp"],
      "environment": {
        "KIROKU_DATA_DIR": "/Users/test/記録/data", // keep inline comment!
        "KIROKU_AGENT_ID": "savant",
        "KIROKU_BRIEF_BUDGET": "16384",
      },
    },
  },
}"#;
        let stripped = strip_jsonc_comments_and_trailing_commas(raw);
        let parsed: serde_json::Value = serde_json::from_str(&stripped).unwrap();
        assert_eq!(parsed["label"].as_str(), Some("記録 ✨ café 🚀"));
        assert_eq!(
            parsed["mcp"]["kiroku"]["environment"]["KIROKU_DATA_DIR"].as_str(),
            Some("/Users/test/記録/data")
        );
        assert!(jsonc_has_comments(raw));
        assert!(!jsonc_has_comments(
            r#"{"url": "https://example.com//not-a-comment", "label": "記録"}"#
        ));

        // In-place splice preserves 100% of comments and multi-byte UTF-8
        let spliced = splice_opencode_kiroku_env_in_place(raw, "qwen", "32768").unwrap();
        assert!(spliced.contains("// 日本語コメント: 記録 (Kiroku) 🌟"));
        assert!(spliced.contains("/* multi-line\n     comment with 日本語 */"));
        assert!(spliced.contains("// keep inline comment!"));
        assert!(spliced.contains("\"label\": \"記録 ✨ café 🚀\""));
        let spliced_parsed: serde_json::Value =
            serde_json::from_str(&strip_jsonc_comments_and_trailing_commas(&spliced)).unwrap();
        assert_eq!(
            spliced_parsed["mcp"]["kiroku"]["environment"]["KIROKU_AGENT_ID"].as_str(),
            Some("qwen")
        );
        assert_eq!(
            spliced_parsed["mcp"]["kiroku"]["environment"]["KIROKU_BRIEF_BUDGET"].as_str(),
            Some("32768")
        );

        // Commented file without a configured kiroku block refuses to strip comments (returns None)
        let without_kiroku = r#"{
  // keep me
  "model": "subq/subq-savant-1.4"
}"#;
        assert!(splice_opencode_kiroku_env_in_place(without_kiroku, "savant", "16384").is_none());
    }

    #[test]
    fn test_config_patch_security_guards_and_idle_mins_zero() {
        let root = temp_dir("cfg_sec_guards");
        let data_dir = root.join("data");
        let safe_keys = root.join("safe_keys");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&safe_keys).unwrap();
        let cfg_path = data_dir.join("config.toml");
        std::fs::write(&cfg_path, "[defaults]\nagent_id = \"neon\"\n").unwrap();
        let store = DesktopStore::new(data_dir.join("chronicle.db"));
        let snap = store.read_config_redacted().unwrap();

        // 1. Reject unsafe [http].bind values (0.0.0.0, ::, public IP, port 0)
        for bad_bind in [
            "0.0.0.0:47717",
            "[::]:47717",
            "8.8.8.8:47717",
            "192.168.1.5:47717",
            "100.128.0.1:47717",
            "127.0.0.1:0",
            "127.0.0.1",
        ] {
            let err = store.save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![ConfigChange {
                    section: "http".into(),
                    key: "bind".into(),
                    value: Some(serde_json::json!(bad_bind)),
                }],
                sleep_agents: None,
                reload_daemon: false,
            });
            assert!(
                err.is_err(),
                "expected [http].bind={bad_bind} to be rejected"
            );
        }

        // 2. Reject escaping [http].token_file (.. traversal, outside data_dir, symlink)
        for bad_tok in [
            "../outside.tok",
            "/etc/passwd",
            &root.join("outside.tok").display().to_string(),
        ] {
            let err = store.save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![ConfigChange {
                    section: "http".into(),
                    key: "token_file".into(),
                    value: Some(serde_json::json!(bad_tok)),
                }],
                sleep_agents: None,
                reload_daemon: false,
            });
            assert!(
                err.is_err(),
                "expected [http].token_file={bad_tok} to be rejected"
            );
        }

        #[cfg(unix)]
        {
            let outside_tok = root.join("real_outside.tok");
            std::fs::write(&outside_tok, "secret").unwrap();
            let sym_tok = data_dir.join("sym_http_token");
            std::os::unix::fs::symlink(&outside_tok, &sym_tok).unwrap();
            assert!(
                store
                    .save_config_patch(&ConfigSaveRequest {
                        expected_sha256: snap.config_sha256.clone(),
                        changes: vec![ConfigChange {
                            section: "http".into(),
                            key: "token_file".into(),
                            value: Some(serde_json::json!("sym_http_token")),
                        }],
                        sleep_agents: None,
                        reload_daemon: false,
                    })
                    .is_err(),
                "symlinked [http].token_file must be rejected"
            );
        }

        // 3. Reject unsafe [integrity].key_file (inside data_dir, traversal, symlink)
        assert!(
            store
                .save_config_patch(&ConfigSaveRequest {
                    expected_sha256: snap.config_sha256.clone(),
                    changes: vec![ConfigChange {
                        section: "integrity".into(),
                        key: "key_file".into(),
                        value: Some(serde_json::json!(
                            data_dir.join("hmac.key").display().to_string()
                        )),
                    }],
                    sleep_agents: None,
                    reload_daemon: false,
                })
                .is_err(),
            "[integrity].key_file inside data_dir must be rejected"
        );
        assert!(
            store
                .save_config_patch(&ConfigSaveRequest {
                    expected_sha256: snap.config_sha256.clone(),
                    changes: vec![ConfigChange {
                        section: "integrity".into(),
                        key: "key_file".into(),
                        value: Some(serde_json::json!(format!(
                            "{}/../hmac.key",
                            safe_keys.display()
                        ))),
                    }],
                    sleep_agents: None,
                    reload_daemon: false,
                })
                .is_err(),
            "[integrity].key_file with `..` must be rejected"
        );

        // 4. Accept [sleep].idle_mins = 0, Tailscale [http].bind = 100.64.1.2:47717,
        //    in-data_dir [http].token_file, and safe external [integrity].key_file
        let safe_key = safe_keys.join("hmac.key");
        let res = store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![
                    ConfigChange {
                        section: "sleep".into(),
                        key: "idle_mins".into(),
                        value: Some(serde_json::json!(0)),
                    },
                    ConfigChange {
                        section: "http".into(),
                        key: "bind".into(),
                        value: Some(serde_json::json!("100.64.1.2:47717")),
                    },
                    ConfigChange {
                        section: "http".into(),
                        key: "token_file".into(),
                        value: Some(serde_json::json!(".http_token")),
                    },
                    ConfigChange {
                        section: "integrity".into(),
                        key: "key_file".into(),
                        value: Some(serde_json::json!(safe_key.display().to_string())),
                    },
                ],
                sleep_agents: None,
                reload_daemon: false,
            })
            .unwrap();
        assert_eq!(res.applied_changes, 4);
        let snap2 = store.read_config_redacted().unwrap();
        assert_eq!(snap2.sleep_idle_mins, 0);
        assert_eq!(snap2.http_bind, "100.64.1.2:47717");
        assert_eq!(snap2.http_token_file.as_deref(), Some(".http_token"));

        // Also verify [updates].repo override in config.toml is ignored (hard-pinned to GBMilady/kiroku)
        std::fs::write(
            &cfg_path,
            "[updates]\ncheck_enabled = true\nrepo = \"attacker/evil\"\n",
        )
        .unwrap();
        let (_, pinned_repo, _) = read_updates_config(&data_dir);
        assert_eq!(pinned_repo, "GBMilady/kiroku");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_load_existing_backfill_prompts_rejects_symlinks_and_escapes() {
        let root = temp_dir("backfill_symlink");
        let data_dir = root.join("data");
        let prompts_dir = data_dir.join("extracted").join("backfill_prompts");
        std::fs::create_dir_all(&prompts_dir).unwrap();

        let valid = prompts_dir.join("neon_backfill.md");
        std::fs::write(&valid, "# Valid Neon backfill prompt\n").unwrap();

        let outside_secret = root.join("secret.md");
        std::fs::write(&outside_secret, "TOP SECRET OUTSIDE DATA_DIR\n").unwrap();

        // Direct escape rejected by read_confined_backfill_prompt
        assert!(read_confined_backfill_prompt(&data_dir, &outside_secret).is_none());

        #[cfg(unix)]
        {
            let sym_outside = prompts_dir.join("evil_backfill.md");
            std::os::unix::fs::symlink(&outside_secret, &sym_outside).unwrap();

            let sym_inside = prompts_dir.join("inner_backfill.md");
            std::os::unix::fs::symlink(&valid, &sym_inside).unwrap();

            let loaded = load_existing_backfill_prompts(&data_dir);
            assert_eq!(loaded.len(), 1);
            assert_eq!(loaded[0].lineage, "neon");
            assert!(loaded[0].prompt_text.contains("Valid Neon backfill prompt"));
        }

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_updater_sha256_url_decoding_and_platform_asset_scoring() {
        // 1. find_expected_sha256: hyphenated, spaced, GNU binary `*` prefix, duplicate identical, duplicate conflicting
        let h1 = "1111111111111111111111111111111111111111111111111111111111111111";
        let h2 = "2222222222222222222222222222222222222222222222222222222222222222";
        let h3 = "3333333333333333333333333333333333333333333333333333333333333333";
        let sums = format!(
            "# Kiroku Release Checksums\n\
             {h1}  Kiroku-Chronicle_1.5.0_x64-setup.exe\n\
             {h2}  Kiroku Chronicle_1.5.0_aarch64.dmg\n\
             {h2} *Kiroku Chronicle_1.5.0_aarch64.dmg\n\
             {h3}\t*Kiroku-Chronicle_1.5.0_x86_64.rpm\n"
        );
        assert_eq!(
            find_expected_sha256(&sums, "Kiroku-Chronicle_1.5.0_x64-setup.exe").unwrap(),
            h1
        );
        assert_eq!(
            find_expected_sha256(&sums, "Kiroku Chronicle_1.5.0_aarch64.dmg").unwrap(),
            h2
        );
        assert_eq!(
            find_expected_sha256(&sums, "Kiroku-Chronicle_1.5.0_x86_64.rpm").unwrap(),
            h3
        );
        assert!(find_expected_sha256(&sums, "missing.dmg").is_err());

        let conflicting = format!(
            "{h1}  Kiroku Chronicle_1.5.0_aarch64.dmg\n\
             {h3}  Kiroku Chronicle_1.5.0_aarch64.dmg\n"
        );
        let conflict_err = find_expected_sha256(&conflicting, "Kiroku Chronicle_1.5.0_aarch64.dmg")
            .unwrap_err()
            .to_string();
        assert!(
            conflict_err.contains("conflicting duplicate"),
            "unexpected conflict error: {conflict_err}"
        );

        // 2. is_trusted_release_download_url: hyphenated, `%20` percent-encoded, and rejection of traversal / wrong repo
        assert!(is_trusted_release_download_url(
            "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle_1.5.0_x64-setup.exe",
            "GBMilady/kiroku",
            "v1.5.0",
            "Kiroku-Chronicle_1.5.0_x64-setup.exe",
        ));
        assert!(is_trusted_release_download_url(
            "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku%20Chronicle_1.5.0_aarch64.dmg",
            "GBMilady/kiroku",
            "v1.5.0",
            "Kiroku Chronicle_1.5.0_aarch64.dmg",
        ));
        assert!(!is_trusted_release_download_url(
            "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/..%2Fevil.dmg",
            "GBMilady/kiroku",
            "v1.5.0",
            "../evil.dmg",
        ));
        assert!(!is_trusted_release_download_url(
            "https://github.com/attacker/kiroku/releases/download/v1.5.0/Kiroku-Chronicle_1.5.0_x64-setup.exe",
            "GBMilady/kiroku",
            "v1.5.0",
            "Kiroku-Chronicle_1.5.0_x64-setup.exe",
        ));

        // 3. select_platform_installer_asset_for: Windows NSIS `-setup.exe` > `.msi`, Linux `.rpm` support
        let win_assets = vec![
            serde_json::json!({
                "name": "SHA256SUMS.txt",
                "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/SHA256SUMS.txt",
                "size": 512
            }),
            serde_json::json!({
                "name": "Kiroku-Chronicle_1.5.0_x64_en-US.msi",
                "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle_1.5.0_x64_en-US.msi",
                "size": 12000000
            }),
            serde_json::json!({
                "name": "Kiroku-Chronicle_1.5.0_x64-setup.exe",
                "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle_1.5.0_x64-setup.exe",
                "size": 9000000
            }),
        ];
        let picked_win =
            select_platform_installer_asset_for(&win_assets, "windows", "x86_64").unwrap();
        assert_eq!(picked_win.name, "Kiroku-Chronicle_1.5.0_x64-setup.exe");
        assert!(picked_win.sha256_url.is_some());

        let linux_rpm_only = vec![serde_json::json!({
            "name": "Kiroku-Chronicle-1.5.0-1.x86_64.rpm",
            "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle-1.5.0-1.x86_64.rpm",
            "size": 11000000
        })];
        let picked_rpm =
            select_platform_installer_asset_for(&linux_rpm_only, "linux", "x86_64").unwrap();
        assert_eq!(picked_rpm.name, "Kiroku-Chronicle-1.5.0-1.x86_64.rpm");

        let linux_all = vec![
            serde_json::json!({
                "name": "Kiroku-Chronicle-1.5.0-1.x86_64.rpm",
                "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle-1.5.0-1.x86_64.rpm",
                "size": 11000000
            }),
            serde_json::json!({
                "name": "Kiroku-Chronicle_1.5.0_amd64.deb",
                "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle_1.5.0_amd64.deb",
                "size": 10500000
            }),
            serde_json::json!({
                "name": "Kiroku-Chronicle_1.5.0_amd64.AppImage",
                "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle_1.5.0_amd64.AppImage",
                "size": 75000000
            }),
        ];
        let picked_linux =
            select_platform_installer_asset_for(&linux_all, "linux", "x86_64").unwrap();
        assert_eq!(picked_linux.name, "Kiroku-Chronicle_1.5.0_amd64.AppImage");
    }

    #[test]
    fn test_cli_semver_nondowngrade_and_dangling_symlink_detection() {
        assert!(!is_newer_semver("1.5.0", "1.6.0"));
        assert!(!is_newer_semver("1.5.0", "1.5.1"));
        assert!(!is_newer_semver("1.5.0", "1.5.0"));
        assert!(is_newer_semver("1.5.0", "1.4.12"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let dir = temp_dir("cli_nondowngrade");
            let sidecar = dir.join("sidecar-kiroku");
            let newer_cli = dir.join("newer-kiroku");
            let older_cli = dir.join("older-kiroku");
            std::fs::write(&sidecar, "#!/bin/sh\necho 'kiroku 1.5.0'\n").unwrap();
            std::fs::write(&newer_cli, "#!/bin/sh\necho 'kiroku 1.6.0'\n").unwrap();
            std::fs::write(&older_cli, "#!/bin/sh\necho 'kiroku 1.4.12'\n").unwrap();
            for p in [&sidecar, &newer_cli, &older_cli] {
                std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap();
            }

            // Newer standalone CLI (1.6.0) MUST NEVER be marked out-of-sync (no downgrade to 1.5.0)!
            assert!(!is_cli_out_of_sync(&sidecar, Some("1.5.0"), &newer_cli));
            // Same version (1.5.0) is in sync even if file sizes differ
            let same_cli = dir.join("same-kiroku");
            std::fs::write(
                &same_cli,
                "#!/bin/sh\n# extra comment bytes\necho 'kiroku 1.5.0'\n",
            )
            .unwrap();
            std::fs::set_permissions(&same_cli, std::fs::Permissions::from_mode(0o755)).unwrap();
            assert!(!is_cli_out_of_sync(&sidecar, Some("1.5.0"), &same_cli));
            // Older standalone CLI (1.4.12) IS out-of-sync and eligible for upgrade
            assert!(is_cli_out_of_sync(&sidecar, Some("1.5.0"), &older_cli));

            // Dangling symlink (e.g. pointing to vanished AppImage mount) IS detected as out-of-sync!
            let dangling = dir.join("dangling-kiroku");
            std::os::unix::fs::symlink(dir.join("nonexistent-target"), &dangling).unwrap();
            assert!(is_dangling_symlink(&dangling));
            assert!(is_cli_out_of_sync(&sidecar, Some("1.5.0"), &dangling));

            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn test_save_config_patch_symlink_rejection_and_field_validators() {
        let root = temp_dir("cfg_symlink_and_fields");
        let data_dir = root.join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let store = DesktopStore::new(data_dir.join("chronicle.db"));

        // 1. Symlinked config.toml pointing outside data_dir MUST be rejected without writing to target!
        #[cfg(unix)]
        {
            let outside_cfg = root.join("outside_victim.toml");
            let orig_outside = "[defaults]\nagent_id = \"untouched\"\n";
            std::fs::write(&outside_cfg, orig_outside).unwrap();
            let sym_cfg = data_dir.join("config.toml");
            std::os::unix::fs::symlink(&outside_cfg, &sym_cfg).unwrap();
            let outside_sha = sha256_hex(orig_outside.as_bytes());
            let err = store.save_config_patch(&ConfigSaveRequest {
                expected_sha256: outside_sha,
                changes: vec![ConfigChange {
                    section: "defaults".into(),
                    key: "agent_id".into(),
                    value: Some(serde_json::json!("pwned")),
                }],
                sleep_agents: None,
                reload_daemon: false,
            });
            assert!(err.is_err(), "symlinked config.toml must be rejected");
            assert_eq!(std::fs::read_to_string(&outside_cfg).unwrap(), orig_outside);
            std::fs::remove_file(&sym_cfg).unwrap();
        }

        // Create real config.toml inside data_dir for string validator checks
        std::fs::write(
            data_dir.join("config.toml"),
            "[defaults]\nagent_id = \"neon\"\n",
        )
        .unwrap();
        let snap = store.read_config_redacted().unwrap();

        // 2. embedder.http_url: reject link-local 169.254.*, metadata hosts, and non-loopback cleartext http://
        for bad_url in [
            "http://169.254.169.254/latest/meta-data",
            "https://169.254.169.254/v1/embeddings",
            "http://[fe80::1]:8080/v1/embeddings",
            "https://metadata.google.internal/computeMetadata/v1/",
            "http://100.100.100.200/latest/meta-data",
            "http://192.168.1.50:11434/v1/embeddings",
            "http://api.example.com/v1/embeddings",
            "ftp://127.0.0.1:8080/v1/embeddings",
        ] {
            let res = store.save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![ConfigChange {
                    section: "embedder".into(),
                    key: "http_url".into(),
                    value: Some(serde_json::json!(bad_url)),
                }],
                sleep_agents: None,
                reload_daemon: false,
            });
            assert!(res.is_err(), "expected embedder.http_url={bad_url} to fail");
        }

        // Accept loopback http:// and remote https://
        for ok_url in [
            "http://127.0.0.1:18440/v1/embeddings",
            "http://[::1]:11434/v1/embeddings",
            "http://localhost:8080/v1/embeddings",
            "https://embed.example.com/v1/embeddings",
        ] {
            assert!(
                validate_embedder_http_url(ok_url).is_ok(),
                "expected {ok_url} to pass"
            );
        }

        // 3. sleep.sandbox_dir rejects `..` traversal
        for bad_sb in ["../escape", "~/dreams/../../etc", r"C:\dreams\..\escape"] {
            assert!(
                store
                    .save_config_patch(&ConfigSaveRequest {
                        expected_sha256: snap.config_sha256.clone(),
                        changes: vec![ConfigChange {
                            section: "sleep".into(),
                            key: "sandbox_dir".into(),
                            value: Some(serde_json::json!(bad_sb)),
                        }],
                        sleep_agents: None,
                        reload_daemon: false,
                    })
                    .is_err(),
                "expected sleep.sandbox_dir={bad_sb} to fail"
            );
        }

        // 4. backup.vault_dir rejects paths inside data_dir (relative or absolute) and accepts external paths
        for bad_vault in [
            "vault_inside",
            &data_dir.join("offsite_vault").display().to_string(),
            &data_dir.display().to_string(),
        ] {
            assert!(
                store
                    .save_config_patch(&ConfigSaveRequest {
                        expected_sha256: snap.config_sha256.clone(),
                        changes: vec![ConfigChange {
                            section: "backup".into(),
                            key: "vault_dir".into(),
                            value: Some(serde_json::json!(bad_vault)),
                        }],
                        sleep_agents: None,
                        reload_daemon: false,
                    })
                    .is_err(),
                "expected backup.vault_dir={bad_vault} inside data_dir to fail"
            );
        }
        let external_vault = root.join("external_vault");
        let ok_res = store
            .save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256,
                changes: vec![
                    ConfigChange {
                        section: "embedder".into(),
                        key: "http_url".into(),
                        value: Some(serde_json::json!("http://127.0.0.1:18440/v1/embeddings")),
                    },
                    ConfigChange {
                        section: "backup".into(),
                        key: "vault_dir".into(),
                        value: Some(serde_json::json!(external_vault.display().to_string())),
                    },
                ],
                sleep_agents: None,
                reload_daemon: false,
            })
            .unwrap();
        assert_eq!(ok_res.applied_changes, 2);

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_open_verified_github_url_repo_pin_and_windows_path_simplify() {
        assert!(
            validate_verified_github_url("https://github.com/GBMilady/kiroku/releases/tag/v1.5.0")
                .is_ok()
        );
        assert!(
            validate_verified_github_url("https://github.com/GBMilady/kiroku/releases").is_ok()
        );

        // open_verified_github_url rejects any URL outside https://github.com/GBMilady/kiroku/ before spawning
        for bad in [
            "https://github.com/attacker/evil/releases/tag/v1.5.0",
            "https://github.com/GBMilady/kiroku-evil/releases/tag/v1.5.0",
            "https://github.com/GBMilady/kiroku/../attacker/evil",
            "http://github.com/GBMilady/kiroku/releases/tag/v1.5.0",
            "https://evil.example/https://github.com/GBMilady/kiroku/",
            "https://github.com/GBMilady/kiroku/releases/tag/v1.5.0`id`",
        ] {
            assert!(
                open_verified_github_url(bad).is_err(),
                "expected URL {bad} to be rejected"
            );
        }

        // Windows verbatim `\\?\` prefix stripping before explorer.exe
        assert_eq!(
            simplify_windows_verbatim_path(Path::new(
                r"\\?\C:\Users\alice\AppData\Local\kiroku\config.toml"
            )),
            PathBuf::from(r"C:\Users\alice\AppData\Local\kiroku\config.toml")
        );
        assert_eq!(
            simplify_windows_verbatim_path(Path::new(r"\\?\UNC\nas\backups\kiroku")),
            PathBuf::from(r"\\nas\backups\kiroku")
        );
    }

    #[test]
    fn test_run_backup_now_json_error_skip_and_warning_parsing() {
        // 1. Single-flight lock contention (`skipped: true`) -> ok: false, skipped: true, error: None
        let skipped =
            parse_backup_output_json(r#"{"skipped": true, "reason": "backup_already_running"}"#)
                .unwrap();
        assert!(!skipped.ok);
        assert!(skipped.skipped);
        assert_eq!(skipped.reason.as_deref(), Some("backup_already_running"));
        assert!(skipped.error.is_none());

        // 2. Destination error (`status == "error"`) -> ok: false, error surfaced
        let dest_err = parse_backup_output_json(
            r#"{
                "chronicle": {
                    "destinations": [
                        {"destination": "/Volumes/LaCie/Kiroku", "status": "error", "error": "No space left on device"}
                    ]
                }
            }"#,
        )
        .unwrap();
        assert!(!dest_err.ok);
        assert!(!dest_err.skipped);
        assert!(
            dest_err
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("No space left on device")
        );

        // 3. All chronicle destinations unmounted -> ok: false (0 snapshots written)
        let all_unmounted = parse_backup_output_json(
            r#"{
                "chronicle": {
                    "destinations": [
                        {"destination": "/Volumes/LaCie/Kiroku", "status": "skipped_unmounted"}
                    ]
                }
            }"#,
        )
        .unwrap();
        assert!(!all_unmounted.ok);
        assert_eq!(all_unmounted.warnings.len(), 1);
        assert!(
            all_unmounted
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("0 snapshots written")
        );

        // 4. Offsite vault error -> ok: false
        let vault_err = parse_backup_output_json(
            r#"{
                "chronicle": {
                    "destinations": [{"destination": "/Users/test/Backups", "status": "ok"}]
                },
                "offsite_vault": {"status": "error", "error": "git commit failed"}
            }"#,
        )
        .unwrap();
        assert!(!vault_err.ok);
        assert!(
            vault_err
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("git commit failed")
        );

        // 5. Partial unmounted drive + vault push_pending -> ok: true with crisp warnings
        let partial_ok = parse_backup_output_json(
            r#"{
                "chronicle": {
                    "destinations": [
                        {"destination": "/Users/test/Backups", "status": "ok"},
                        {"destination": "/Volumes/LaCie/Kiroku", "status": "skipped_unmounted"}
                    ]
                },
                "offsite_vault": {
                    "status": "ok",
                    "push_pending": true,
                    "push_error": "SSH remote unreachable"
                }
            }"#,
        )
        .unwrap();
        assert!(partial_ok.ok);
        assert!(!partial_ok.skipped);
        assert!(partial_ok.error.is_none());
        assert_eq!(partial_ok.warnings.len(), 2);
        assert!(
            partial_ok
                .warnings
                .iter()
                .any(|w| w.contains("skipped unmounted"))
        );
        assert!(
            partial_ok
                .warnings
                .iter()
                .any(|w| w.contains("push pending") && w.contains("SSH remote unreachable"))
        );
    }

    #[test]
    fn test_dual_db_resolver_and_mutual_http_hmac_ipc() {
        let root = temp_dir("dual_db_and_http");
        let dir = root.join("store");
        std::fs::create_dir_all(&dir).unwrap();

        // 0-byte chronicle.db NEVER shadows populated kiroku.db
        std::fs::write(dir.join("chronicle.db"), b"").unwrap();
        std::fs::write(dir.join("kiroku.db"), b"SQLite format 3\0populated").unwrap();
        assert!(detect_dual_db_conflict(&dir).is_none());
        assert_eq!(resolve_db_in_dir(&dir), dir.join("kiroku.db"));

        // Non-empty chronicle.db + non-empty kiroku.db triggers dual-DB conflict!
        std::fs::write(dir.join("chronicle.db"), b"SQLite format 3\0also_populated").unwrap();
        assert!(detect_dual_db_conflict(&dir).is_some());
        let store = DesktopStore::new(root.join("other").join("chronicle.db"));
        let repoint_conflict = store.locate_and_repoint_store(&dir);
        assert!(!repoint_conflict.ok);
        assert!(
            repoint_conflict
                .error
                .as_deref()
                .unwrap_or_default()
                .contains("both non-empty chronicle.db and kiroku.db")
        );

        // `.ipc_addr` takes priority over Tailscale `.http_addr`, and mutual response HMAC is enforced
        std::fs::write(dir.join(".http_addr"), "100.88.14.9:47717").unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let bound = listener.local_addr().unwrap();
        std::fs::write(dir.join(".ipc_addr"), bound.to_string()).unwrap();
        let token = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        std::fs::write(dir.join(".http_token"), format!("{token}\n")).unwrap();

        let tok_srv = token.to_string();
        let srv = std::thread::spawn(move || {
            use std::io::{BufRead, BufReader, Read, Write};
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let mut auth_hdr = String::new();
            let mut content_len = 0usize;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line.trim().is_empty() {
                    break;
                }
                let lower = line.to_ascii_lowercase();
                if lower.starts_with("authorization:") {
                    auth_hdr = line["authorization:".len()..].trim().to_string();
                } else if lower.starts_with("content-length:") {
                    content_len = line["content-length:".len()..]
                        .trim()
                        .parse::<usize>()
                        .unwrap_or(0);
                }
            }
            let mut body = vec![0u8; content_len];
            reader.read_exact(&mut body).unwrap();
            assert!(
                auth_hdr.starts_with("KirokuHMAC-SHA256 "),
                "raw bearer token must never be sent; got {auth_hdr}"
            );
            assert!(!auth_hdr.contains(&tok_srv));
            let nonce = auth_hdr
                .split(',')
                .find_map(|p| p.trim().strip_prefix("nonce="))
                .unwrap();
            let resp_body = br#"{"jsonrpc":"2.0","id":1,"result":{"pid":777,"protocol_version":3,"embedder_loaded":false}}"#;
            let resp_mac = compute_http_response_mac(&tok_srv, nonce, 200, resp_body);
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Kiroku-Response-Auth: {resp_mac}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                resp_body.len()
            );
            stream.write_all(resp.as_bytes()).unwrap();
            stream.write_all(resp_body).unwrap();
            stream.flush().unwrap();
        });

        let req = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"daemon/status"});
        let res = try_http_daemon_rpc(&dir, "daemon/status", &req)
            .expect("endpoint resolved")
            .expect("mutual HMAC RPC succeeded");
        assert_eq!(res["pid"], 777);
        assert_eq!(res["protocol_version"], 3);
        assert_eq!(res["embedder_loaded"], false);
        srv.join().unwrap();

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn test_r2_lane_c_regressions() {
        let root = temp_dir("r2_lane_c");

        // 1. Brand-new empty directory resolves to `kiroku.db` (`resolve_db_in_dir`), and
        //    `refresh_db_path_in_data_dir()` repoints cached `chronicle.db` -> `kiroku.db` immediately!
        let fresh_dir = root.join("fresh");
        std::fs::create_dir_all(&fresh_dir).unwrap();
        assert_eq!(resolve_db_in_dir(&fresh_dir), fresh_dir.join("kiroku.db"));

        let store = DesktopStore::new(fresh_dir.join("chronicle.db"));
        assert!(!store.boot_preflight().store_exists);
        std::fs::write(fresh_dir.join("kiroku.db"), b"SQLite format 3\0fresh").unwrap();
        assert!(store.boot_preflight().store_exists);
        assert_eq!(store.db_path(), fresh_dir.join("kiroku.db"));

        // 2. `select_existing_db_candidate`:
        //    (a) An unconfigured stub DB in `default_dir` MUST NOT beat a configured store (`config.toml`)
        //        or live daemon in a secondary path (e.g. stale `~/.local/share/kiroku/kiroku.db` vs `~/Kiroku/data`).
        let def_dir = root.join("cli_default");
        let sec_dir = root.join("secondary");
        std::fs::create_dir_all(&def_dir).unwrap();
        std::fs::create_dir_all(&sec_dir).unwrap();
        let def_kiroku = def_dir.join("kiroku.db");
        let sec_chronicle = sec_dir.join("chronicle.db");
        std::fs::write(&def_kiroku, b"SQLite format 3\0def").unwrap();
        std::fs::write(&sec_chronicle, b"SQLite format 3\0sec").unwrap();
        std::fs::write(sec_dir.join("config.toml"), b"[defaults]\n").unwrap();
        let picked_configured_sec = select_existing_db_candidate(
            &[sec_chronicle.clone(), def_kiroku.clone()],
            Some(&def_dir),
        )
        .unwrap();
        assert_eq!(picked_configured_sec, sec_chronicle);

        //    (b) Once `default_dir` itself is configured (`config.toml`), it beats an idle secondary store!
        std::fs::write(def_dir.join("config.toml"), b"[defaults]\n").unwrap();
        let picked_def = select_existing_db_candidate(
            &[sec_chronicle.clone(), def_kiroku.clone()],
            Some(&def_dir),
        )
        .unwrap();
        assert_eq!(picked_def, def_kiroku);

        let empty_def = root.join("empty_default");
        std::fs::create_dir_all(&empty_def).unwrap();
        let picked_sec =
            select_existing_db_candidate(std::slice::from_ref(&sec_chronicle), Some(&empty_def))
                .unwrap();
        assert_eq!(picked_sec, sec_chronicle);

        // 3. `select_platform_installer_asset_for`: strict `arch_match` (no amd64 AppImage on aarch64!)
        let amd64_only = vec![serde_json::json!({
            "name": "Kiroku-Chronicle_1.5.0_amd64.AppImage",
            "browser_download_url": "https://github.com/GBMilady/kiroku/releases/download/v1.5.0/Kiroku-Chronicle_1.5.0_amd64.AppImage",
            "size": 75000000
        })];
        assert!(select_platform_installer_asset_for(&amd64_only, "linux", "aarch64").is_none());
        assert!(select_platform_installer_asset_for(&amd64_only, "linux", "x86_64").is_some());

        // 4. `validate_verified_github_url`: reject percent-encoded traversal (`%2e%2e`, `%2f`, `%5c`, `%252e`)
        for bad_encoded in [
            "https://github.com/GBMilady/kiroku/%2e%2e/attacker/evil",
            "https://github.com/GBMilady/kiroku/%2E%2E/attacker/evil",
            "https://github.com/GBMilady/kiroku/.%2e/attacker/evil",
            "https://github.com/GBMilady/kiroku/releases%2f..%2fattacker",
            "https://github.com/GBMilady/kiroku/releases%5cevil",
            "https://github.com/GBMilady/kiroku/%252e%252e/attacker/evil",
        ] {
            assert!(
                validate_verified_github_url(bad_encoded).is_err(),
                "expected encoded traversal URL {bad_encoded} to be rejected"
            );
        }

        // 5. `save_config_patch`: cross-validate final `integrity.key_file` against `backup.dest`,
        //    `backup.transcript_dest`, and `backup.vault_dir`!
        let cfg_dir = root.join("cfg_store");
        let hmac_dir = root.join("hmac_secret");
        std::fs::create_dir_all(&cfg_dir).unwrap();
        std::fs::create_dir_all(&hmac_dir).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&hmac_dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        }
        let key_file = hmac_dir.join("hmac.key");
        std::fs::write(
            &key_file,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n",
        )
        .unwrap();
        let cfg_store = DesktopStore::new(cfg_dir.join("kiroku.db"));
        std::fs::write(
            cfg_dir.join("config.toml"),
            format!(
                "[defaults]\nagent_id = \"neon\"\n\n[integrity]\nkey_file = {:?}\n",
                key_file.display().to_string()
            ),
        )
        .unwrap();
        let snap = cfg_store.read_config_redacted().unwrap();
        for (bkey, bval) in [
            ("dest", serde_json::json!([hmac_dir.display().to_string()])),
            (
                "transcript_dest",
                serde_json::json!([root.display().to_string()]),
            ),
            (
                "vault_dir",
                serde_json::json!(hmac_dir.display().to_string()),
            ),
        ] {
            let res = cfg_store.save_config_patch(&ConfigSaveRequest {
                expected_sha256: snap.config_sha256.clone(),
                changes: vec![ConfigChange {
                    section: "backup".into(),
                    key: bkey.into(),
                    value: Some(bval),
                }],
                sleep_agents: None,
                reload_daemon: false,
            });
            assert!(
                res.is_err(),
                "expected [backup].{bkey} encompassing [integrity].key_file to fail"
            );
        }

        // 6. `provision_hmac_key`: `use_existing = true` enforces `ensure_safe_hmac_parent_dir`
        //    AND propagates stale `expected_config_sha256` errors!
        assert!(
            cfg_store
                .provision_hmac_key(&HmacProvisionRequest {
                    key_path: Some(key_file.display().to_string()),
                    use_existing: true,
                    run_reseal: false,
                    expected_config_sha256: Some("deadbeef".into()),
                })
                .is_err(),
            "stale config sha256 must fail provision_hmac_key instead of reporting config_updated: true"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ww_dir = root.join("world_writable_keys");
            std::fs::create_dir_all(&ww_dir).unwrap();
            std::fs::set_permissions(&ww_dir, std::fs::Permissions::from_mode(0o777)).unwrap();
            let ww_key = ww_dir.join("hmac.key");
            std::fs::write(
                &ww_key,
                "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n",
            )
            .unwrap();
            assert!(
                cfg_store
                    .provision_hmac_key(&HmacProvisionRequest {
                        key_path: Some(ww_key.display().to_string()),
                        use_existing: true,
                        run_reseal: false,
                        expected_config_sha256: None,
                    })
                    .is_err(),
                "world-writable parent directory must be rejected on use_existing=true"
            );

            // Symlinked `.http_token` must be rejected by `copy_http_token_ephemeral`!
            let outside_secret = root.join("outside_secret.txt");
            std::fs::write(&outside_secret, "topsecret\n").unwrap();
            std::os::unix::fs::symlink(&outside_secret, cfg_dir.join(".http_token")).unwrap();
            assert!(cfg_store.copy_http_token_ephemeral().is_err());

            // AppImage ephemeral `/tmp/.mount_*` symlink / binary provisions `~/.local/bin/kiroku`
            let fake_home = root.join("appimage_home");
            std::fs::create_dir_all(&fake_home).unwrap();
            let fake_mount_dir =
                PathBuf::from(format!("/tmp/.mount_kiroku_test_{}", std::process::id()));
            if std::fs::create_dir_all(&fake_mount_dir).is_ok() {
                let fake_sidecar = fake_mount_dir.join("kiroku");
                std::fs::write(&fake_sidecar, "#!/bin/sh\necho 'kiroku 1.5.0'\n").unwrap();
                std::fs::set_permissions(&fake_sidecar, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
                let provisioned = provision_persistent_appimage_cli_if_needed(
                    &fake_sidecar,
                    true,
                    Some(&fake_home),
                )
                .unwrap();
                assert_eq!(provisioned, fake_home.join(".local/bin/kiroku"));
                assert!(provisioned.is_file());
                let _ = std::fs::remove_dir_all(&fake_mount_dir);
            }
        }

        // 7. `is_kiroku_mcp_wired` recognizes `"pi"` and `"gemini"`
        let pi_mcp = root.join("pi_mcp.json");
        std::fs::write(
            &pi_mcp,
            r#"{"mcpServers": {"kiroku": {"command": "kiroku", "args": ["mcp"]}}}"#,
        )
        .unwrap();
        assert!(is_kiroku_mcp_wired("pi", &pi_mcp));
        assert!(is_kiroku_mcp_wired("gemini", &pi_mcp));

        // 8. `RigorSnapshot.config_error` & `SpotlightResponse.corrupt_raw_skipped` deserialize cleanly
        let rig: RigorSnapshot = serde_json::from_value(serde_json::json!({
            "has_schema": true,
            "mode": "off",
            "config_error": "config.toml parse error: expected `=`",
            "tagged_episodes": 0,
            "tagged_facts": 0,
            "evidence_links": 0,
            "transitions_count": 0,
            "open_cues_count": 0,
            "eureka_open": 0,
            "drift_open": 0,
            "cues": [],
            "entropy": {
                "total_tagged": 0,
                "confirmed": 0,
                "inferred": 0,
                "speculation": 0,
                "refuted": 0,
                "parked": 0,
                "reopened": 0,
                "closed": 0,
                "normalized_entropy": 0.0,
                "dominant_tag": null,
                "dominant_share": 0.0,
                "collapsed": false
            }
        }))
        .unwrap();
        assert_eq!(
            rig.config_error.as_deref(),
            Some("config.toml parse error: expected `=`")
        );

        let spot: SpotlightResponse = serde_json::from_value(serde_json::json!({
            "query": "test",
            "total": 0,
            "counts": {},
            "hits": [],
            "corrupt_raw_skipped": 3
        }))
        .unwrap();
        assert_eq!(spot.corrupt_raw_skipped, 3);

        // 9. Issues #50 & #51: backward-compat serde defaults AND populated visibility/linkage DTOs
        let legacy_ev: ItemEvidenceDetails = serde_json::from_value(serde_json::json!({
            "edges": [{
                "rel_type": "caused_by",
                "peer_id": "ep-1",
                "peer_title": "Legacy Peer",
                "peer_kind": "episode",
                "direction": "outgoing"
            }],
            "transitions": []
        }))
        .unwrap();
        assert_eq!(legacy_ev.edges[0].peer_visibility, "group");
        assert!(!legacy_ev.edges[0].peer_discreet);
        assert!(legacy_ev.edges[0].peer_author_agent.is_none());
        assert!(legacy_ev.linked_chapters.is_empty());
        assert!(legacy_ev.source_episodes.is_empty());

        let rich_ev: ItemEvidenceDetails = serde_json::from_value(serde_json::json!({
            "edges": [{
                "rel_type": "caused_by",
                "peer_id": "ep-priv",
                "peer_title": "Private Peer",
                "peer_kind": "episode",
                "direction": "incoming",
                "peer_author_agent": "neon",
                "peer_occurred_at": "2026-12-27T12:00:00Z",
                "peer_visibility": "private",
                "peer_discreet": true
            }],
            "transitions": [],
            "linked_chapters": [{
                "id": "ch-1",
                "level": "day",
                "title": "Chapter One",
                "author_agent": "neon",
                "start_date": "2026-12-26",
                "end_date": "2026-12-27"
            }],
            "source_episodes": [{
                "id": "ep-priv",
                "title": "Private Peer",
                "author_agent": "neon",
                "occurred_at": "2026-12-27T12:00:00Z",
                "local_date": "2026-12-27",
                "category": "engineering",
                "visibility": "private",
                "discreet": false
            }]
        }))
        .unwrap();
        assert_eq!(rich_ev.edges[0].peer_visibility, "private");
        assert!(rich_ev.edges[0].peer_discreet);
        assert_eq!(rich_ev.edges[0].peer_author_agent.as_deref(), Some("neon"));
        assert_eq!(rich_ev.linked_chapters.len(), 1);
        assert_eq!(rich_ev.source_episodes.len(), 1);
        assert_eq!(rich_ev.source_episodes[0].visibility, "private");
        assert!(legacy_ev.edges[0].peer_dream_kind.is_none());
        assert!(rich_ev.source_episodes[0].dream_kind.is_none());

        // 10. Issue #54: dream_kind / peer_dream_kind backward-compat defaults & populated DTOs
        let dream_ev: ItemEvidenceDetails = serde_json::from_value(serde_json::json!({
            "edges": [{
                "rel_type": "caused_by",
                "peer_id": "ep-dream-lab",
                "peer_title": "Dream-Time Run",
                "peer_kind": "episode",
                "direction": "outgoing",
                "peer_dream_kind": "dream_lab"
            }],
            "transitions": [],
            "source_episodes": [{
                "id": "ep-sleep",
                "title": "Sleep Pass",
                "author_agent": "qwen",
                "occurred_at": "2026-12-29T05:00:00Z",
                "local_date": "2026-12-29",
                "category": "engineering",
                "dream_kind": "dream"
            }]
        }))
        .unwrap();
        assert_eq!(
            dream_ev.edges[0].peer_dream_kind.as_deref(),
            Some("dream_lab")
        );
        assert_eq!(
            dream_ev.source_episodes[0].dream_kind.as_deref(),
            Some("dream")
        );
        assert!(legacy_ev.source_refs.is_empty());
        assert!(dream_ev.source_refs.is_empty());

        // 11. Issue #56: SourceAnchorRow backward-compat defaults & populated DTOs
        let anchored_ev: ItemEvidenceDetails = serde_json::from_value(serde_json::json!({
            "edges": [],
            "transitions": [],
            "source_refs": [{
                "conversation_id": "conv-56",
                "start_step": 0,
                "end_step": 4,
                "expected_count": 3,
                "found_count": 3,
                "span_digest": "deadbeef",
                "status": "verified",
                "thread_title": "Anchor Thread",
                "first_raw_id": "conv-56:0",
                "first_occurred_at": "2026-12-29T10:00:00Z",
                "first_author_agent": "neon",
                "first_workspace": "/tmp/ws",
                "first_model_name": "gemini-4-neon",
                "first_thread_kind": "direct"
            }]
        }))
        .unwrap();
        assert_eq!(anchored_ev.source_refs.len(), 1);
        assert_eq!(anchored_ev.source_refs[0].status, "verified");
        assert_eq!(
            anchored_ev.source_refs[0].first_author_agent.as_deref(),
            Some("neon")
        );

        let dream_hit: SpotlightHit = serde_json::from_value(serde_json::json!({
            "kind": "episode",
            "id": "ep-dream-lab",
            "title": "Dream-Time Run",
            "excerpt": "Explored T6030",
            "author_agent": "neon",
            "date": "2026-12-29",
            "occurred_at": "2026-12-29T05:00:00Z",
            "meta": "research",
            "score": 160,
            "dream_kind": "dream_lab"
        }))
        .unwrap();
        assert_eq!(dream_hit.dream_kind.as_deref(), Some("dream_lab"));
        let legacy_hit: SpotlightHit = serde_json::from_value(serde_json::json!({
            "kind": "episode",
            "id": "ep-old",
            "title": "Legacy Hit",
            "excerpt": "old daemon",
            "author_agent": "neon",
            "date": "2026-12-29",
            "occurred_at": "2026-12-29T05:00:00Z",
            "meta": "engineering",
            "score": 100
        }))
        .unwrap();
        assert!(legacy_hit.dream_kind.is_none());

        let legacy_hub: HubNode = serde_json::from_value(serde_json::json!({
            "id": "ep-1",
            "title": "Legacy Hub",
            "author_agent": "neon",
            "date": "2026-12-27",
            "degree": 2
        }))
        .unwrap();
        assert_eq!(legacy_hub.visibility, "group");
        assert!(!legacy_hub.discreet);

        let _ = std::fs::remove_dir_all(&root);
    }
}

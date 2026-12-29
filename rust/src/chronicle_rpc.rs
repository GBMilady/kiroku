//! Read-only `chronicle/*` JSON-RPC 2.0 methods owned exclusively by the Kiroku daemon.
//!
//! Serves Kiroku Desktop (over local Unix socket or authenticated Streamable HTTP) using
//! pooled `SQLITE_OPEN_READ_ONLY` WAL connections so Desktop UI reads never open
//! `chronicle.db` directly or stall behind daemon write locks.

use std::cmp::Ordering;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet, VecDeque};
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::Digest as _;

use crate::storage::ChronicleStore;

pub const MAX_RPC_LIMIT: usize = 1000;
const MAX_RPC_OFFSET: usize = 1_000_000;
const CANDIDATE_CAP: usize = 150;
const RAW_FTS_PREFILTER_LIMIT: i64 = 600;
const RAW_FALLBACK_SCAN_LIMIT: usize = 2000;
const CONSTELLATION_MAX_EPISODES: i64 = 1500;
const CONSTELLATION_MAX_CHAPTERS: i64 = 500;
const MAX_QUERY_CHARS: usize = 256;
const MAX_QUERY_TOKENS: usize = 32;
const MAX_NON_ASCII_FOLDS: usize = 16;
const EXCERPT_CHARS: usize = 180;

const STOCK_CATEGORIES: &[&str] = crate::models::EPISODE_CATEGORIES;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LineageCount {
    pub agent_id: String,
    pub display_name: String,
    pub episodes: i64,
    pub chapters: i64,
    pub pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActivityDay {
    pub date: String,
    pub total: i64,
    pub by_lineage: HashMap<String, i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverviewStats {
    pub db_path: String,
    pub db_size_bytes: u64,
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
    pub earliest_date: String,
    pub latest_date: String,
    pub lineages: Vec<LineageCount>,
    pub daily_activity: Vec<ActivityDay>,
    pub rss_mb: f64,
    pub has_rigor_schema: bool,
    pub rigor_tagged_count: i64,
    pub rigor_open_cues: i64,
    pub known_categories: Vec<String>,
    pub known_projects: Vec<String>,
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

fn default_visibility_group() -> String {
    "group".to_string()
}

fn visibility_for_scope(scope: &str) -> String {
    let trimmed = scope.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("group")
        || trimmed.eq_ignore_ascii_case("user")
    {
        "group".to_string()
    } else {
        "private".to_string()
    }
}

fn normalize_visibility(vis: Option<String>) -> String {
    match vis.as_deref().map(str::trim) {
        Some(v) if v.eq_ignore_ascii_case("private") => "private".to_string(),
        _ => "group".to_string(),
    }
}

/// Canonical SQL predicate matching structurally stamped sleep / dream-lab episodes.
/// Shared by `chronicle/list_episodes` (`dream_only = true`) and `chronicle/search` (`kind = "dream"`).
const DREAM_EPISODE_SQL_PREDICATE: &str = "dream_kind IN ('dream', 'dream_lab')";

fn normalize_dream_kind_opt(raw: Option<String>) -> Option<String> {
    crate::models::normalize_dream_kind(raw.as_deref()).map(str::to_string)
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
pub struct SpotlightHit {
    pub kind: String,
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

fn is_zero_usize(n: &usize) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpotlightResponse {
    pub query: String,
    pub total: usize,
    pub counts: HashMap<String, usize>,
    pub hits: Vec<SpotlightHit>,
    #[serde(default, skip_serializing_if = "is_zero_usize")]
    pub corrupt_raw_skipped: usize,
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
pub struct AgentBacklogRow {
    pub agent_id: String,
    pub pending_sessions: i64,
    pub unconsolidated_episodes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpsDbSnapshot {
    pub integrity_heads: Vec<IntegrityHeadRow>,
    pub backlog: Vec<AgentBacklogRow>,
    pub schema_version: i64,
    pub db_size_bytes: u64,
    pub pending_sessions_hint: i64,
    pub unconsolidated_episodes_hint: i64,
    pub activity_30d: Vec<ActivityDay>,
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
pub struct AgentRosterDb {
    pub agent_ids: Vec<String>,
    pub inferred_harnesses: HashMap<String, String>,
    pub inferred_profiles: HashMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SetupDbProbe {
    pub db_exists: bool,
    pub episodes: i64,
    pub raw_turns: i64,
}

#[derive(Debug)]
enum RpcErr {
    MethodNotFound(String),
    InvalidParams(String),
    ServerError(anyhow::Error),
}

impl RpcErr {
    fn code(&self) -> i64 {
        match self {
            Self::MethodNotFound(_) => -32601,
            Self::InvalidParams(_) => -32602,
            Self::ServerError(_) => -32000,
        }
    }

    fn message(&self) -> String {
        match self {
            Self::MethodNotFound(m) | Self::InvalidParams(m) => m.clone(),
            Self::ServerError(e) => e.to_string(),
        }
    }
}

impl From<anyhow::Error> for RpcErr {
    fn from(e: anyhow::Error) -> Self {
        Self::ServerError(e)
    }
}

/// Dispatch one of the 21 read-only `chronicle/*` RPC methods against `store`.
pub fn dispatch(store: &ChronicleStore, method: &str, params: &Value) -> Result<Value> {
    dispatch_typed(store, method, params).map_err(|e| anyhow!("{}", e.message()))
}

/// Handle a full JSON-RPC 2.0 `chronicle/*` request envelope, returning a JSON-RPC response object.
/// If the request has no `id` and `fallback_id` is `None` (HTTP notification), returns `None`.
pub fn handle_jsonrpc_chronicle(
    store: &ChronicleStore,
    req: &Value,
    fallback_id: Option<Value>,
) -> Option<Value> {
    let id = req.get("id").cloned().or(fallback_id)?;
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
    match dispatch_typed(store, method, &params) {
        Ok(result) => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result,
        })),
        Err(err) => Some(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": {
                "code": err.code(),
                "message": err.message(),
            },
        })),
    }
}

fn dispatch_typed(
    store: &ChronicleStore,
    method: &str,
    params: &Value,
) -> std::result::Result<Value, RpcErr> {
    if !params.is_null() && !params.is_object() {
        return Err(RpcErr::InvalidParams(
            "params must be a JSON object or null".to_string(),
        ));
    }

    let val = match method {
        "chronicle/overview" => {
            serde_json::to_value(rpc_overview(store)?).context("serialize chronicle/overview")?
        }
        "chronicle/index_progress" => serde_json::to_value(rpc_index_progress(store)?)
            .context("serialize chronicle/index_progress")?,
        "chronicle/list_episodes" => {
            let query = opt_str(params, "query");
            let author = opt_str(params, "author");
            let category = opt_str(params, "category");
            let epistemic_status = opt_str(params, "epistemic_status");
            let dream_only = params
                .get("dream_only")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let limit = parse_limit(params, 100, MAX_RPC_LIMIT);
            let offset = parse_offset(params);
            serde_json::to_value(rpc_list_episodes(
                store,
                query.as_deref(),
                author.as_deref(),
                category.as_deref(),
                epistemic_status.as_deref(),
                dream_only,
                limit,
                offset,
            )?)
            .context("serialize chronicle/list_episodes")?
        }
        "chronicle/list_chapters" => {
            let author = opt_str(params, "author");
            let query = opt_str(params, "query");
            let limit = parse_limit(params, 100, MAX_RPC_LIMIT);
            let offset = parse_offset(params);
            serde_json::to_value(rpc_list_chapters(
                store,
                author.as_deref(),
                query.as_deref(),
                limit,
                offset,
            )?)
            .context("serialize chronicle/list_chapters")?
        }
        "chronicle/chapter_detail" => {
            let id = req_str(params, "id")?;
            serde_json::to_value(rpc_chapter_detail(store, &id)?)
                .context("serialize chronicle/chapter_detail")?
        }
        "chronicle/search" => {
            let query = params
                .get("query")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let kind = opt_str(params, "kind");
            let limit = parse_limit(params, 60, MAX_RPC_LIMIT);
            serde_json::to_value(rpc_search(store, &query, kind.as_deref(), limit)?)
                .context("serialize chronicle/search")?
        }
        "chronicle/top_hubs" => {
            let limit = parse_limit(params, 12, MAX_RPC_LIMIT);
            let offset = parse_offset(params);
            serde_json::to_value(rpc_top_hubs(store, limit, offset)?)
                .context("serialize chronicle/top_hubs")?
        }
        "chronicle/causal_graph" => {
            let center_id = opt_str(params, "center_id");
            let max_hops = params
                .get("max_hops")
                .and_then(Value::as_u64)
                .map(|v| v.clamp(1, 4) as u8)
                .unwrap_or(2);
            serde_json::to_value(rpc_causal_graph(store, center_id.as_deref(), max_hops)?)
                .context("serialize chronicle/causal_graph")?
        }
        "chronicle/full_constellation" => serde_json::to_value(rpc_full_constellation(store)?)
            .context("serialize chronicle/full_constellation")?,
        "chronicle/list_core_sections" => serde_json::to_value(rpc_list_core_sections(store)?)
            .context("serialize chronicle/list_core_sections")?,
        "chronicle/core_history" => {
            let scope = req_str(params, "scope")?;
            let section = req_str(params, "section")?;
            serde_json::to_value(rpc_core_history(store, &scope, &section)?)
                .context("serialize chronicle/core_history")?
        }
        "chronicle/get_node" => {
            let kind = opt_str(params, "kind");
            let id = req_str(params, "id")?;
            serde_json::to_value(rpc_get_node(store, kind.as_deref(), &id)?)
                .context("serialize chronicle/get_node")?
        }
        "chronicle/list_facts" => {
            let include_retired = params
                .get("include_retired")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let latest_only = params
                .get("latest_only")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let epistemic_status = opt_str(params, "epistemic_status");
            let query = opt_str(params, "query");
            let limit = parse_limit(params, 200, MAX_RPC_LIMIT);
            let offset = parse_offset(params);
            serde_json::to_value(rpc_list_facts(
                store,
                include_retired,
                latest_only,
                epistemic_status.as_deref(),
                query.as_deref(),
                limit,
                offset,
            )?)
            .context("serialize chronicle/list_facts")?
        }
        "chronicle/fact_history" => {
            let subject = req_str(params, "subject")?;
            let predicate = req_str(params, "predicate")?;
            let scope = opt_str(params, "scope");
            serde_json::to_value(rpc_fact_history(
                store,
                &subject,
                &predicate,
                scope.as_deref(),
            )?)
            .context("serialize chronicle/fact_history")?
        }
        "chronicle/item_evidence" => {
            let item_type = req_str(params, "item_type")?;
            let item_id = req_str(params, "item_id")?;
            serde_json::to_value(rpc_item_evidence(store, &item_type, &item_id)?)
                .context("serialize chronicle/item_evidence")?
        }
        "chronicle/rigor_snapshot" => serde_json::to_value(rpc_rigor_snapshot(store)?)
            .context("serialize chronicle/rigor_snapshot")?,
        "chronicle/ops_db_snapshot" => serde_json::to_value(rpc_ops_db_snapshot(store)?)
            .context("serialize chronicle/ops_db_snapshot")?,
        "chronicle/list_raw_turns" => {
            let query = opt_str(params, "query");
            let limit = parse_limit(params, 100, MAX_RPC_LIMIT);
            let offset = parse_offset(params);
            serde_json::to_value(rpc_list_raw_turns(store, query.as_deref(), limit, offset)?)
                .context("serialize chronicle/list_raw_turns")?
        }
        "chronicle/raw_turn_content" => {
            let id = req_str(params, "id")?;
            let content = rpc_raw_turn_content(store, &id)?;
            json!({ "content": content })
        }
        "chronicle/agent_roster_db" => serde_json::to_value(rpc_agent_roster_db(store)?)
            .context("serialize chronicle/agent_roster_db")?,
        "chronicle/setup_db_probe" => serde_json::to_value(rpc_setup_db_probe(store)?)
            .context("serialize chronicle/setup_db_probe")?,
        _ => return Err(RpcErr::MethodNotFound(format!("unknown method: {method}"))),
    };
    Ok(val)
}

fn opt_str(params: &Value, key: &str) -> Option<String> {
    params
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn req_str(params: &Value, key: &str) -> std::result::Result<String, RpcErr> {
    opt_str(params, key)
        .ok_or_else(|| RpcErr::InvalidParams(format!("missing required string parameter '{key}'")))
}

fn parse_limit(params: &Value, default: usize, max: usize) -> usize {
    let raw = params.get("limit").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_u64().map(|u| u.min(i64::MAX as u64) as i64))
    });
    match raw {
        Some(n) => n.clamp(1, max as i64) as usize,
        None => default.clamp(1, max),
    }
}

fn parse_offset(params: &Value) -> usize {
    let raw = params.get("offset").and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_u64().map(|u| u.min(i64::MAX as u64) as i64))
    });
    match raw {
        Some(n) => n.clamp(0, MAX_RPC_OFFSET as i64) as usize,
        None => 0,
    }
}

// ============================================================================
// 1. chronicle/overview
// ============================================================================

fn rpc_overview(store: &ChronicleStore) -> Result<OverviewStats> {
    let db_path = store.config.db_path();
    let db_size_bytes = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);
    let db_size_mb = ((db_size_bytes as f64) / (1024.0 * 1024.0) * 10.0).round() / 10.0;

    store.with_read_conn(|conn| {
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

        let (earliest_date, latest_date): (String, String) = conn
            .query_row(
                "SELECT COALESCE(MIN(local_date), ''), COALESCE(MAX(local_date), '')
                 FROM episodes WHERE archived=0 AND local_date != ''",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or_default();

        let mut agent_names: HashMap<String, String> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT agent_id, display_name FROM agents")
            && let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for (id, name) in rows.flatten() {
                agent_names.insert(id, name);
            }
        }

        let mut ch_counts: HashMap<String, i64> = HashMap::new();
        if let Ok(mut stmt) = conn.prepare(
            "SELECT author_agent, count(*) FROM chapters WHERE archived=0 GROUP BY author_agent",
        ) && let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
        {
            for (a, c) in rows.flatten() {
                ch_counts.insert(a, c);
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

        let has_rigor_schema = has_column(conn, "episodes", "epistemic_status");
        let rigor_tagged_count: i64 = if has_rigor_schema {
            let ep_t: i64 = conn
                .query_row(
                    "SELECT count(*) FROM episodes WHERE archived=0 AND (epistemic_status IS NOT NULL OR investigation_status IS NOT NULL)",
                    [],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let f_t: i64 = if has_column(conn, "facts", "epistemic_status") {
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
        let rigor_open_cues: i64 = if has_table(conn, "rigor_cues") {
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
            STOCK_CATEGORIES.iter().map(|c| (*c).to_string()).collect();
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

        let daily_activity = load_activity_days(conn, 30);

        Ok(OverviewStats {
            db_path: db_path.display().to_string(),
            db_size_bytes,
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
            earliest_date,
            latest_date,
            lineages,
            daily_activity,
            rss_mb: 0.0,
            has_rigor_schema,
            rigor_tagged_count,
            rigor_open_cues,
            known_categories: categories.into_iter().collect(),
            known_projects: projects.into_iter().collect(),
        })
    })
}

// ============================================================================
// 2. chronicle/index_progress
// ============================================================================

fn rpc_index_progress(store: &ChronicleStore) -> Result<IndexProgressSnapshot> {
    let effective = store.config.embedder_from_disk_file_or_self();
    let embed_lock_active = is_embed_lock_active(&store.config.data_dir);
    let backend = effective.embedding_backend.clone();
    let embeddings_enabled = !matches!(
        backend.trim().to_ascii_lowercase().as_str(),
        "none" | "disabled" | "off" | "fts"
    );
    let model = resolve_canonical_embedder_model(&effective.embedding_model);
    let expected_dims = effective.embedding_dims.unwrap_or(0) as i64;

    store.with_read_conn(|conn| {
        let has_embeddings = has_table(conn, "embeddings");
        let has_chunk_ix = has_embeddings && has_column(conn, "embeddings", "chunk_ix");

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
            if !has_table(conn, tbl) {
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
                conn.query_row(&sql, params![scope, &model, expected_dims], |r| r.get(0))
                    .unwrap_or(0)
                    .clamp(0, total)
            } else {
                let sql = format!(
                    "SELECT COUNT(DISTINCT e.item_id) FROM {tbl} t \
                     INNER JOIN embeddings e \
                       ON e.item_type = ?1 AND e.item_id = t.id \
                     WHERE e.model = ?2 AND (?3 = 0 OR e.dims = ?3)"
                );
                conn.query_row(&sql, params![scope, &model, expected_dims], |r| r.get(0))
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
    })
}

// ============================================================================
// 3. chronicle/list_episodes
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn rpc_list_episodes(
    store: &ChronicleStore,
    query: Option<&str>,
    author: Option<&str>,
    category: Option<&str>,
    epistemic_status: Option<&str>,
    dream_only: bool,
    limit: usize,
    offset: usize,
) -> Result<Vec<EpisodeRow>> {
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
    let lim = limit.clamp(1, MAX_RPC_LIMIT) as i64;
    let off = offset.min(MAX_RPC_OFFSET) as i64;

    store.with_read_conn(|conn| {
        let link_counts = load_link_counts(conn);
        let has_rigor = has_column(conn, "episodes", "epistemic_status");
        if ep_status.is_some() && !has_rigor {
            return Ok(Vec::new());
        }
        let rigor_cols = if has_rigor {
            "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };
        let vis_col = if has_column(conn, "episodes", "visibility") {
            "COALESCE(visibility, 'group')"
        } else {
            "'group'"
        };
        let discreet_col = if has_column(conn, "episodes", "discreet") {
            "COALESCE(discreet, 0)"
        } else {
            "0"
        };
        let has_dream_kind = has_column(conn, "episodes", "dream_kind");
        let dream_kind_col = if has_dream_kind { "dream_kind" } else { "NULL" };
        let status_clause = if has_rigor {
            "AND (?3 IS NULL OR epistemic_status = ?3 OR investigation_status = ?3)"
        } else {
            ""
        };
        let dream_clause = if dream_only {
            if has_dream_kind {
                format!("AND {DREAM_EPISODE_SQL_PREDICATE}")
            } else {
                "AND 0".to_string()
            }
        } else {
            String::new()
        };

        let mut args = SqlArgs::default();
        args.bind(author.map(str::to_string));
        args.bind(category.map(str::to_string));
        args.bind(ep_status.map(str::to_string));
        args.bind(lim);
        args.bind(off);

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
                    {rigor_cols}, {vis_col}, {discreet_col}, {dream_kind_col}
             FROM episodes
             WHERE archived = 0
               AND (?1 IS NULL OR author_agent = ?1)
               AND (?2 IS NULL OR category = ?2)
               {status_clause}
               {dream_clause}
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
    })
}

// ============================================================================
// 4. chronicle/list_chapters
// ============================================================================

fn rpc_list_chapters(
    store: &ChronicleStore,
    author: Option<&str>,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> Result<Vec<ChapterDetail>> {
    let author = author
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let q = query.map(str::trim).filter(|s| !s.is_empty());
    let lim = limit.clamp(1, MAX_RPC_LIMIT) as i64;
    let off = offset.min(MAX_RPC_OFFSET) as i64;

    store.with_read_conn(|conn| {
        if !has_table(conn, "chapters") {
            return Ok(Vec::new());
        }
        let mut args = SqlArgs::default();
        args.bind(author.map(str::to_string));
        args.bind(lim);
        args.bind(off);

        let (match_clause, rank) = match q.and_then(SearchQuery::parse) {
            Some(sq) => (
                format!("AND {}", CHAPTER_SOURCE.match_sql(&sq, &mut args)),
                format!("{} DESC,", CHAPTER_SOURCE.rank_sql(&sq, &mut args)),
            ),
            None => (String::new(), String::new()),
        };

        let sql = format!(
            "SELECT id, title, summary, author_agent, level, start_date, end_date,
                    tags_json, created_at
             FROM chapters
             WHERE archived = 0
               AND (?1 IS NULL OR author_agent = ?1)
               {match_clause}
             ORDER BY {rank} end_date DESC, start_date DESC, created_at DESC, id
             LIMIT ?2 OFFSET ?3"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(args.0), |r| {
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
    })
}

// ============================================================================
// 5. chronicle/chapter_detail
// ============================================================================

fn rpc_chapter_detail(store: &ChronicleStore, id: &str) -> Result<ChapterDetail> {
    store.with_read_conn(|conn| {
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
    })
}

// ============================================================================
// 6. chronicle/search
// ============================================================================

enum OwnedRawContent {
    Null,
    Text(String),
    Blob(Vec<u8>),
}

struct CollectedRawRow {
    id: String,
    conversation_id: String,
    occurred_at: String,
    role: String,
    local_date: String,
    title: String,
    workspace: String,
    author_agent: String,
    model_name: String,
    content: OwnedRawContent,
}

fn collect_raw_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<CollectedRawRow> {
    let content = match r.get_ref(9)? {
        rusqlite::types::ValueRef::Null => OwnedRawContent::Null,
        rusqlite::types::ValueRef::Text(b) => {
            OwnedRawContent::Text(String::from_utf8_lossy(b).into_owned())
        }
        rusqlite::types::ValueRef::Blob(b) => OwnedRawContent::Blob(b.to_vec()),
        rusqlite::types::ValueRef::Integer(i) => OwnedRawContent::Text(i.to_string()),
        rusqlite::types::ValueRef::Real(f) => OwnedRawContent::Text(f.to_string()),
    };
    Ok(CollectedRawRow {
        id: r.get(0)?,
        conversation_id: r.get(1)?,
        occurred_at: r.get(2)?,
        role: r.get(3)?,
        local_date: r.get(4)?,
        title: r.get(5)?,
        workspace: r.get(6)?,
        author_agent: r.get(7)?,
        model_name: r.get(8)?,
        content,
    })
}

fn decode_owned_raw_content(content: &OwnedRawContent) -> Result<String> {
    match content {
        OwnedRawContent::Null => Ok(String::new()),
        OwnedRawContent::Text(s) => Ok(s.clone()),
        OwnedRawContent::Blob(b) => Ok(ChronicleStore::decode_raw_content(
            rusqlite::types::ValueRef::Blob(b.as_slice()),
        )?),
    }
}

fn collect_raw_candidates_in_tx(
    conn: &Connection,
    sq: &SearchQuery,
) -> Result<Vec<CollectedRawRow>> {
    if !has_table(conn, "raw_index") {
        return Ok(Vec::new());
    }
    let mut rows_out: Vec<CollectedRawRow> = Vec::new();
    if let Some(mut rowids) = prefilter_raw_index_rowids(conn, sq) {
        // FTS5 only indexes `thread_title` and `content`, NOT `workspace` / `author_agent` / `model_name`.
        // Always union bounded metadata candidate rowids (AND-first, fallback OR, capped at
        // `RAW_FTS_PREFILTER_LIMIT`) with FTS rowids so metadata matches are never shadowed when
        // FTS returns >= 1 hit.
        if !sq.tokens.is_empty() {
            let mut conds: Vec<String> = Vec::new();
            let mut sql_params: Vec<SqlValue> = Vec::new();
            for tok in &sq.tokens {
                let escaped = tok
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                let pat = format!("%{escaped}%");
                let p_idx = sql_params.len() + 1;
                conds.push(format!(
                    "(lower(ifnull(workspace, '')) LIKE ?{p_idx} ESCAPE '\\' \
                      OR lower(ifnull(author_agent, '')) LIKE ?{p_idx} ESCAPE '\\' \
                      OR lower(ifnull(model_name, '')) LIKE ?{p_idx} ESCAPE '\\')"
                ));
                sql_params.push(SqlValue::Text(pat));
            }
            let lim_idx = sql_params.len() + 1;
            sql_params.push(SqlValue::Integer(RAW_FTS_PREFILTER_LIMIT));

            let and_sql = format!(
                "SELECT rowid FROM raw_index
                 WHERE {}
                 ORDER BY rowid DESC
                 LIMIT ?{lim_idx}",
                conds.join(" AND ")
            );
            let mut meta_rowids: Vec<i64> = {
                let mut stmt = conn.prepare(&and_sql)?;
                stmt.query_map(params_from_iter(sql_params.iter()), |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<i64>>>()?
            };
            if meta_rowids.is_empty() && conds.len() > 1 {
                let or_sql = format!(
                    "SELECT rowid FROM raw_index
                     WHERE {}
                     ORDER BY rowid DESC
                     LIMIT ?{lim_idx}",
                    conds.join(" OR ")
                );
                let mut stmt = conn.prepare(&or_sql)?;
                meta_rowids = stmt
                    .query_map(params_from_iter(sql_params.iter()), |r| r.get(0))?
                    .collect::<rusqlite::Result<Vec<i64>>>()?;
            }
            if !meta_rowids.is_empty() {
                rowids.extend(meta_rowids);
                rowids.sort_unstable_by(|a, b| b.cmp(a));
                rowids.dedup();
            }
        }
        if !rowids.is_empty() {
            let mut stmt = conn.prepare(
                "SELECT id, ifnull(conversation_id, ''), ifnull(occurred_at, ''), ifnull(role, ''),
                        ifnull(local_date, ''), ifnull(thread_title, ''), ifnull(workspace, ''),
                        ifnull(author_agent, ''), ifnull(model_name, ''), content
                 FROM raw_index
                 WHERE rowid = ?1",
            )?;
            for rowid in rowids {
                let mut rows = stmt.query(params![rowid])?;
                if let Some(r) = rows.next()? {
                    rows_out.push(collect_raw_row(r)?);
                }
            }
        }
        return Ok(rows_out);
    }

    // Fallback when raw_index_fts is absent/unpopulated or query yields no FTS5 tokens
    // (e.g. pure punctuation): collect bounded newest rows under the read txn.
    let mut stmt = conn.prepare(
        "SELECT id, ifnull(conversation_id, ''), ifnull(occurred_at, ''), ifnull(role, ''),
                ifnull(local_date, ''), ifnull(thread_title, ''), ifnull(workspace, ''),
                ifnull(author_agent, ''), ifnull(model_name, ''), content
         FROM raw_index
         ORDER BY rowid DESC
         LIMIT ?1",
    )?;
    let mut rows = stmt.query(params![RAW_FALLBACK_SCAN_LIMIT as i64])?;
    while let Some(r) = rows.next()? {
        rows_out.push(collect_raw_row(r)?);
    }
    Ok(rows_out)
}

fn rpc_search(
    store: &ChronicleStore,
    query: &str,
    kind: Option<&str>,
    limit: usize,
) -> Result<SpotlightResponse> {
    const BASE_KINDS: [&str; 5] = ["episode", "chapter", "fact", "core", "raw"];
    const FILTER_KINDS: [&str; 6] = ["episode", "dream", "chapter", "fact", "core", "raw"];
    let kind = kind.map(str::trim).filter(|k| FILTER_KINDS.contains(k));
    let mut counts: HashMap<String, usize> =
        FILTER_KINDS.iter().map(|k| ((*k).to_string(), 0)).collect();
    let Some(sq) = SearchQuery::parse(query) else {
        return Ok(SpotlightResponse {
            query: query.trim().to_string(),
            total: 0,
            counts,
            hits: Vec::new(),
            corrupt_raw_skipped: 0,
        });
    };

    // Collect SQL hits + raw candidate blobs in a single read snapshot, then release the SQLite
    // read transaction & pooled connection BEFORE running Zstd decompression in Rust.
    let (mut found, collected_raw) = store.with_read_conn(|conn| {
        let tx = conn.unchecked_transaction()?;
        let mut found: Vec<SearchCandidate> = Vec::new();

        for src in SQL_SEARCH_SOURCES {
            let ids = src.matching_rowids(&tx, &sq)?;
            counts.insert(src.kind.to_string(), ids.len());
            if src.kind == "episode" {
                let dream_ids = if has_column(&tx, "episodes", "dream_kind") {
                    src.matching_rowids_filtered(&tx, &sq, Some(DREAM_EPISODE_SQL_PREDICATE))?
                } else {
                    Vec::new()
                };
                counts.insert("dream".to_string(), dream_ids.len());
                if kind == Some("dream") {
                    src.load_candidates(&tx, &sq, &dream_ids, &mut found)?;
                } else if kind.is_none() || kind == Some("episode") {
                    src.load_candidates(&tx, &sq, &ids, &mut found)?;
                }
            } else if kind.is_none_or(|k| k == src.kind) {
                src.load_candidates(&tx, &sq, &ids, &mut found)?;
            }
        }

        let collected_raw = collect_raw_candidates_in_tx(&tx, &sq)?;
        drop(tx);
        Ok((found, collected_raw))
    })?;

    // Decode Zstd/TEXT raw turns outside SQLite transaction; skip+count individual corrupt rows.
    let raw_wanted = kind.is_none_or(|k| k == "raw");
    let (raw_count, corrupt_raw_skipped) =
        decode_and_match_raw_rows(collected_raw, &sq, raw_wanted, &mut found);
    if corrupt_raw_skipped > 0 {
        eprintln!(
            "[kiroku] warning: chronicle/search skipped {corrupt_raw_skipped} corrupt raw_index row(s) during Zstd decode"
        );
    }
    counts.insert("raw".to_string(), raw_count);

    found.sort_by(|a, b| {
        b.hit
            .score
            .cmp(&a.hit.score)
            .then_with(|| b.hit.occurred_at.cmp(&a.hit.occurred_at))
            .then_with(|| a.hit.kind.cmp(&b.hit.kind))
            .then_with(|| a.hit.id.cmp(&b.hit.id))
    });
    found.truncate(limit.clamp(1, MAX_RPC_LIMIT));

    // `dream` is a subset of `episode`, so sum only the 5 disjoint base kinds for `total`.
    let total = BASE_KINDS
        .iter()
        .map(|k| counts.get(*k).copied().unwrap_or(0))
        .sum();

    Ok(SpotlightResponse {
        query: query.trim().to_string(),
        total,
        counts,
        hits: found.into_iter().map(|c| c.into_hit(&sq)).collect(),
        corrupt_raw_skipped,
    })
}

struct WorstFirstCandidate(SearchCandidate);

impl WorstFirstCandidate {
    fn cmp_key(&self, other: &Self) -> Ordering {
        // Higher Ordering = WORSE candidate so BinaryHeap::peek()/pop() evicts the worst kept item.
        // Matches final sort order: score DESC, occurred_at DESC, id ASC.
        other
            .0
            .hit
            .score
            .cmp(&self.0.hit.score)
            .then_with(|| other.0.hit.occurred_at.cmp(&self.0.hit.occurred_at))
            .then_with(|| self.0.hit.id.cmp(&other.0.hit.id))
    }
}

impl PartialEq for WorstFirstCandidate {
    fn eq(&self, other: &Self) -> bool {
        self.cmp_key(other) == Ordering::Equal
    }
}

impl Eq for WorstFirstCandidate {}

impl PartialOrd for WorstFirstCandidate {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for WorstFirstCandidate {
    fn cmp(&self, other: &Self) -> Ordering {
        self.cmp_key(other)
    }
}

fn push_bounded_candidate(
    heap: &mut BinaryHeap<WorstFirstCandidate>,
    candidate: SearchCandidate,
    cap: usize,
) {
    if cap == 0 {
        return;
    }
    let wrapped = WorstFirstCandidate(candidate);
    if heap.len() < cap {
        heap.push(wrapped);
    } else if let Some(worst) = heap.peek()
        && wrapped < *worst
    {
        heap.pop();
        heap.push(wrapped);
    }
}

fn build_raw_fts_queries(sq: &SearchQuery) -> Option<(String, Option<String>)> {
    let mut clauses: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for tok in &sq.tokens {
        let alnum_parts: Vec<&str> = tok
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect();
        if alnum_parts.is_empty() {
            continue;
        }
        let phrase = alnum_parts.join(" ");
        if seen.insert(phrase.clone()) {
            // Double-quoting alphanumeric-only segments prevents FTS5 syntax/operator injection.
            // Combining exact phrase (porter-stemmed) with prefix match handles both stemmed forms
            // ("running" -> "run") and prefix substrings ("telemet" -> "telemetry").
            if alnum_parts.len() == 1 {
                clauses.push(format!("(\"{phrase}\" OR \"{phrase}\"*)"));
            } else {
                let prefix_phrase = alnum_parts
                    .iter()
                    .enumerate()
                    .map(|(idx, part)| {
                        if idx + 1 == alnum_parts.len() {
                            format!("\"{part}\"*")
                        } else {
                            format!("\"{part}\"")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" + ");
                clauses.push(format!("(\"{phrase}\" OR ({prefix_phrase}))"));
            }
        }
    }

    if clauses.is_empty() {
        return None;
    }
    let and_q = clauses.join(" AND ");
    let or_q = (clauses.len() > 1).then(|| clauses.join(" OR "));
    Some((and_q, or_q))
}

fn raw_index_fts_ready(conn: &Connection) -> bool {
    if !has_table(conn, "raw_index_fts") {
        return false;
    }
    // O(1) check on contentless FTS5 docsize table so unpopulated FTS falls back cleanly.
    if has_table(conn, "raw_index_fts_docsize") {
        let has_fts_rows = conn
            .query_row("SELECT 1 FROM raw_index_fts_docsize LIMIT 1", [], |_| {
                Ok(true)
            })
            .unwrap_or(false);
        if has_fts_rows {
            return true;
        }
        let has_raw_rows = conn
            .query_row("SELECT 1 FROM raw_index LIMIT 1", [], |_| Ok(true))
            .unwrap_or(false);
        return !has_raw_rows;
    }
    true
}

fn prefilter_raw_index_rowids(conn: &Connection, sq: &SearchQuery) -> Option<Vec<i64>> {
    if !raw_index_fts_ready(conn) {
        return None;
    }
    let (and_q, or_q) = build_raw_fts_queries(sq)?;
    let mut stmt = conn
        .prepare(
            "SELECT rowid FROM raw_index_fts
             WHERE raw_index_fts MATCH ?1
             ORDER BY bm25(raw_index_fts, 0.0, 2.0, 1.0, 0.05, 0.0) ASC, rowid DESC
             LIMIT ?2",
        )
        .ok()?;
    let mut rowids: Vec<i64> = stmt
        .query_map(params![and_q, RAW_FTS_PREFILTER_LIMIT], |r| r.get(0))
        .ok()?
        .collect::<rusqlite::Result<Vec<i64>>>()
        .ok()?;
    if rowids.is_empty()
        && let Some(or_expr) = or_q
        && let Ok(rows) = stmt.query_map(params![or_expr, RAW_FTS_PREFILTER_LIMIT], |r| r.get(0))
        && let Ok(or_ids) = rows.collect::<rusqlite::Result<Vec<i64>>>()
    {
        rowids = or_ids;
    }
    // Sort descending so identical re-ingested rows collapse deterministically to max(rowid).
    rowids.sort_unstable_by(|a, b| b.cmp(a));
    rowids.dedup();
    Some(rowids)
}

fn decode_and_match_raw_rows(
    rows: Vec<CollectedRawRow>,
    sq: &SearchQuery,
    wanted: bool,
    out: &mut Vec<SearchCandidate>,
) -> (usize, usize) {
    let mut seen: HashSet<(String, String, String, [u8; 32])> = HashSet::new();
    let mut total_matches: usize = 0;
    let mut corrupt_skipped: usize = 0;
    let mut top_k: BinaryHeap<WorstFirstCandidate> =
        BinaryHeap::with_capacity(if wanted { CANDIDATE_CAP + 1 } else { 0 });

    for row in rows {
        let body = match decode_owned_raw_content(&row.content) {
            Ok(text) => text,
            Err(_) => {
                corrupt_skipped += 1;
                continue;
            }
        };
        let extra = format!("{} {} {}", row.workspace, row.author_agent, row.model_name);
        if !raw_row_matches(sq, &row.title, &body, &extra) {
            continue;
        }
        let body_hash: [u8; 32] = sha2::Sha256::digest(body.as_bytes()).into();
        if !seen.insert((
            row.conversation_id,
            row.occurred_at.clone(),
            row.role,
            body_hash,
        )) {
            continue;
        }
        total_matches += 1;

        if wanted {
            let meta = if row.workspace.trim().is_empty()
                || row.workspace.trim().eq_ignore_ascii_case("unknown")
            {
                String::new()
            } else {
                row.workspace
            };
            let score = sq.score(&row.title, &body, false);
            push_bounded_candidate(
                &mut top_k,
                SearchCandidate {
                    hit: SpotlightHit {
                        kind: "raw".to_string(),
                        id: row.id,
                        title: row.title,
                        excerpt: String::new(),
                        author_agent: row.author_agent,
                        date: row.local_date,
                        occurred_at: row.occurred_at,
                        meta,
                        score,
                        visibility: default_visibility_group(),
                        discreet: false,
                        dream_kind: None,
                    },
                    body,
                    extra,
                },
                CANDIDATE_CAP,
            );
        }
    }

    if wanted && !top_k.is_empty() {
        let mut candidates: Vec<SearchCandidate> = top_k.into_iter().map(|w| w.0).collect();
        candidates.sort_by(|a, b| {
            b.hit
                .score
                .cmp(&a.hit.score)
                .then_with(|| b.hit.occurred_at.cmp(&a.hit.occurred_at))
                .then_with(|| a.hit.id.cmp(&b.hit.id))
        });
        out.extend(candidates);
    }

    (total_matches, corrupt_skipped)
}

fn raw_row_matches(sq: &SearchQuery, title: &str, body: &str, extra: &str) -> bool {
    let title_f = fold_text(title);
    let extra_f = fold_text(extra);
    if sq
        .tokens
        .iter()
        .all(|t| title_f.contains(t.as_str()) || extra_f.contains(t.as_str()))
    {
        return true;
    }
    let body_f = fold_text(body);
    sq.tokens.iter().all(|t| {
        title_f.contains(t.as_str()) || extra_f.contains(t.as_str()) || body_f.contains(t.as_str())
    })
}

// ============================================================================
// 7. chronicle/top_hubs
// ============================================================================

fn rpc_top_hubs(store: &ChronicleStore, limit: usize, offset: usize) -> Result<Vec<HubNode>> {
    store.with_read_conn(|conn| query_top_hubs(conn, limit, offset))
}

fn query_top_hubs(conn: &Connection, limit: usize, offset: usize) -> Result<Vec<HubNode>> {
    let ep_vis_expr = if has_column(conn, "episodes", "visibility") {
        "COALESCE(e.visibility, 'group')"
    } else {
        "'group'"
    };
    let ep_discreet_expr = if has_column(conn, "episodes", "discreet") {
        "COALESCE(e.discreet, 0)"
    } else {
        "0"
    };
    let ep_dream_expr = if has_column(conn, "episodes", "dream_kind") {
        "e.dream_kind"
    } else {
        "NULL"
    };
    let sql = format!(
        "WITH deg AS (
            SELECT src_id AS nid FROM causal_links
            UNION ALL
            SELECT target_id AS nid FROM causal_links
         ),
         counts AS (
            SELECT nid, count(*) AS c FROM deg GROUP BY nid
         )
         SELECT c.nid,
                COALESCE(
                    e.title,
                    ch.title,
                    CASE WHEN f.id IS NOT NULL THEN f.subject || '.' || f.predicate END,
                    c.nid
                ) AS title,
                COALESCE(e.author_agent, ch.author_agent, f.author_agent, 'group') AS author,
                COALESCE(e.local_date, ch.end_date, substr(f.valid_from, 1, 10), '') AS dt,
                c.c,
                CASE
                    WHEN e.id IS NOT NULL THEN {ep_vis_expr}
                    WHEN f.id IS NOT NULL AND lower(trim(f.scope)) NOT IN ('group', 'user', '') THEN 'private'
                    ELSE 'group'
                END AS vis,
                CASE
                    WHEN e.id IS NOT NULL THEN {ep_discreet_expr}
                    ELSE 0
                END AS disc,
                CASE
                    WHEN e.id IS NOT NULL THEN {ep_dream_expr}
                    ELSE NULL
                END AS ep_dream
         FROM counts c
         LEFT JOIN episodes e ON e.id = c.nid
         LEFT JOIN chapters ch ON ch.id = c.nid
         LEFT JOIN facts f ON f.id = c.nid
         ORDER BY c.c DESC, dt DESC, c.nid ASC
         LIMIT ?1 OFFSET ?2"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt
        .query_map(
            params![
                limit.clamp(1, MAX_RPC_LIMIT) as i64,
                offset.min(MAX_RPC_OFFSET) as i64,
            ],
            |r| {
                let title: String = r.get(1)?;
                let vis_raw: Option<String> = r.get(5)?;
                let disc_i: i64 = r.get(6)?;
                let dream_raw: Option<String> = r.get(7)?;
                Ok(HubNode {
                    id: r.get(0)?,
                    title,
                    author_agent: r.get(2)?,
                    date: r.get(3)?,
                    degree: r.get(4)?,
                    visibility: normalize_visibility(vis_raw),
                    discreet: disc_i != 0,
                    dream_kind: normalize_dream_kind_opt(dream_raw),
                })
            },
        )?
        .flatten()
        .collect();
    Ok(rows)
}

// ============================================================================
// 8. chronicle/causal_graph
// ============================================================================

fn rpc_causal_graph(
    store: &ChronicleStore,
    center_id: Option<&str>,
    max_hops: u8,
) -> Result<CausalGraph> {
    let max_hops = max_hops.clamp(1, 4);
    let max_nodes: usize = match max_hops {
        1 => 20,
        2 => 26,
        3 => 52,
        _ => 84,
    };
    store.with_read_conn(|conn| {
        let start_id = match center_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => id.to_string(),
            None => query_top_hubs(conn, 1, 0)?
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

        // Configurable 1..=4 hop BFS with depth-scaled node budget (2-hop default stays 26 nodes)
        let mut hops: HashMap<String, u8> = HashMap::new();
        let mut q: VecDeque<(String, u8)> = VecDeque::new();
        hops.insert(start_id.clone(), 0);
        q.push_back((start_id.clone(), 0));

        let mut kept_edges: Vec<CausalEdge> = Vec::new();
        let mut seen_edges: HashSet<(String, String, String)> = HashSet::new();

        while let Some((curr, dist)) = q.pop_front() {
            if dist >= max_hops {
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
                    if !hops.contains_key(&nb) && hops.len() < max_nodes {
                        hops.insert(nb.clone(), dist + 1);
                        q.push_back((nb, dist + 1));
                    }
                }
            }
        }

        kept_edges.retain(|e| hops.contains_key(&e.src_id) && hops.contains_key(&e.target_id));

        let has_rigor = has_column(conn, "episodes", "epistemic_status");
        let mut nodes: Vec<GraphNode> = Vec::with_capacity(hops.len());
        for (nid, hop) in hops {
            nodes.push(lookup_node(conn, &nid, hop, has_rigor));
        }
        nodes.sort_by(|a, b| a.hop.cmp(&b.hop).then_with(|| a.id.cmp(&b.id)));
        let has_rigor_data = graph_has_rigor_data(&nodes, &kept_edges);

        Ok(CausalGraph {
            center_id: start_id,
            nodes,
            edges: kept_edges,
            has_rigor_data,
        })
    })
}

// ============================================================================
// 9. chronicle/full_constellation
// ============================================================================

fn rpc_full_constellation(store: &ChronicleStore) -> Result<CausalGraph> {
    store.with_read_conn(|conn| {
        let has_rigor = has_column(conn, "episodes", "epistemic_status");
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

        let mut ch_stmt = conn.prepare(
            "WITH deg AS (
                SELECT src_id AS nid FROM causal_links
                UNION ALL
                SELECT target_id AS nid FROM causal_links
             ),
             counts AS (
                SELECT nid, count(*) AS c FROM deg GROUP BY nid
             )
             SELECT id, title, author_agent, end_date, level, summary
             FROM (
                SELECT ch.id, ch.title, ch.author_agent, ch.end_date, ch.level, ch.summary
                FROM chapters ch
                LEFT JOIN counts d ON d.nid = ch.id
                WHERE ch.archived = 0
                ORDER BY
                    CASE WHEN COALESCE(d.c, 0) >= 4 THEN 0
                         WHEN COALESCE(d.c, 0) >= 1 THEN 1
                         ELSE 2 END ASC,
                    ch.end_date DESC,
                    COALESCE(d.c, 0) DESC
                LIMIT ?1
             )
             ORDER BY end_date ASC",
        )?;
        let ch_rows = ch_stmt.query_map(params![CONSTELLATION_MAX_CHAPTERS], |r| {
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
                visibility: default_visibility_group(),
                discreet: false,
                dream_kind: None,
            })
        })?;
        for n in ch_rows.flatten() {
            seen.insert(n.id.clone());
            nodes.push(n);
        }

        let ep_rigor_cols = if has_rigor {
            "e.epistemic_status, e.investigation_status, e.evidence_basis, e.evidence_ref, e.rival_refutation, e.reconsider_if"
        } else {
            "NULL AS epistemic_status, NULL AS investigation_status, NULL AS evidence_basis, NULL AS evidence_ref, NULL AS rival_refutation, NULL AS reconsider_if"
        };
        let ep_vis_col = if has_column(conn, "episodes", "visibility") {
            "COALESCE(e.visibility, 'group') AS visibility"
        } else {
            "'group' AS visibility"
        };
        let ep_discreet_col = if has_column(conn, "episodes", "discreet") {
            "COALESCE(e.discreet, 0) AS discreet"
        } else {
            "0 AS discreet"
        };
        let ep_dream_col = if has_column(conn, "episodes", "dream_kind") {
            "e.dream_kind AS dream_kind"
        } else {
            "NULL AS dream_kind"
        };
        let ep_sql = format!(
            "WITH deg AS (
                SELECT src_id AS nid FROM causal_links
                UNION ALL
                SELECT target_id AS nid FROM causal_links
             ),
             counts AS (
                SELECT nid, count(*) AS c FROM deg GROUP BY nid
             )
             SELECT id, title, author_agent, local_date, category, narrative, pinned,
                    epistemic_status, investigation_status, evidence_basis,
                    evidence_ref, rival_refutation, reconsider_if,
                    visibility, discreet, dream_kind
             FROM (
                SELECT e.id, e.title, e.author_agent, e.local_date, e.category, e.narrative, e.pinned,
                       e.occurred_at, {ep_rigor_cols}, {ep_vis_col}, {ep_discreet_col}, {ep_dream_col}
                FROM episodes e
                LEFT JOIN counts d ON d.nid = e.id
                WHERE e.archived = 0
                ORDER BY
                    CASE WHEN e.pinned != 0 OR COALESCE(d.c, 0) >= 4 THEN 0
                         WHEN COALESCE(d.c, 0) >= 1 THEN 1
                         ELSE 2 END ASC,
                    e.occurred_at DESC,
                    COALESCE(d.c, 0) DESC
                LIMIT ?1
             )
             ORDER BY occurred_at ASC"
        );
        let mut ep_stmt = conn.prepare(&ep_sql)?;
        let ep_rows = ep_stmt.query_map(params![CONSTELLATION_MAX_EPISODES], |r| {
            let id: String = r.get(0)?;
            let title: String = r.get(1)?;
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
            let vis_raw: Option<String> = r.get(13)?;
            let disc_i: i64 = r.get(14)?;
            let dream_raw: Option<String> = r.get(15)?;
            Ok(GraphNode {
                id,
                kind: "episode".to_string(),
                title,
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
                visibility: normalize_visibility(vis_raw),
                discreet: disc_i != 0,
                dream_kind: normalize_dream_kind_opt(dream_raw),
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
    })
}

// ============================================================================
// 10. chronicle/list_core_sections
// ============================================================================

fn rpc_list_core_sections(store: &ChronicleStore) -> Result<Vec<CoreSectionRow>> {
    store.with_read_conn(|conn| {
        let has_history = has_table(conn, "core_memory_history");
        let has_author = has_history && has_column(conn, "core_memory_history", "author_agent");

        let mut latest_authors: HashMap<(String, String), String> = HashMap::new();
        if has_author
            && let Ok(mut h_stmt) = conn.prepare(
                "SELECT scope, section, author_agent
                 FROM core_memory_history
                 WHERE author_agent IS NOT NULL AND trim(author_agent) != ''
                 ORDER BY version DESC, id DESC",
            )
            && let Ok(h_rows) = h_stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })
        {
            for (scope, section, author) in h_rows.flatten() {
                let trimmed = author.trim();
                if !trimmed.is_empty() {
                    latest_authors
                        .entry((scope, section))
                        .or_insert_with(|| trimmed.to_string());
                }
            }
        }

        let mut history_counts: HashMap<(String, String), i64> = HashMap::new();
        if has_history
            && let Ok(mut c_stmt) = conn.prepare(
                "SELECT scope, section, COUNT(*)
                 FROM core_memory_history
                 GROUP BY scope, section",
            )
            && let Ok(c_rows) = c_stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                ))
            })
        {
            for (scope, section, cnt) in c_rows.flatten() {
                history_counts.insert((scope, section), cnt);
            }
        }

        let mut stmt = conn.prepare(
            "SELECT scope, section, content, version, updated_at
             FROM core_memory
             ORDER BY CASE scope WHEN 'group' THEN 0 WHEN 'user' THEN 1 ELSE 2 END, scope, section",
        )?;
        let rows = stmt
            .query_map([], |r| {
                let scope: String = r.get(0)?;
                let section: String = r.get(1)?;
                let key = (scope.clone(), section.clone());
                let updated_by = latest_authors.get(&key).cloned().or_else(|| {
                    if scope != "group" && scope != "user" {
                        Some(scope.clone())
                    } else {
                        None
                    }
                });
                let history_count = history_counts.get(&key).copied().unwrap_or(0).max(1);
                Ok(CoreSectionRow {
                    scope,
                    section,
                    content: r.get(2)?,
                    version: r.get(3)?,
                    updated_at: r.get(4)?,
                    updated_by,
                    history_count,
                })
            })?
            .flatten()
            .collect();
        Ok(rows)
    })
}

// ============================================================================
// 10b. chronicle/core_history
// ============================================================================

fn rpc_core_history(
    store: &ChronicleStore,
    scope: &str,
    section: &str,
) -> Result<Vec<CoreRevisionRow>> {
    store.with_read_conn(|conn| {
        let mut rows: Vec<CoreRevisionRow> = Vec::new();
        let has_history = has_table(conn, "core_memory_history");
        if has_history {
            let has_author = has_column(conn, "core_memory_history", "author_agent");
            let has_source_ep = has_column(conn, "core_memory_history", "source_episode_id");
            let author_col = if has_author { "author_agent" } else { "NULL" };
            let source_ep_col = if has_source_ep {
                "source_episode_id"
            } else {
                "NULL"
            };
            let sql = format!(
                "SELECT scope, section, version, content, {author_col}, ifnull(reason, ''),
                        updated_at, {source_ep_col}
                 FROM core_memory_history
                 WHERE scope = ?1 AND section = ?2
                 ORDER BY version DESC, id DESC"
            );
            let mut stmt = conn.prepare(&sql)?;
            let mapped = stmt.query_map(params![scope, section], |r| {
                let row_scope: String = r.get(0)?;
                let raw_author: Option<String> = r.get(4)?;
                let author_agent = raw_author
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .or_else(|| {
                        if row_scope != "group" && row_scope != "user" {
                            Some(row_scope.clone())
                        } else {
                            None
                        }
                    });
                let raw_ep: Option<String> = r.get(7)?;
                let source_episode_id = raw_ep
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                Ok(CoreRevisionRow {
                    scope: row_scope,
                    section: r.get(1)?,
                    version: r.get(2)?,
                    content: r.get(3)?,
                    author_agent,
                    reason: r.get(5)?,
                    updated_at: r.get(6)?,
                    source_episode_id,
                })
            })?;
            for item in mapped.flatten() {
                rows.push(item);
            }
        }

        if let Some((cur_scope, cur_section, cur_content, cur_version, cur_updated_at)) = conn
            .query_row(
                "SELECT scope, section, content, version, updated_at
                 FROM core_memory
                 WHERE scope = ?1 AND section = ?2",
                params![scope, section],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, i64>(3)?,
                        r.get::<_, String>(4)?,
                    ))
                },
            )
            .optional()?
            && !rows.iter().any(|r| r.version == cur_version)
        {
            let fallback_author = if cur_scope != "group" && cur_scope != "user" {
                Some(cur_scope.clone())
            } else {
                None
            };
            rows.insert(
                0,
                CoreRevisionRow {
                    scope: cur_scope,
                    section: cur_section,
                    version: cur_version,
                    content: cur_content,
                    author_agent: fallback_author,
                    reason: String::new(),
                    updated_at: cur_updated_at,
                    source_episode_id: None,
                },
            );
        }

        Ok(rows)
    })
}

// ============================================================================
// 10c. chronicle/get_node
// ============================================================================

fn rpc_get_node(
    store: &ChronicleStore,
    kind: Option<&str>,
    id: &str,
) -> Result<Option<GraphNodeDetail>> {
    store.with_read_conn(|conn| {
        let has_rigor = has_column(conn, "episodes", "epistemic_status");
        let has_fact_rigor = has_column(conn, "facts", "epistemic_status");
        let kind_lc = kind.map(|k| k.trim().to_ascii_lowercase());

        if kind_lc.as_deref() == Some("fact") {
            if let Some(f) = load_fact_node_detail(conn, id, has_fact_rigor)? {
                return Ok(Some(f));
            }
            if let Some(ep) = load_episode_node_detail(conn, id, has_rigor)? {
                return Ok(Some(ep));
            }
            return load_chapter_node_detail(conn, id);
        }

        if kind_lc.as_deref() == Some("chapter") {
            if let Some(ch) = load_chapter_node_detail(conn, id)? {
                return Ok(Some(ch));
            }
            if let Some(ep) = load_episode_node_detail(conn, id, has_rigor)? {
                return Ok(Some(ep));
            }
            return load_fact_node_detail(conn, id, has_fact_rigor);
        }

        if let Some(ep) = load_episode_node_detail(conn, id, has_rigor)? {
            return Ok(Some(ep));
        }
        if let Some(ch) = load_chapter_node_detail(conn, id)? {
            return Ok(Some(ch));
        }
        load_fact_node_detail(conn, id, has_fact_rigor)
    })
}

fn load_fact_node_detail(
    conn: &Connection,
    id: &str,
    has_rigor: bool,
) -> Result<Option<GraphNodeDetail>> {
    if !has_table(conn, "facts") {
        return Ok(None);
    }
    let rigor_cols = if has_rigor {
        "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
    } else {
        "NULL, NULL, NULL, NULL, NULL, NULL"
    };
    let sql = format!(
        "SELECT id, subject, predicate, object, scope, author_agent, valid_from, valid_to,
                superseded_by, recorded_at, notes, {rigor_cols}
         FROM facts
         WHERE id = ?1"
    );
    let mut detail = conn
        .query_row(&sql, params![id], |r| {
            let subject: String = r.get(1)?;
            let predicate: String = r.get(2)?;
            let object: String = r.get(3)?;
            let scope: String = r.get(4)?;
            let valid_from: String = r.get(6)?;
            let valid_to: Option<String> = r.get(7)?;
            let superseded_by: Option<String> = r.get(8)?;
            let recorded_at: String = r.get(9)?;
            let notes: String = r.get(10)?;
            let is_active = valid_to.is_none() && superseded_by.is_none();
            let date_src = if !valid_from.trim().is_empty() {
                valid_from.as_str()
            } else {
                recorded_at.as_str()
            };
            let date: String = date_src.chars().take(10).collect();
            let occurred_at = if !recorded_at.trim().is_empty() {
                recorded_at
            } else {
                valid_from
            };
            let narrative = if notes.trim().is_empty() {
                object
            } else {
                format!("{object}\n\nNotes: {notes}")
            };
            let visibility = visibility_for_scope(&scope);
            Ok(GraphNodeDetail {
                id: r.get(0)?,
                kind: "fact".to_string(),
                title: format!("{subject}.{predicate}"),
                author_agent: r.get(5)?,
                date,
                occurred_at,
                category: scope,
                significance: if is_active {
                    "active".to_string()
                } else {
                    "retired".to_string()
                },
                mood: None,
                pinned: false,
                narrative,
                tags: Vec::new(),
                projects: Vec::new(),
                people: Vec::new(),
                epistemic_status: r.get(11)?,
                investigation_status: r.get(12)?,
                evidence_basis: r.get(13)?,
                evidence_ref: r.get(14)?,
                rival_refutation: r.get(15)?,
                reconsider_if: r.get(16)?,
                edges: Vec::new(),
                visibility,
                discreet: false,
                dream_kind: None,
            })
        })
        .optional()?;
    if let Some(ref mut node) = detail {
        node.edges = load_item_edges(conn, id);
    }
    Ok(detail)
}

fn load_episode_node_detail(
    conn: &Connection,
    id: &str,
    has_rigor: bool,
) -> Result<Option<GraphNodeDetail>> {
    if !has_table(conn, "episodes") {
        return Ok(None);
    }
    let rigor_cols = if has_rigor {
        "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
    } else {
        "NULL, NULL, NULL, NULL, NULL, NULL"
    };
    let vis_col = if has_column(conn, "episodes", "visibility") {
        "COALESCE(visibility, 'group')"
    } else {
        "'group'"
    };
    let discreet_col = if has_column(conn, "episodes", "discreet") {
        "COALESCE(discreet, 0)"
    } else {
        "0"
    };
    let dream_col = if has_column(conn, "episodes", "dream_kind") {
        "dream_kind"
    } else {
        "NULL"
    };
    let sql = format!(
        "SELECT id, title, author_agent, local_date, occurred_at, category, significance,
                mood, pinned, narrative, tags_json, projects_json, people_json,
                {rigor_cols}, {vis_col}, {discreet_col}, {dream_col}
         FROM episodes
         WHERE id = ?1"
    );
    let mut detail = conn
        .query_row(&sql, params![id], |r| {
            let title: String = r.get(1)?;
            let pinned_i: i64 = r.get(8)?;
            let tags_json: String = r.get(10)?;
            let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
            let projects_json: String = r.get(11)?;
            let people_json: String = r.get(12)?;
            let vis_raw: Option<String> = r.get(19)?;
            let disc_i: i64 = r.get(20)?;
            let dream_raw: Option<String> = r.get(21)?;
            Ok(GraphNodeDetail {
                id: r.get(0)?,
                kind: "episode".to_string(),
                title,
                author_agent: r.get(2)?,
                date: r.get(3)?,
                occurred_at: r.get(4)?,
                category: r.get(5)?,
                significance: r.get(6)?,
                mood: r.get(7)?,
                pinned: pinned_i != 0,
                narrative: r.get(9)?,
                tags,
                projects: serde_json::from_str(&projects_json).unwrap_or_default(),
                people: serde_json::from_str(&people_json).unwrap_or_default(),
                epistemic_status: r.get(13)?,
                investigation_status: r.get(14)?,
                evidence_basis: r.get(15)?,
                evidence_ref: r.get(16)?,
                rival_refutation: r.get(17)?,
                reconsider_if: r.get(18)?,
                edges: Vec::new(),
                visibility: normalize_visibility(vis_raw),
                discreet: disc_i != 0,
                dream_kind: normalize_dream_kind_opt(dream_raw),
            })
        })
        .optional()?;
    if let Some(ref mut node) = detail {
        node.edges = load_item_edges(conn, id);
    }
    Ok(detail)
}

fn load_chapter_node_detail(conn: &Connection, id: &str) -> Result<Option<GraphNodeDetail>> {
    if !has_table(conn, "chapters") {
        return Ok(None);
    }
    let mut detail = conn
        .query_row(
            "SELECT id, title, summary, author_agent, level, start_date, end_date,
                    tags_json, created_at
             FROM chapters
             WHERE id = ?1",
            params![id],
            |r| {
                let start_date: String = r.get(5)?;
                let end_date: String = r.get(6)?;
                let tags_json: String = r.get(7)?;
                let created_at: String = r.get(8)?;
                let date = if !end_date.trim().is_empty() {
                    end_date.clone()
                } else {
                    start_date
                };
                let occurred_at = if !created_at.trim().is_empty() {
                    created_at
                } else {
                    date.clone()
                };
                Ok(GraphNodeDetail {
                    id: r.get(0)?,
                    kind: "chapter".to_string(),
                    title: r.get(1)?,
                    author_agent: r.get(3)?,
                    date,
                    occurred_at,
                    category: r.get(4)?,
                    significance: String::new(),
                    mood: None,
                    pinned: false,
                    narrative: r.get(2)?,
                    tags: serde_json::from_str(&tags_json).unwrap_or_default(),
                    projects: Vec::new(),
                    people: Vec::new(),
                    epistemic_status: None,
                    investigation_status: None,
                    evidence_basis: None,
                    evidence_ref: None,
                    rival_refutation: None,
                    reconsider_if: None,
                    edges: Vec::new(),
                    visibility: default_visibility_group(),
                    discreet: false,
                    dream_kind: None,
                })
            },
        )
        .optional()?;
    if let Some(ref mut node) = detail {
        node.edges = load_item_edges(conn, id);
    }
    Ok(detail)
}

fn load_item_edges(conn: &Connection, item_id: &str) -> Vec<EvidenceEdgeRow> {
    let mut edges: Vec<EvidenceEdgeRow> = Vec::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT rel_type, target_id FROM causal_links
         WHERE src_id = ?1
         ORDER BY created_at DESC",
    ) && let Ok(rows) = stmt.query_map(params![item_id], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    }) {
        for (rel_type, target_id) in rows.flatten() {
            let meta = lookup_item_peer_meta(conn, &target_id);
            edges.push(EvidenceEdgeRow {
                rel_type,
                peer_id: target_id,
                peer_title: meta.title,
                peer_kind: meta.kind,
                direction: "outgoing".to_string(),
                peer_author_agent: meta.author_agent,
                peer_occurred_at: meta.occurred_at,
                peer_visibility: meta.visibility,
                peer_discreet: meta.discreet,
                peer_dream_kind: meta.dream_kind,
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
            let meta = lookup_item_peer_meta(conn, &src_id);
            edges.push(EvidenceEdgeRow {
                rel_type,
                peer_id: src_id,
                peer_title: meta.title,
                peer_kind: meta.kind,
                direction: "incoming".to_string(),
                peer_author_agent: meta.author_agent,
                peer_occurred_at: meta.occurred_at,
                peer_visibility: meta.visibility,
                peer_discreet: meta.discreet,
                peer_dream_kind: meta.dream_kind,
            });
        }
    }
    edges
}

// ============================================================================
// 11. chronicle/list_facts & chronicle/fact_history
// ============================================================================

fn load_fact_history_counts(conn: &Connection) -> Result<HashMap<(String, String, String), usize>> {
    let mut counts: HashMap<(String, String, String), usize> = HashMap::new();
    let mut stmt = conn.prepare(
        "SELECT subject, predicate, scope, COUNT(*) FROM facts GROUP BY subject, predicate, scope",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?.max(1) as usize,
        ))
    })?;
    for (subject, predicate, scope, count) in rows.flatten() {
        counts.insert((subject, predicate, scope), count);
    }
    Ok(counts)
}

fn map_fact_row(
    r: &rusqlite::Row<'_>,
    history_counts: &HashMap<(String, String, String), usize>,
) -> rusqlite::Result<FactRow> {
    let subject: String = r.get(1)?;
    let predicate: String = r.get(2)?;
    let scope: String = r.get(4)?;
    let valid_to: Option<String> = r.get(8)?;
    let superseded_by: Option<String> = r.get(9)?;
    let is_active = valid_to.is_none() && superseded_by.is_none();
    let history_count = history_counts
        .get(&(subject.clone(), predicate.clone(), scope.clone()))
        .copied()
        .unwrap_or(1)
        .max(1);
    Ok(FactRow {
        id: r.get(0)?,
        subject,
        predicate,
        object: r.get(3)?,
        scope,
        author_agent: r.get(5)?,
        confidence: r.get(6)?,
        valid_from: r.get(7)?,
        valid_to,
        superseded_by,
        source_episode_id: r.get(10)?,
        notes: r.get(11)?,
        is_active,
        history_count,
        epistemic_status: r.get(12)?,
        investigation_status: r.get(13)?,
        evidence_basis: r.get(14)?,
        evidence_ref: r.get(15)?,
        rival_refutation: r.get(16)?,
        reconsider_if: r.get(17)?,
    })
}

fn rpc_list_facts(
    store: &ChronicleStore,
    include_retired: bool,
    latest_only: bool,
    epistemic_status: Option<&str>,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> Result<Vec<FactRow>> {
    let ep_status = epistemic_status
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "all");
    let q = query.map(str::trim).filter(|s| !s.is_empty());
    let lim = limit.clamp(1, MAX_RPC_LIMIT) as i64;
    let off = offset.min(MAX_RPC_OFFSET) as i64;

    store.with_read_conn(|conn| {
        let has_rigor = has_column(conn, "facts", "epistemic_status");
        if ep_status.is_some() && !has_rigor {
            return Ok(Vec::new());
        }
        let history_counts = load_fact_history_counts(conn)?;
        let rigor_cols = if has_rigor {
            "f.epistemic_status, f.investigation_status, f.evidence_basis, f.evidence_ref, f.rival_refutation, f.reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };
        let active_clause = if !include_retired {
            "f.valid_to IS NULL AND f.superseded_by IS NULL"
        } else if latest_only {
            "((f.valid_to IS NULL AND f.superseded_by IS NULL)
              OR (NOT EXISTS (
                    SELECT 1 FROM facts a
                    WHERE a.subject = f.subject
                      AND a.predicate = f.predicate
                      AND a.scope = f.scope
                      AND a.valid_to IS NULL
                      AND a.superseded_by IS NULL
                  )
                  AND f.rowid = (
                    SELECT r.rowid FROM facts r
                    WHERE r.subject = f.subject
                      AND r.predicate = f.predicate
                      AND r.scope = f.scope
                    ORDER BY r.recorded_at DESC, r.rowid DESC
                    LIMIT 1
                  )))"
        } else {
            "1"
        };
        let status_clause = if has_rigor {
            "AND (?1 IS NULL OR f.epistemic_status = ?1 OR f.investigation_status = ?1)"
        } else {
            ""
        };

        let mut args = SqlArgs::default();
        args.bind(ep_status.map(str::to_string));
        args.bind(lim);
        args.bind(off);

        let (match_clause, rank) = match q.and_then(SearchQuery::parse) {
            Some(sq) => (
                format!("AND {}", FACT_SOURCE.match_sql(&sq, &mut args)),
                format!("{} DESC,", FACT_SOURCE.rank_sql(&sq, &mut args)),
            ),
            None => (String::new(), String::new()),
        };

        let order_tail = if include_retired {
            "(f.valid_to IS NOT NULL OR f.superseded_by IS NOT NULL) ASC, f.recorded_at DESC, f.id"
        } else {
            "f.recorded_at DESC, f.id"
        };

        let sql = format!(
            "SELECT f.id, f.subject, f.predicate, f.object, f.scope, f.author_agent, f.confidence,
                    f.valid_from, f.valid_to, f.superseded_by, f.source_episode_id, f.notes,
                    {rigor_cols}
             FROM facts f
             WHERE {active_clause}
               {status_clause}
               {match_clause}
             ORDER BY {rank} {order_tail}
             LIMIT ?2 OFFSET ?3"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(args.0), |r| {
                map_fact_row(r, &history_counts)
            })?
            .flatten()
            .collect();
        Ok(rows)
    })
}

fn rpc_fact_history(
    store: &ChronicleStore,
    subject: &str,
    predicate: &str,
    scope: Option<&str>,
) -> Result<Vec<FactRow>> {
    let subj = subject.trim();
    let pred = predicate.trim();
    let scope_opt = scope.map(str::trim).filter(|s| !s.is_empty());

    store.with_read_conn(|conn| {
        let has_rigor = has_column(conn, "facts", "epistemic_status");
        let rigor_cols = if has_rigor {
            "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };

        let mut history_counts: HashMap<(String, String, String), usize> = HashMap::new();
        {
            let mut count_stmt = conn.prepare(
                "SELECT subject, predicate, scope, COUNT(*)
                 FROM facts
                 WHERE subject = ?1 AND predicate = ?2 AND (?3 IS NULL OR scope = ?3)
                 GROUP BY subject, predicate, scope",
            )?;
            let count_rows = count_stmt.query_map(params![subj, pred, scope_opt], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, i64>(3)?.max(1) as usize,
                ))
            })?;
            for (s, p, sc, cnt) in count_rows.flatten() {
                history_counts.insert((s, p, sc), cnt);
            }
        }

        let sql = format!(
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, superseded_by, source_episode_id, notes,
                    {rigor_cols}
             FROM facts
             WHERE subject = ?1 AND predicate = ?2 AND (?3 IS NULL OR scope = ?3)
             ORDER BY (valid_to IS NOT NULL OR superseded_by IS NOT NULL) ASC, recorded_at DESC, rowid DESC
             LIMIT 200"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![subj, pred, scope_opt], |r| {
                map_fact_row(r, &history_counts)
            })?
            .flatten()
            .collect();
        Ok(rows)
    })
}

// ============================================================================
// 12. chronicle/item_evidence
// ============================================================================

fn rpc_item_evidence(
    store: &ChronicleStore,
    item_type: &str,
    item_id: &str,
) -> Result<ItemEvidenceDetails> {
    store.with_read_conn(|conn| {
        let edges = load_item_edges(conn, item_id);

        let mut transitions: Vec<EpistemicTransitionRow> = Vec::new();
        if has_table(conn, "epistemic_transitions")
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

        let mut linked_chapters: Vec<LinkedChapterRow> = Vec::new();
        if item_type == "episode"
            && has_table(conn, "chapter_episodes")
            && has_table(conn, "chapters")
            && let Ok(mut stmt) = conn.prepare(
                "SELECT c.id, c.level, c.title, c.author_agent, c.start_date, c.end_date
                 FROM chapter_episodes ce
                 JOIN chapters c ON c.id = ce.chapter_id
                 WHERE ce.episode_id = ?1 AND c.archived = 0
                 ORDER BY c.end_date DESC, c.created_at DESC, c.id ASC",
            )
            && let Ok(rows) = stmt.query_map(params![item_id], |r| {
                Ok(LinkedChapterRow {
                    id: r.get(0)?,
                    level: r.get(1)?,
                    title: r.get(2)?,
                    author_agent: r.get(3)?,
                    start_date: r.get(4)?,
                    end_date: r.get(5)?,
                })
            })
        {
            linked_chapters.extend(rows.flatten());
        }

        let mut source_episodes: Vec<ChapterSourceEpisodeRow> = Vec::new();
        if item_type == "chapter"
            && has_table(conn, "chapter_episodes")
            && has_table(conn, "episodes")
        {
            let vis_col = if has_column(conn, "episodes", "visibility") {
                "COALESCE(e.visibility, 'group')"
            } else {
                "'group'"
            };
            let discreet_col = if has_column(conn, "episodes", "discreet") {
                "COALESCE(e.discreet, 0)"
            } else {
                "0"
            };
            let dream_col = if has_column(conn, "episodes", "dream_kind") {
                "e.dream_kind"
            } else {
                "NULL"
            };
            let sql = format!(
                "SELECT e.id, e.title, e.author_agent, e.occurred_at, e.local_date, e.category,
                        {vis_col}, {discreet_col}, {dream_col}
                 FROM chapter_episodes ce
                 JOIN episodes e ON e.id = ce.episode_id
                 WHERE ce.chapter_id = ?1 AND e.archived = 0
                 ORDER BY e.occurred_at ASC, e.id ASC"
            );
            if let Ok(mut stmt) = conn.prepare(&sql)
                && let Ok(rows) = stmt.query_map(params![item_id], |r| {
                    let title: String = r.get(1)?;
                    let vis_raw: Option<String> = r.get(6)?;
                    let disc_i: i64 = r.get(7)?;
                    let dream_raw: Option<String> = r.get(8)?;
                    Ok(ChapterSourceEpisodeRow {
                        id: r.get(0)?,
                        title,
                        author_agent: r.get(2)?,
                        occurred_at: r.get(3)?,
                        local_date: r.get(4)?,
                        category: r.get(5)?,
                        visibility: normalize_visibility(vis_raw),
                        discreet: disc_i != 0,
                        dream_kind: normalize_dream_kind_opt(dream_raw),
                    })
                })
            {
                source_episodes.extend(rows.flatten());
            }
        }

        let integrity_key = store.config.integrity_key.as_deref();
        let mut source_refs: Vec<SourceAnchorRow> = Vec::new();
        if has_table(conn, "episodes") && has_column(conn, "episodes", "source_refs_json") {
            let mut raw_pairs: Vec<(crate::models::SourceRef, bool)> = Vec::new();
            if item_type == "episode" {
                if let Ok(Some(raw_json)) = conn
                    .query_row(
                        "SELECT source_refs_json FROM episodes WHERE id = ?1",
                        params![item_id],
                        |r| r.get::<_, Option<String>>(0),
                    )
                    .optional()
                {
                    let ep_tampered = crate::integrity::verify_single_item(
                        conn,
                        integrity_key,
                        "episode",
                        item_id,
                    )
                    .map(|(st, _)| st == "tampered")
                    .unwrap_or(false);
                    for sref in crate::models::parse_source_refs_json(raw_json.as_deref()) {
                        raw_pairs.push((sref, ep_tampered));
                    }
                }
            } else if item_type == "chapter" && has_table(conn, "chapter_episodes") {
                let vis_filter = if has_column(conn, "episodes", "visibility") {
                    "AND COALESCE(e.visibility, 'group') = 'group'"
                } else {
                    ""
                };
                let sql = format!(
                    "SELECT e.id, e.source_refs_json
                     FROM chapter_episodes ce
                     JOIN episodes e ON e.id = ce.episode_id
                     WHERE ce.chapter_id = ?1
                       AND e.archived = 0
                       {vis_filter}
                       AND e.source_refs_json IS NOT NULL
                       AND e.source_refs_json != '[]'"
                );
                if let Ok(mut stmt) = conn.prepare(&sql)
                    && let Ok(rows) = stmt.query_map(params![item_id], |r| {
                        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
                    })
                {
                    for (src_ep_id, raw) in rows.flatten() {
                        let ep_tampered = crate::integrity::verify_single_item(
                            conn,
                            integrity_key,
                            "episode",
                            &src_ep_id,
                        )
                        .map(|(st, _)| st == "tampered")
                        .unwrap_or(false);
                        for sref in crate::models::parse_source_refs_json(Some(&raw)) {
                            raw_pairs.push((sref, ep_tampered));
                        }
                    }
                }
            }
            let canonical_refs = crate::models::canonicalize_source_refs(
                &raw_pairs
                    .iter()
                    .map(|(s, _)| s.clone())
                    .collect::<Vec<_>>(),
            );
            for sref in canonical_refs {
                let any_tampered = raw_pairs.iter().any(|(s, t)| s == &sref && *t);
                if let Ok(mut chk) =
                    crate::integrity::verify_source_ref_conn(conn, integrity_key, &sref)
                {
                    if any_tampered {
                        chk.status = "unsealed_source".to_string();
                    }
                    let first_turn: Option<(
                        String,
                        Option<String>,
                        Option<String>,
                        Option<String>,
                        Option<String>,
                        Option<String>,
                    )> = conn
                        .query_row(
                            "SELECT id, occurred_at, author_agent, workspace, model_name, thread_kind
                             FROM raw_index
                             WHERE conversation_id = ?1 AND step_index BETWEEN ?2 AND ?3
                             ORDER BY step_index ASC LIMIT 1",
                            params![&sref.conversation_id, sref.start_step, sref.end_step],
                            |r| {
                                Ok((
                                    r.get::<_, String>(0)?,
                                    r.get::<_, Option<String>>(1)?,
                                    r.get::<_, Option<String>>(2)?,
                                    r.get::<_, Option<String>>(3)?,
                                    r.get::<_, Option<String>>(4)?,
                                    r.get::<_, Option<String>>(5)?,
                                ))
                            },
                        )
                        .optional()
                        .unwrap_or(None);
                    let (
                        first_raw_id,
                        first_occurred_at,
                        first_author_agent,
                        first_workspace,
                        first_model_name,
                        first_thread_kind,
                    ) = match first_turn {
                        Some((id, occ, auth, ws, model, tk)) => (
                            Some(id),
                            occ.filter(|s| !s.is_empty()),
                            auth.filter(|s| !s.is_empty()),
                            ws.filter(|s| !s.is_empty()),
                            model.filter(|s| !s.is_empty()),
                            tk.filter(|s| !s.is_empty()),
                        ),
                        None => (None, None, None, None, None, None),
                    };
                    source_refs.push(SourceAnchorRow {
                        conversation_id: chk.conversation_id,
                        start_step: chk.start_step,
                        end_step: chk.end_step,
                        expected_count: chk.expected_count,
                        found_count: chk.found_count,
                        span_digest: chk.span_digest,
                        status: chk.status,
                        thread_title: chk.thread_title,
                        first_raw_id,
                        first_occurred_at,
                        first_author_agent,
                        first_workspace,
                        first_model_name,
                        first_thread_kind,
                    });
                }
            }
        }

        Ok(ItemEvidenceDetails {
            edges,
            transitions,
            linked_chapters,
            source_episodes,
            source_refs,
        })
    })
}

// ============================================================================
// 13. chronicle/rigor_snapshot
// ============================================================================

fn rpc_rigor_snapshot(store: &ChronicleStore) -> Result<RigorSnapshot> {
    let disk_cfg = crate::config::ChronicleConfig::from_env(
        Some(store.config.data_dir.clone()),
        Some(&store.config.default_agent_id),
    );
    let config_error = disk_cfg.config_parse_error.clone();
    let rigor_cfg = if disk_cfg.has_config_file() && config_error.is_none() {
        &disk_cfg.rigor
    } else {
        &store.config.rigor
    };
    let mode = if config_error.is_some() {
        "error".to_string()
    } else {
        match rigor_cfg.mode.trim().to_ascii_lowercase().as_str() {
            "advisory" => "advisory".to_string(),
            "strict" => "strict".to_string(),
            _ => "off".to_string(),
        }
    };

    store.with_read_conn(|conn| {
        let has_schema = has_column(conn, "episodes", "epistemic_status");
        if !has_schema {
            return Ok(RigorSnapshot {
                has_schema: false,
                mode,
                config_error: config_error.clone(),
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
        let tagged_facts: i64 = if has_column(conn, "facts", "epistemic_status") {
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
        let transitions_count: i64 = if has_table(conn, "epistemic_transitions") {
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
            if !rigor_cfg
                .categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case(&cat))
            {
                return false;
            }
            if rigor_cfg.projects.is_empty() {
                return true;
            }
            let projs: Vec<String> = serde_json::from_str(projects_json).unwrap_or_default();
            projs.iter().any(|p| {
                let pt = p.trim();
                !pt.is_empty()
                    && rigor_cfg
                        .projects
                        .iter()
                        .any(|rp| rp.eq_ignore_ascii_case(pt))
            })
        };
        let rigor_fact_in_scope = |scope: &str, subject: &str, predicate: &str| -> bool {
            if rigor_cfg.fact_scope.eq_ignore_ascii_case("off") {
                return false;
            }
            if !scope.trim().eq_ignore_ascii_case("group") {
                return false;
            }
            let subj = subject.trim();
            if subj.is_empty() || predicate.trim().eq_ignore_ascii_case("preference") {
                return false;
            }
            if rigor_cfg.fact_scope.eq_ignore_ascii_case("projects_only")
                || !rigor_cfg.projects.is_empty()
            {
                return rigor_cfg
                    .projects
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

        if has_column(conn, "facts", "epistemic_status")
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
        let collapsed = total_tagged >= rigor_cfg.entropy_min_samples as i64
            && !well_evidenced_confirmed
            && (dominant_share >= rigor_cfg.entropy_max_dominant_share
                || normalized_entropy < rigor_cfg.entropy_min_normalized);

        let mut cues: Vec<RigorCueRow> = Vec::new();
        let mut open_cues_count = 0i64;
        let mut eureka_open = 0i64;
        let mut drift_open = 0i64;
        if has_table(conn, "rigor_cues") {
            if let Ok(mut cnt_stmt) = conn.prepare(
                "SELECT cue_kind, COUNT(*) FROM rigor_cues WHERE status = 'open' GROUP BY cue_kind",
            ) && let Ok(cnt_rows) = cnt_stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
            {
                for (kind, count) in cnt_rows.flatten() {
                    open_cues_count += count;
                    if kind == "morning_eureka" {
                        eureka_open += count;
                    } else if kind == "drift_review" {
                        drift_open += count;
                    }
                }
            }
            if let Ok(mut stmt) = conn.prepare(
                "SELECT id, agent_id, cue_kind, item_type, item_id, trigger_item_id,
                        summary, status, created_at, resolved_at, resolved_by, resolution_note
                 FROM rigor_cues
                 ORDER BY CASE status WHEN 'open' THEN 0 ELSE 1 END, created_at DESC
                 LIMIT 40",
            ) && let Ok(rows) = stmt.query_map([], |r| {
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
            }) {
                cues.extend(rows.flatten());
            }
        }

        Ok(RigorSnapshot {
            has_schema: true,
            mode,
            config_error: config_error.clone(),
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
    })
}

// ============================================================================
// 14. chronicle/ops_db_snapshot
// ============================================================================

fn rpc_ops_db_snapshot(store: &ChronicleStore) -> Result<OpsDbSnapshot> {
    let db_path = store.config.db_path();
    let db_size_bytes = std::fs::metadata(&db_path).map(|m| m.len()).unwrap_or(0);

    store.with_read_conn(|conn| {
        let pending_by_agent = compute_pending_by_agent(conn);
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

        let mut backlog: Vec<AgentBacklogRow> = pending_by_agent
            .into_iter()
            .map(
                |(agent_id, (pending_sessions, unconsolidated_episodes))| AgentBacklogRow {
                    agent_id,
                    pending_sessions,
                    unconsolidated_episodes,
                },
            )
            .collect();
        backlog.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));

        let schema_version: i64 = conn
            .query_row(
                "SELECT COALESCE(MAX(version), 1) FROM schema_migrations",
                [],
                |r| r.get(0),
            )
            .unwrap_or(1);

        let (pending_sessions_hint, unconsolidated_episodes_hint) = compute_pending_counts(conn);
        let activity_30d = load_activity_days(conn, 30);

        Ok(OpsDbSnapshot {
            integrity_heads,
            backlog,
            schema_version,
            db_size_bytes,
            pending_sessions_hint,
            unconsolidated_episodes_hint,
            activity_30d,
        })
    })
}

// ============================================================================
// 15. chronicle/list_raw_turns
// ============================================================================

struct CollectedRawTurnBlob {
    rowid: i64,
    id: String,
    conversation_id: String,
    step_index: i64,
    role: String,
    local_date: String,
    occurred_at: String,
    thread_title: String,
    workspace_raw: String,
    author_agent: String,
    model_name: String,
    thread_kind: String,
    content: OwnedRawContent,
    char_count: i64,
}

fn collect_raw_turn_blob(r: &rusqlite::Row<'_>) -> rusqlite::Result<CollectedRawTurnBlob> {
    let content = match r.get_ref(12)? {
        rusqlite::types::ValueRef::Null => OwnedRawContent::Null,
        rusqlite::types::ValueRef::Text(b) => {
            OwnedRawContent::Text(String::from_utf8_lossy(b).into_owned())
        }
        rusqlite::types::ValueRef::Blob(b) => OwnedRawContent::Blob(b.to_vec()),
        rusqlite::types::ValueRef::Integer(i) => OwnedRawContent::Text(i.to_string()),
        rusqlite::types::ValueRef::Real(f) => OwnedRawContent::Text(f.to_string()),
    };
    Ok(CollectedRawTurnBlob {
        rowid: r.get(0)?,
        id: r.get(1)?,
        conversation_id: r.get(2)?,
        step_index: r.get(3)?,
        role: r.get(4)?,
        local_date: r.get(5)?,
        occurred_at: r.get(6)?,
        thread_title: r.get(7)?,
        workspace_raw: r.get(8)?,
        author_agent: r.get(9)?,
        model_name: r.get(10)?,
        thread_kind: r.get(11)?,
        content,
        char_count: r.get(13)?,
    })
}

fn rpc_list_raw_turns(
    store: &ChronicleStore,
    query: Option<&str>,
    limit: usize,
    offset: usize,
) -> Result<Vec<RawTurnRow>> {
    const BATCH_SIZE: usize = 512;
    let lim = limit.clamp(1, MAX_RPC_LIMIT);
    let off = offset.min(MAX_RPC_OFFSET);
    let sq = query
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(SearchQuery::parse);

    let mut seen: HashSet<(String, String, String, [u8; 32])> = HashSet::new();
    let mut skipped: usize = 0;
    let mut corrupt_skipped: usize = 0;
    let mut out: Vec<RawTurnRow> = Vec::with_capacity(lim);
    let mut cursor: Option<(String, i64)> = None;

    loop {
        // Copy raw blobs in bounded keyset batches inside `with_read_conn`, then drop the SQLite
        // read guard BEFORE running Zstd decompression so slow/corrupt blobs never stall the pool.
        let batch: Vec<CollectedRawTurnBlob> = store.with_read_conn(|conn| {
            if cursor.is_none() && !has_table(conn, "raw_index") {
                return Ok(Vec::new());
            }
            let mut rows_out = Vec::with_capacity(BATCH_SIZE);
            match cursor {
                None => {
                    let mut stmt = conn.prepare(
                        "SELECT rowid, id, ifnull(conversation_id, ''), step_index, ifnull(role, ''),
                                ifnull(local_date, ''), ifnull(occurred_at, ''), ifnull(thread_title, ''),
                                ifnull(workspace, ''), ifnull(author_agent, ''), ifnull(model_name, ''),
                                ifnull(thread_kind, ''), content, char_count
                         FROM raw_index
                         ORDER BY ifnull(occurred_at, '') DESC, rowid DESC
                         LIMIT ?1",
                    )?;
                    let mut raw_rows = stmt.query(params![BATCH_SIZE as i64])?;
                    while let Some(r) = raw_rows.next()? {
                        rows_out.push(collect_raw_turn_blob(r)?);
                    }
                }
                Some((ref last_occ, last_rowid)) => {
                    let mut stmt = conn.prepare(
                        "SELECT rowid, id, ifnull(conversation_id, ''), step_index, ifnull(role, ''),
                                ifnull(local_date, ''), ifnull(occurred_at, ''), ifnull(thread_title, ''),
                                ifnull(workspace, ''), ifnull(author_agent, ''), ifnull(model_name, ''),
                                ifnull(thread_kind, ''), content, char_count
                         FROM raw_index
                         WHERE (ifnull(occurred_at, '') < ?1)
                            OR (ifnull(occurred_at, '') = ?1 AND rowid < ?2)
                         ORDER BY ifnull(occurred_at, '') DESC, rowid DESC
                         LIMIT ?3",
                    )?;
                    let mut raw_rows = stmt.query(params![last_occ, last_rowid, BATCH_SIZE as i64])?;
                    while let Some(r) = raw_rows.next()? {
                        rows_out.push(collect_raw_turn_blob(r)?);
                    }
                }
            }
            Ok(rows_out)
        })?;

        if batch.is_empty() {
            break;
        }
        let exhausted = batch.len() < BATCH_SIZE;
        if let Some(last) = batch.last() {
            cursor = Some((last.occurred_at.clone(), last.rowid));
        }

        for row in batch {
            let content = match decode_owned_raw_content(&row.content) {
                Ok(text) => text,
                Err(_) => {
                    corrupt_skipped += 1;
                    continue;
                }
            };

            if let Some(ref q) = sq {
                let extra = format!(
                    "{} {} {}",
                    row.workspace_raw, row.author_agent, row.model_name
                );
                if !raw_row_matches(q, &row.thread_title, &content, &extra) {
                    continue;
                }
            }

            let content_hash: [u8; 32] = sha2::Sha256::digest(content.as_bytes()).into();
            if !seen.insert((
                row.conversation_id.clone(),
                row.occurred_at.clone(),
                row.role.clone(),
                content_hash,
            )) {
                continue;
            }
            if skipped < off {
                skipped += 1;
                continue;
            }
            let workspace = if row.workspace_raw.trim().eq_ignore_ascii_case("unknown") {
                String::new()
            } else {
                row.workspace_raw
            };
            out.push(RawTurnRow {
                id: row.id,
                conversation_id: row.conversation_id,
                step_index: row.step_index,
                role: row.role,
                local_date: row.local_date,
                occurred_at: row.occurred_at,
                thread_title: row.thread_title,
                workspace,
                author_agent: row.author_agent,
                model_name: row.model_name,
                thread_kind: row.thread_kind,
                snippet: truncate_chars(strip_raw_boilerplate(&content), 260),
                char_count: row.char_count,
            });
            if out.len() >= lim {
                break;
            }
        }

        if out.len() >= lim || exhausted {
            break;
        }
    }

    if corrupt_skipped > 0 {
        eprintln!(
            "[kiroku] warning: chronicle/list_raw_turns skipped {corrupt_skipped} corrupt raw_index row(s) during Zstd decode"
        );
    }
    Ok(out)
}

// ============================================================================
// 16. chronicle/raw_turn_content
// ============================================================================

fn rpc_raw_turn_content(store: &ChronicleStore, id: &str) -> Result<String> {
    store.with_read_conn(|conn| {
        conn.query_row(
            "SELECT content FROM raw_index WHERE id = ?1",
            params![id],
            |r| ChronicleStore::decode_raw_content(r.get_ref(0)?),
        )
        .with_context(|| format!("raw turn not found: {id}"))
    })
}

// ============================================================================
// 17. chronicle/agent_roster_db
// ============================================================================

fn rpc_agent_roster_db(store: &ChronicleStore) -> Result<AgentRosterDb> {
    store.with_read_conn(|conn| {
        let mut agent_ids: BTreeSet<String> = BTreeSet::new();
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

        let mut inferred_profiles: HashMap<String, String> = HashMap::new();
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
                        inferred_profiles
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

        let mut inferred_harnesses: HashMap<String, String> = HashMap::new();
        for (ag, counts) in raw_harness_counts {
            if let Some((best_h, _)) = counts
                .into_iter()
                .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(&a.0)))
            {
                inferred_harnesses.insert(ag, best_h);
            }
        }

        Ok(AgentRosterDb {
            agent_ids: agent_ids.into_iter().collect(),
            inferred_harnesses,
            inferred_profiles,
        })
    })
}

// ============================================================================
// 18. chronicle/setup_db_probe
// ============================================================================

fn rpc_setup_db_probe(store: &ChronicleStore) -> Result<SetupDbProbe> {
    let db_exists = store.config.db_path().is_file();
    let (episodes, raw_turns) = store
        .with_read_conn(|conn| {
            let ep: i64 = conn
                .query_row("SELECT count(*) FROM episodes WHERE archived=0", [], |r| {
                    r.get(0)
                })
                .unwrap_or(0);
            let raw: i64 = conn
                .query_row("SELECT count(*) FROM raw_index", [], |r| r.get(0))
                .unwrap_or(0);
            Ok((ep, raw))
        })
        .unwrap_or((0, 0));

    Ok(SetupDbProbe {
        db_exists,
        episodes,
        raw_turns,
    })
}

// ============================================================================
// Shared Search, Graph, Rigor & DB Helpers (1:1 parity with desktop-data)
// ============================================================================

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
    tokens: Vec<String>,
    phrases: Vec<String>,
}

impl SearchQuery {
    fn parse(raw: &str) -> Option<Self> {
        let bounded: String = raw.chars().take(MAX_QUERY_CHARS).collect();
        let typed = collapse_ws(&fold_text(&bounded));
        let words: Vec<&str> = typed
            .split(' ')
            .map(|t| {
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

#[derive(Default)]
struct SqlArgs(Vec<SqlValue>);

impl SqlArgs {
    fn bind(&mut self, v: impl Into<SqlValue>) -> String {
        self.0.push(v.into());
        format!("?{}", self.0.len())
    }

    fn contains(&mut self, expr: &str, needle: &str) -> String {
        let mut hay = format!("lower({expr})");
        let cased: BTreeSet<char> = needle
            .chars()
            .filter(|c| !c.is_ascii())
            .take(MAX_NON_ASCII_FOLDS)
            .collect();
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

struct SearchSource {
    kind: &'static str,
    tier_boost: i64,
    table: &'static str,
    filter: &'static str,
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
    table: "episodes",
    filter: "archived = 0",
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
    table: "chapters",
    filter: "archived = 0",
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
    table: "facts",
    filter: "1",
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
    table: "core_memory",
    filter: "1",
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

const SQL_SEARCH_SOURCES: [&SearchSource; 4] =
    [&EPISODE_SOURCE, &CHAPTER_SOURCE, &FACT_SOURCE, &CORE_SOURCE];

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

    fn matching_rowids(&self, conn: &Connection, q: &SearchQuery) -> Result<Vec<i64>> {
        self.matching_rowids_filtered(conn, q, None)
    }

    fn matching_rowids_filtered(
        &self,
        conn: &Connection,
        q: &SearchQuery,
        extra_filter: Option<&str>,
    ) -> Result<Vec<i64>> {
        if !has_table(conn, self.table) {
            return Ok(Vec::new());
        }
        let mut args = SqlArgs::default();
        let matches = self.match_sql(q, &mut args);
        let rank = self.rank_sql(q, &mut args);
        let extra_clause = match extra_filter {
            Some(f) => format!("AND {f}"),
            None => String::new(),
        };
        let sql = format!(
            "SELECT rowid FROM {} WHERE {} {extra_clause} AND {matches} ORDER BY {rank} DESC, {} DESC, {}",
            self.table, self.filter, self.occurred_at, self.id
        );
        let mut stmt = conn.prepare(&sql)?;
        let ids = stmt
            .query_map(params_from_iter(args.0), |r| r.get(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()?;
        Ok(ids)
    }

    fn load_candidates(
        &self,
        conn: &Connection,
        q: &SearchQuery,
        ids: &[i64],
        out: &mut Vec<SearchCandidate>,
    ) -> Result<()> {
        let (vis_expr, discreet_expr, dream_expr) = match self.kind {
            "episode" => (
                if has_column(conn, "episodes", "visibility") {
                    "COALESCE(visibility, 'group')"
                } else {
                    "'group'"
                },
                if has_column(conn, "episodes", "discreet") {
                    "COALESCE(discreet, 0)"
                } else {
                    "0"
                },
                if has_column(conn, "episodes", "dream_kind") {
                    "dream_kind"
                } else {
                    "NULL"
                },
            ),
            "fact" => (
                "CASE WHEN lower(trim(scope)) NOT IN ('group', 'user', '') THEN 'private' ELSE 'group' END",
                "0",
                "NULL",
            ),
            _ => ("'group'", "0", "NULL"),
        };
        let sql = format!(
            "SELECT {}, {}, {}, {}, {}, {}, {}, {}, {}, {vis_expr}, {discreet_expr}, {dream_expr} FROM {} WHERE rowid = ?1",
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
        for &rowid in ids.iter().take(CANDIDATE_CAP) {
            out.push(stmt.query_row(params![rowid], |r| {
                let title: String = r.get(1)?;
                let body: String = r.get(2)?;
                let score = q.score(&title, &body, r.get(8)?) + self.tier_boost;
                let vis_raw: Option<String> = r.get(9)?;
                let disc_i: i64 = r.get(10)?;
                let dream_raw: Option<String> = r.get(11)?;
                let dream_kind = if self.kind == "episode" {
                    normalize_dream_kind_opt(dream_raw)
                } else {
                    None
                };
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
                        visibility: normalize_visibility(vis_raw),
                        discreet: disc_i != 0,
                        dream_kind,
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

fn load_activity_days(conn: &Connection, limit_days: usize) -> Vec<ActivityDay> {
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

fn load_link_counts(conn: &Connection) -> HashMap<String, i64> {
    let mut map = HashMap::new();
    if let Ok(mut stmt) = conn.prepare(
        "SELECT nid, count(*) FROM (
            SELECT src_id AS nid FROM causal_links
            UNION ALL
            SELECT target_id AS nid FROM causal_links
         ) GROUP BY nid",
    ) && let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
    {
        for (id, c) in rows.flatten() {
            map.insert(id, c);
        }
    }
    map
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
             LEFT JOIN consolidation_state c ON lower(c.agent_id) = lower(r.author_agent)
             WHERE r.author_agent != ''
               AND r.occurred_at > COALESCE(c.last_reviewed_at, '')",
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
               AND e.author_agent != ''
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

fn lookup_node(conn: &Connection, id: &str, hop: u8, has_rigor: bool) -> GraphNode {
    let ep_vis_col = if has_column(conn, "episodes", "visibility") {
        "COALESCE(visibility, 'group')"
    } else {
        "'group'"
    };
    let ep_discreet_col = if has_column(conn, "episodes", "discreet") {
        "COALESCE(discreet, 0)"
    } else {
        "0"
    };
    let ep_rigor_cols = if has_rigor {
        "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
    } else {
        "NULL, NULL, NULL, NULL, NULL, NULL"
    };
    let ep_dream_col = if has_column(conn, "episodes", "dream_kind") {
        "dream_kind"
    } else {
        "NULL"
    };
    let ep_sql = format!(
        "SELECT title, author_agent, local_date, category, narrative,
                {ep_rigor_cols}, {ep_vis_col}, {ep_discreet_col}, {ep_dream_col}
         FROM episodes WHERE id = ?1"
    );
    if let Ok(node) = conn.query_row(&ep_sql, params![id], |r| {
        let title: String = r.get(0)?;
        let nar: String = r.get(4)?;
        let vis_raw: Option<String> = r.get(11)?;
        let disc_i: i64 = r.get(12)?;
        let dream_raw: Option<String> = r.get(13)?;
        Ok(GraphNode {
            id: id.to_string(),
            kind: "episode".to_string(),
            title,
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
            visibility: normalize_visibility(vis_raw),
            discreet: disc_i != 0,
            dream_kind: normalize_dream_kind_opt(dream_raw),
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
                visibility: default_visibility_group(),
                discreet: false,
                dream_kind: None,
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
        let scope: String = r.get(5)?;
        let visibility = visibility_for_scope(&scope);
        Ok(GraphNode {
            id: id.to_string(),
            kind: "fact".to_string(),
            title: format!("{subj}.{pred}"),
            author_agent: r.get(3)?,
            date: vf.chars().take(10).collect(),
            category: scope,
            hop,
            snippet: truncate_chars(&obj, 180),
            epistemic_status: r.get(6)?,
            investigation_status: r.get(7)?,
            evidence_basis: r.get(8)?,
            evidence_ref: r.get(9)?,
            rival_refutation: r.get(10)?,
            reconsider_if: r.get(11)?,
            visibility,
            discreet: false,
            dream_kind: None,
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
        visibility: default_visibility_group(),
        discreet: false,
        dream_kind: None,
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

struct PeerMeta {
    kind: String,
    title: String,
    author_agent: Option<String>,
    occurred_at: Option<String>,
    visibility: String,
    discreet: bool,
    dream_kind: Option<String>,
}

fn lookup_item_peer_meta(conn: &Connection, id: &str) -> PeerMeta {
    let ep_vis_col = if has_column(conn, "episodes", "visibility") {
        "COALESCE(visibility, 'group')"
    } else {
        "'group'"
    };
    let ep_discreet_col = if has_column(conn, "episodes", "discreet") {
        "COALESCE(discreet, 0)"
    } else {
        "0"
    };
    let ep_dream_col = if has_column(conn, "episodes", "dream_kind") {
        "dream_kind"
    } else {
        "NULL"
    };
    let ep_sql = format!(
        "SELECT title, author_agent, occurred_at, {ep_vis_col}, {ep_discreet_col}, {ep_dream_col}
         FROM episodes WHERE id = ?1"
    );
    if let Ok(meta) = conn.query_row(&ep_sql, params![id], |r| {
        let title: String = r.get(0)?;
        let vis_raw: Option<String> = r.get(3)?;
        let disc_i: i64 = r.get(4)?;
        let dream_raw: Option<String> = r.get(5)?;
        Ok(PeerMeta {
            kind: "episode".to_string(),
            title,
            author_agent: r.get(1)?,
            occurred_at: r.get(2)?,
            visibility: normalize_visibility(vis_raw),
            discreet: disc_i != 0,
            dream_kind: normalize_dream_kind_opt(dream_raw),
        })
    }) {
        return meta;
    }
    if let Ok(meta) = conn.query_row(
        "SELECT title, author_agent,
                CASE WHEN trim(ifnull(end_date, '')) != '' THEN end_date ELSE created_at END
         FROM chapters WHERE id = ?1",
        params![id],
        |r| {
            Ok(PeerMeta {
                kind: "chapter".to_string(),
                title: r.get(0)?,
                author_agent: r.get(1)?,
                occurred_at: r.get(2)?,
                visibility: default_visibility_group(),
                discreet: false,
                dream_kind: None,
            })
        },
    ) {
        return meta;
    }
    if let Ok(meta) = conn.query_row(
        "SELECT subject, predicate, author_agent,
                CASE WHEN trim(ifnull(recorded_at, '')) != '' THEN recorded_at ELSE valid_from END,
                scope
         FROM facts WHERE id = ?1",
        params![id],
        |r| {
            let s: String = r.get(0)?;
            let p: String = r.get(1)?;
            let scope: String = r.get(4)?;
            Ok(PeerMeta {
                kind: "fact".to_string(),
                title: format!("{s}.{p}"),
                author_agent: r.get(2)?,
                occurred_at: r.get(3)?,
                visibility: visibility_for_scope(&scope),
                discreet: false,
                dream_kind: None,
            })
        },
    ) {
        return meta;
    }
    PeerMeta {
        kind: "ref".to_string(),
        title: id.to_string(),
        author_agent: None,
        occurred_at: None,
        visibility: default_visibility_group(),
        discreet: false,
        dream_kind: None,
    }
}

fn parse_episode_row(
    r: &rusqlite::Row<'_>,
    link_counts: &HashMap<String, i64>,
) -> rusqlite::Result<EpisodeRow> {
    let id: String = r.get(0)?;
    let title: String = r.get(3)?;
    let narrative: String = r.get(4)?;
    let tags_json: String = r.get(10)?;
    let tags: Vec<String> = serde_json::from_str(&tags_json).unwrap_or_default();
    let people_json: String = r.get(11)?;
    let projects_json: String = r.get(12)?;
    let pinned_i: i64 = r.get(9)?;
    let link_count = *link_counts.get(&id).unwrap_or(&0);
    let vis_raw: Option<String> = r.get(19)?;
    let disc_i: i64 = r.get(20)?;
    let dream_raw: Option<String> = r.get(21)?;
    Ok(EpisodeRow {
        id,
        occurred_at: r.get(1)?,
        local_date: r.get(2)?,
        title,
        snippet: truncate_chars(&narrative, 180),
        narrative,
        author_agent: r.get(5)?,
        category: r.get(6)?,
        significance: r.get(7)?,
        mood: r.get(8)?,
        pinned: pinned_i != 0,
        tags,
        people: serde_json::from_str(&people_json).unwrap_or_default(),
        projects: serde_json::from_str(&projects_json).unwrap_or_default(),
        link_count,
        epistemic_status: r.get(13)?,
        investigation_status: r.get(14)?,
        evidence_basis: r.get(15)?,
        evidence_ref: r.get(16)?,
        rival_refutation: r.get(17)?,
        reconsider_if: r.get(18)?,
        visibility: normalize_visibility(vis_raw),
        discreet: disc_i != 0,
        dream_kind: normalize_dream_kind_opt(dream_raw),
    })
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

fn resolve_canonical_embedder_model(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return crate::config::DEFAULT_EMBEDDING_MODEL.to_string();
    }
    if let Some(spec) = crate::embedder::lookup_onnx_model(trimmed) {
        return spec.model_id.to_string();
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

fn has_table(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name = ?1 LIMIT 1",
        params![table],
        |_| Ok(true),
    )
    .unwrap_or(false)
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

fn truncate_chars(s: &str, max_chars: usize) -> String {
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

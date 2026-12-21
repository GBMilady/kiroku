//! Read-only SQLite & redacted config data provider for Kiroku Desktop.
//!
//! Strictly opens `chronicle.db` with `SQLITE_OPEN_READ_ONLY` so the live chronicle
//! is never mutated or write-locked.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{Connection, OpenFlags, params};
use serde::{Deserialize, Serialize};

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
    pub detected: bool,
    pub mcp_wired: bool,
    pub config_path: String,
    pub sample_snippet: String,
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
pub struct BackupDestPreview {
    pub path: String,
    pub mounted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RedactedConfigSnapshot {
    pub config_path: String,
    pub exists: bool,
    pub config_error: Option<String>,
    pub default_agent_id: String,
    pub timezone: String,
    pub user_aliases: Vec<String>,
    pub aliases: Vec<(String, String)>,
    pub workspace_aliases: Vec<(String, String)>,
    pub watcher_enabled: bool,
    pub watcher_interval_secs: i64,
    pub watcher_embed_new_turns: bool,
    pub embedder_backend: String,
    pub embedder_model: String,
    pub vector_cache_quant: String,
    pub recency_weight: f64,
    pub boot_brief_budget_bytes: i64,
    pub sleep_enabled: bool,
    pub sleep_interval_hours: i64,
    pub sleep_idle_mins: i64,
    pub sleep_timeout_secs: i64,
    pub sleep_agents: Vec<SleepAgentPreview>,
    pub backup_enabled: bool,
    pub backup_interval_hours: i64,
    pub backup_keep_daily: i64,
    pub backup_keep_weekly: i64,
    pub backup_include_slim: bool,
    pub backup_include_transcripts: bool,
    pub backup_dests: Vec<BackupDestPreview>,
    pub backup_vault_dir: Option<String>,
    pub backup_vault_push: bool,
    pub http_enabled: bool,
    pub http_bind: String,
    pub integrity_hmac_configured: bool,
    pub reranker_enabled: bool,
    pub reranker_url: Option<String>,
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
                "SELECT substr(head_hash, 1, 10), algo FROM integrity_heads ORDER BY head_seq DESC LIMIT 1",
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
        })
    }

    pub fn list_episodes(
        &self,
        query: Option<&str>,
        author: Option<&str>,
        category: Option<&str>,
        epistemic_status: Option<&str>,
        limit: usize,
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

        let link_counts = self.load_link_counts(&conn);
        let has_rigor = has_column(&conn, "episodes", "epistemic_status");
        if ep_status.is_some() && !has_rigor {
            return Ok(Vec::new());
        }
        let rigor_cols_e = if has_rigor {
            "e.epistemic_status, e.investigation_status, e.evidence_basis, e.evidence_ref, e.rival_refutation, e.reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };
        let rigor_cols = if has_rigor {
            "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
        } else {
            "NULL, NULL, NULL, NULL, NULL, NULL"
        };
        let status_clause_e = if has_rigor {
            "AND (?4 IS NULL OR e.epistemic_status = ?4 OR e.investigation_status = ?4)"
        } else {
            "AND (?4 IS NULL)"
        };
        let status_clause = if has_rigor {
            "AND (?4 IS NULL OR epistemic_status = ?4 OR investigation_status = ?4)"
        } else {
            "AND (?4 IS NULL)"
        };

        if let Some(qstr) = q {
            let tokens: Vec<String> = qstr
                .split_whitespace()
                .map(|t| {
                    let clean: String = t
                        .chars()
                        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                        .collect();
                    if clean.is_empty() {
                        String::new()
                    } else {
                        format!("\"{clean}\"*")
                    }
                })
                .filter(|s| !s.is_empty())
                .collect();

            if !tokens.is_empty() {
                let fts_query = tokens.join(" ");
                let sql = format!(
                    "SELECT e.id, e.occurred_at, e.local_date, e.title, e.narrative,
                            e.author_agent, e.category, e.significance, e.mood, e.pinned,
                            e.tags_json, e.people_json, e.projects_json,
                            {rigor_cols_e}
                     FROM episodes_fts f
                     JOIN episodes e ON e.id = f.id
                     WHERE episodes_fts MATCH ?1
                       AND e.archived = 0
                       AND (?2 IS NULL OR e.author_agent = ?2)
                       AND (?3 IS NULL OR e.category = ?3)
                       {status_clause_e}
                     ORDER BY bm25(episodes_fts), e.occurred_at DESC
                     LIMIT ?5"
                );
                if let Ok(mut stmt) = conn.prepare(&sql) {
                    let rows = stmt
                        .query_map(params![fts_query, author, category, ep_status, lim], |r| {
                            parse_episode_row(r, &link_counts)
                        })?
                        .flatten()
                        .collect::<Vec<_>>();
                    if !rows.is_empty() {
                        return Ok(rows);
                    }
                }
            }

            let pat = format!("%{qstr}%");
            let sql = format!(
                "SELECT id, occurred_at, local_date, title, narrative,
                        author_agent, category, significance, mood, pinned,
                        tags_json, people_json, projects_json,
                        {rigor_cols}
                 FROM episodes
                 WHERE archived = 0
                   AND (title LIKE ?1 OR narrative LIKE ?1 OR tags_json LIKE ?1 OR projects_json LIKE ?1)
                   AND (?2 IS NULL OR author_agent = ?2)
                   AND (?3 IS NULL OR category = ?3)
                   {status_clause}
                 ORDER BY occurred_at DESC
                 LIMIT ?5"
            );
            let mut stmt = conn.prepare(&sql)?;
            let rows = stmt
                .query_map(params![pat, author, category, ep_status, lim], |r| {
                    parse_episode_row(r, &link_counts)
                })?
                .flatten()
                .collect();
            return Ok(rows);
        }

        let sql = format!(
            "SELECT id, occurred_at, local_date, title, narrative,
                    author_agent, category, significance, mood, pinned,
                    tags_json, people_json, projects_json,
                    {rigor_cols}
             FROM episodes
             WHERE archived = 0
               AND (?1 IS NULL OR author_agent = ?1)
               AND (?2 IS NULL OR category = ?2)
               AND (?3 IS NULL OR {ep_cond})
             ORDER BY occurred_at DESC
             LIMIT ?4",
            ep_cond = if has_rigor {
                "(epistemic_status = ?3 OR investigation_status = ?3)"
            } else {
                "1 = 0"
            }
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params![author, category, ep_status, lim], |r| {
                parse_episode_row(r, &link_counts)
            })?
            .flatten()
            .collect();
        Ok(rows)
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

    pub fn list_facts(&self, include_retired: bool) -> Result<Vec<FactRow>> {
        let conn = self.conn()?;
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
                 ORDER BY (valid_to IS NOT NULL OR superseded_by IS NOT NULL) ASC, recorded_at DESC
                 LIMIT 200"
            )
        } else {
            format!(
                "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                        valid_from, valid_to, superseded_by, source_episode_id, notes,
                        {rigor_cols}
                 FROM facts
                 WHERE valid_to IS NULL AND superseded_by IS NULL
                 ORDER BY recorded_at DESC
                 LIMIT 200"
            )
        };
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map([], |r| {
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
        let mut stmt = conn.prepare(
            "SELECT scope, head_seq, head_hash, algo, updated_at
             FROM integrity_heads
             ORDER BY head_seq DESC",
        )?;
        let integrity_heads: Vec<IntegrityHeadRow> = stmt
            .query_map([], |r| {
                Ok(IntegrityHeadRow {
                    scope: r.get(0)?,
                    head_seq: r.get(1)?,
                    head_hash: r.get(2)?,
                    algo: r.get(3)?,
                    updated_at: r.get(4)?,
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
        let harness_defs: [(&str, &str, PathBuf, PathBuf, &str); 8] = [
            (
                "Claude Code",
                "claude",
                home.join(".claude"),
                home.join(".claude.json"),
                "kiroku install-mcp --harness claude --agent-id opus --apply",
            ),
            (
                "Antigravity / T3 Code",
                "antigravity",
                home.join(".t3"),
                agy_cfg,
                "kiroku install-mcp --harness antigravity --agent-id neon --apply",
            ),
            (
                "Codex CLI",
                "codex",
                home.join(".codex"),
                home.join(".codex").join("config.toml"),
                "kiroku install-mcp --harness codex --agent-id astra",
            ),
            (
                "Cursor IDE",
                "cursor",
                home.join(".cursor"),
                home.join(".cursor").join("mcp.json"),
                "kiroku install-mcp --harness cursor --agent-id default --apply",
            ),
            (
                "OpenCode",
                "opencode",
                home.join(".config").join("opencode"),
                opencode_cfg,
                "kiroku install-mcp --harness opencode --agent-id default",
            ),
            (
                "Hermes Agent",
                "hermes",
                home.join(".hermes"),
                home.join(".hermes").join("config.yaml"),
                "kiroku install-hermes-plugin --all-profiles --apply",
            ),
            (
                "Grok CLI",
                "grok",
                home.join(".grok"),
                home.join(".grok").join("config.toml"),
                "kiroku install-mcp --harness grok --agent-id grok",
            ),
            (
                "Pi / Oh My Pi",
                "omp",
                home.join(".omp"),
                home.join(".omp").join("agent").join("mcp.json"),
                "kiroku install-mcp --harness omp --agent-id default --apply",
            ),
        ];
        let harnesses = harness_defs
            .into_iter()
            .map(|(name, slug, dir_p, cfg_p, cmd)| {
                let detected = !home.as_os_str().is_empty() && (dir_p.exists() || cfg_p.exists());
                let mcp_wired = detected && is_kiroku_mcp_wired(slug, &cfg_p);
                HarnessProbe {
                    name: name.to_string(),
                    slug: slug.to_string(),
                    detected,
                    mcp_wired,
                    config_path: cfg_p.display().to_string(),
                    sample_snippet: cmd.to_string(),
                }
            })
            .collect();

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
            rss_mb: current_rss_mb(),
            activity_30d,
        })
    }

    pub fn list_raw_turns(&self, query: Option<&str>, limit: usize) -> Result<Vec<RawTurnRow>> {
        let conn = self.conn()?;
        let q = query.map(str::trim).filter(|s| !s.is_empty());
        let lim = limit.clamp(1, 150) as i64;
        if let Some(qstr) = q {
            let pat = format!("%{qstr}%");
            let mut stmt = conn.prepare(
                "SELECT id, conversation_id, step_index, role, local_date, occurred_at,
                        thread_title, workspace, author_agent, model_name, thread_kind,
                        content, char_count
                 FROM raw_index
                 WHERE thread_title LIKE ?1 OR content LIKE ?1 OR workspace LIKE ?1
                 ORDER BY occurred_at DESC
                 LIMIT ?2",
            )?;
            let rows = stmt
                .query_map(params![pat, lim], |r| {
                    let content: String = r.get(11)?;
                    Ok(RawTurnRow {
                        id: r.get(0)?,
                        conversation_id: r.get(1)?,
                        step_index: r.get(2)?,
                        role: r.get(3)?,
                        local_date: r.get(4)?,
                        occurred_at: r.get(5)?,
                        thread_title: r.get(6)?,
                        workspace: r.get(7)?,
                        author_agent: r.get(8)?,
                        model_name: r.get(9)?,
                        thread_kind: r.get(10)?,
                        snippet: truncate_chars(&content, 260),
                        char_count: r.get(12)?,
                    })
                })?
                .flatten()
                .collect();
            return Ok(rows);
        }

        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, step_index, role, local_date, occurred_at,
                    thread_title, workspace, author_agent, model_name, thread_kind,
                    content, char_count
             FROM raw_index
             ORDER BY occurred_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt
            .query_map(params![lim], |r| {
                let content: String = r.get(11)?;
                Ok(RawTurnRow {
                    id: r.get(0)?,
                    conversation_id: r.get(1)?,
                    step_index: r.get(2)?,
                    role: r.get(3)?,
                    local_date: r.get(4)?,
                    occurred_at: r.get(5)?,
                    thread_title: r.get(6)?,
                    workspace: r.get(7)?,
                    author_agent: r.get(8)?,
                    model_name: r.get(9)?,
                    thread_kind: r.get(10)?,
                    snippet: truncate_chars(&content, 260),
                    char_count: r.get(12)?,
                })
            })?
            .flatten()
            .collect();
        Ok(rows)
    }

    pub fn raw_turn_content(&self, id: &str) -> Result<String> {
        let conn = self.conn()?;
        let content: String = conn.query_row(
            "SELECT content FROM raw_index WHERE id = ?1",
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
        let val: toml::Value = if exists {
            match std::fs::read_to_string(&cfg_path) {
                Ok(raw) => match toml::from_str(&raw) {
                    Ok(v) => v,
                    Err(e) => {
                        config_error = Some(format!("config.toml parse error: {e}"));
                        toml::Value::Table(toml::map::Map::new())
                    }
                },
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

        let integrity_hmac_configured = get_tbl("integrity")
            .and_then(|t| t.get("key_file"))
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty())
            || std::env::var("KIROKU_INTEGRITY_KEY").is_ok();

        let raw_rigor_cats = get_str_vec("rigor", "categories");
        let rigor_categories = if raw_rigor_cats.is_empty() {
            vec!["engineering".to_string(), "research".to_string()]
        } else {
            raw_rigor_cats
        };

        Ok(RedactedConfigSnapshot {
            config_path: cfg_path.display().to_string(),
            exists,
            config_error,
            default_agent_id: get_str("defaults", "agent_id", "default"),
            timezone: get_str("defaults", "timezone", "UTC"),
            user_aliases: get_str_vec("user", "aliases"),
            aliases,
            workspace_aliases,
            watcher_enabled: get_bool("watcher", "enabled", true),
            watcher_interval_secs: get_i64("watcher", "interval_secs", 120),
            watcher_embed_new_turns: get_bool("watcher", "embed_new_turns", true),
            embedder_backend: get_str("embedder", "backend", "onnx"),
            embedder_model: get_str("embedder", "model", "BAAI/bge-base-en-v1.5"),
            vector_cache_quant: get_str("search", "vector_cache_quant", "auto"),
            recency_weight: get_f64("search", "recency_weight", 0.0),
            boot_brief_budget_bytes: get_i64("boot", "brief_budget_bytes", 8192),
            sleep_enabled: get_bool("sleep", "enabled", false),
            sleep_interval_hours: get_i64("sleep", "interval_hours", 12),
            sleep_idle_mins: get_i64("sleep", "idle_mins", 15),
            sleep_timeout_secs: get_i64("sleep", "timeout_secs", 300),
            sleep_agents,
            backup_enabled: get_bool("backup", "enabled", false),
            backup_interval_hours: get_i64("backup", "interval_hours", 6),
            backup_keep_daily: get_i64("backup", "keep_daily", 14),
            backup_keep_weekly: get_i64("backup", "keep_weekly", 4),
            backup_include_slim: get_bool("backup", "include_slim", false),
            backup_include_transcripts: get_bool("backup", "include_transcripts", false),
            backup_dests,
            backup_vault_dir: get_tbl("backup")
                .and_then(|t| t.get("vault_dir"))
                .and_then(|v| v.as_str())
                .map(str::to_string),
            backup_vault_push: get_bool("backup", "vault_push", true),
            http_enabled: get_bool("http", "enabled", false),
            http_bind: get_str("http", "bind", "127.0.0.1:47717"),
            integrity_hmac_configured,
            reranker_enabled: get_bool("reranker", "enabled", false),
            reranker_url: get_tbl("reranker")
                .and_then(|t| t.get("url"))
                .and_then(|v| v.as_str())
                .map(sanitize_url_credentials),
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
        "hermes" => raw.lines().any(|l| {
            let t = l.trim();
            t.starts_with("kiroku:")
                || t == "memory_provider: kiroku"
                || t == "provider: kiroku"
                || t.contains("kiroku")
                    && (t.contains("memory_provider") || t.contains("mcp_servers"))
        }),
        _ => false,
    }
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

        for sock in candidates {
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
    if ml.contains("gemini") || ml.contains("neon") {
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
        "neon" | "gemini" => Some("agy"),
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
                archived INTEGER NOT NULL DEFAULT 0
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

        let eps = store.list_episodes(None, None, None, None, 50).unwrap();
        assert_eq!(eps.len(), 1);
        assert!(eps[0].epistemic_status.is_none());

        let filtered = store
            .list_episodes(None, None, None, Some("confirmed"), 50)
            .unwrap();
        assert!(filtered.is_empty());

        let facts = store.list_facts(true).unwrap();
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
            .list_episodes(None, None, None, Some("confirmed"), 50)
            .unwrap();
        assert_eq!(conf.len(), 1);
        assert_eq!(conf[0].id, "ep-v4-1");
        assert_eq!(conf[0].evidence_ref.as_deref(), Some("commit:abc1234"));

        let parked = store
            .list_episodes(None, None, None, Some("parked"), 50)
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

        let _ = std::fs::remove_dir_all(&dir);
    }
}

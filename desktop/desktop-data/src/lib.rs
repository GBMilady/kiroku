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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CausalGraph {
    pub center_id: String,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<CausalEdge>,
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
pub struct SleepAgentPreview {
    pub agent_id: String,
    pub harness: String,
    pub model: String,
    pub tool_policy: String,
    pub dream_on_idle: bool,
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

pub fn resolve_db_path() -> PathBuf {
    if let Ok(p) = std::env::var("KIROKU_DESKTOP_DB") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return pb;
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/Users/kirtaner".to_string());
    let candidates = [
        PathBuf::from(&home).join("Kiroku/data/chronicle.db"),
        PathBuf::from(&home).join(".local/share/kiroku/chronicle.db"),
        PathBuf::from(&home).join(".local/share/kiroku/kiroku.db"),
    ];
    for c in &candidates {
        if c.exists() {
            return c.clone();
        }
    }
    candidates[0].clone()
}

pub fn current_rss_mb() -> f64 {
    #[cfg(target_os = "macos")]
    {
        // Lightweight mach task_info / ps fallback without extra crates
        if let Ok(out) = std::process::Command::new("ps")
            .args(["-o", "rss=", "-p", &std::process::id().to_string()])
            .output()
            && let Ok(s) = String::from_utf8(out.stdout)
            && let Ok(kb) = s.trim().parse::<f64>()
        {
            return (kb / 1024.0 * 10.0).round() / 10.0;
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
        .with_context(|| format!("failed to open read-only SQLite DB at {}", self.path.display()))?;
        let _ = conn.busy_timeout(std::time::Duration::from_millis(1500));
        Ok(conn)
    }

    pub fn overview(&self) -> Result<OverviewStats> {
        let conn = self.conn()?;
        let episodes: i64 = conn.query_row("SELECT count(*) FROM episodes WHERE archived=0", [], |r| r.get(0))?;
        let chapters: i64 = conn.query_row("SELECT count(*) FROM chapters WHERE archived=0", [], |r| r.get(0))?;
        let facts_total: i64 = conn.query_row("SELECT count(*) FROM facts", [], |r| r.get(0))?;
        let facts_active: i64 = conn.query_row(
            "SELECT count(*) FROM facts WHERE valid_to IS NULL AND superseded_by IS NULL",
            [],
            |r| r.get(0),
        )?;
        let raw_turns: i64 = conn.query_row("SELECT count(*) FROM raw_index", [], |r| r.get(0))?;
        let causal_links: i64 = conn.query_row("SELECT count(*) FROM causal_links", [], |r| r.get(0))?;
        let core_sections: i64 = conn.query_row("SELECT count(*) FROM core_memory", [], |r| r.get(0))?;
        let chain_scopes: i64 = conn.query_row("SELECT count(*) FROM integrity_heads", [], |r| r.get(0))?;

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
        if let Ok(mut stmt) = conn.prepare("SELECT author_agent, count(*) FROM chapters WHERE archived=0 GROUP BY author_agent") {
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
        })
    }

    pub fn list_episodes(
        &self,
        query: Option<&str>,
        author: Option<&str>,
        category: Option<&str>,
        limit: usize,
    ) -> Result<Vec<EpisodeRow>> {
        let conn = self.conn()?;
        let q = query.map(str::trim).filter(|s| !s.is_empty());
        let author = author.map(str::trim).filter(|s| !s.is_empty() && *s != "all");
        let category = category.map(str::trim).filter(|s| !s.is_empty() && *s != "all");
        let lim = limit.clamp(1, 250) as i64;

        let link_counts = self.load_link_counts(&conn);

        if let Some(qstr) = q {
            // Sanitize query for FTS5 MATCH (quote tokens with prefix wildcard)
            let tokens: Vec<String> = qstr
                .split_whitespace()
                .map(|t| {
                    let clean: String = t.chars().filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect();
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
                let sql = "SELECT e.id, e.occurred_at, e.local_date, e.title, e.narrative,
                                  e.author_agent, e.category, e.significance, e.mood, e.pinned,
                                  e.tags_json, e.people_json, e.projects_json
                           FROM episodes_fts f
                           JOIN episodes e ON e.id = f.id
                           WHERE episodes_fts MATCH ?1
                             AND e.archived = 0
                             AND (?2 IS NULL OR e.author_agent = ?2)
                             AND (?3 IS NULL OR e.category = ?3)
                           ORDER BY bm25(episodes_fts), e.occurred_at DESC
                           LIMIT ?4";
                if let Ok(mut stmt) = conn.prepare(sql) {
                    let rows = stmt
                        .query_map(params![fts_query, author, category, lim], |r| {
                            parse_episode_row(r, &link_counts)
                        })?
                        .flatten()
                        .collect::<Vec<_>>();
                    if !rows.is_empty() {
                        return Ok(rows);
                    }
                }
            }

            // LIKE fallback
            let pat = format!("%{qstr}%");
            let mut stmt = conn.prepare(
                "SELECT id, occurred_at, local_date, title, narrative,
                        author_agent, category, significance, mood, pinned,
                        tags_json, people_json, projects_json
                 FROM episodes
                 WHERE archived = 0
                   AND (title LIKE ?1 OR narrative LIKE ?1 OR tags_json LIKE ?1 OR projects_json LIKE ?1)
                   AND (?2 IS NULL OR author_agent = ?2)
                   AND (?3 IS NULL OR category = ?3)
                 ORDER BY occurred_at DESC
                 LIMIT ?4",
            )?;
            let rows = stmt
                .query_map(params![pat, author, category, lim], |r| {
                    parse_episode_row(r, &link_counts)
                })?
                .flatten()
                .collect();
            return Ok(rows);
        }

        let mut stmt = conn.prepare(
            "SELECT id, occurred_at, local_date, title, narrative,
                    author_agent, category, significance, mood, pinned,
                    tags_json, people_json, projects_json
             FROM episodes
             WHERE archived = 0
               AND (?1 IS NULL OR author_agent = ?1)
               AND (?2 IS NULL OR category = ?2)
             ORDER BY occurred_at DESC
             LIMIT ?3",
        )?;
        let rows = stmt
            .query_map(params![author, category, lim], |r| {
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

        let mut nodes: Vec<GraphNode> = Vec::with_capacity(hops.len());
        for (nid, hop) in hops {
            nodes.push(self.lookup_node(&conn, &nid, hop));
        }
        nodes.sort_by(|a, b| a.hop.cmp(&b.hop).then_with(|| a.id.cmp(&b.id)));

        Ok(CausalGraph {
            center_id: start_id,
            nodes,
            edges: kept_edges,
        })
    }

    /// Return EVERY active episode and chapter plus ALL causal_links for the full 3D constellation view!
    pub fn full_constellation(&self) -> Result<CausalGraph> {
        let conn = self.conn()?;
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
            })
        })?;
        for n in ch_rows.flatten() {
            seen.insert(n.id.clone());
            nodes.push(n);
        }

        // Load all active episodes (hop encodes tier: 0 = hub >=4 links, 1 = linked >=1, 2 = standalone)
        let mut ep_stmt = conn.prepare(
            "SELECT id, title, author_agent, local_date, category, narrative, pinned
             FROM episodes WHERE archived = 0 ORDER BY occurred_at ASC",
        )?;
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

        Ok(CausalGraph {
            center_id,
            nodes,
            edges: kept_edges,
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
        let sql = if include_retired {
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, superseded_by, source_episode_id, notes
             FROM facts
             ORDER BY (valid_to IS NOT NULL OR superseded_by IS NOT NULL) ASC, recorded_at DESC
             LIMIT 200"
        } else {
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, superseded_by, source_episode_id, notes
             FROM facts
             WHERE valid_to IS NULL AND superseded_by IS NULL
             ORDER BY recorded_at DESC
             LIMIT 200"
        };
        let mut stmt = conn.prepare(sql)?;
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
                })
            })?
            .flatten()
            .collect();
        Ok(rows)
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
            .query_row("SELECT COALESCE(MAX(version), 1) FROM schema_migrations", [], |r| r.get(0))
            .unwrap_or(1);

        let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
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
                home.join(".gemini/antigravity/mcp_config.json"),
                "kiroku install-mcp --harness antigravity --agent-id neon --apply",
            ),
            (
                "Codex CLI",
                "codex",
                home.join(".codex"),
                home.join(".codex/config.toml"),
                "kiroku install-mcp --harness codex --agent-id astra --apply",
            ),
            (
                "Cursor IDE",
                "cursor",
                home.join(".cursor"),
                home.join(".cursor/mcp.json"),
                "kiroku install-mcp --harness cursor --agent-id default --apply",
            ),
            (
                "OpenCode",
                "opencode",
                home.join(".config/opencode"),
                home.join(".config/opencode/opencode.json"),
                "kiroku install-mcp --harness opencode --agent-id default --apply",
            ),
            (
                "Hermes Agent",
                "hermes",
                home.join(".hermes"),
                home.join(".hermes/config.yaml"),
                "kiroku install-hermes-plugin --all-profiles --apply",
            ),
            (
                "Grok CLI",
                "grok",
                home.join(".grok"),
                home.join(".grok/settings.json"),
                "kiroku install-mcp --harness grok --agent-id grok --apply",
            ),
            (
                "Pi / Oh My Pi",
                "omp",
                home.join(".omp"),
                home.join(".omp/agent/mcp.json"),
                "kiroku install-mcp --harness omp --agent-id default --apply",
            ),
        ];
        let harnesses = harness_defs
            .into_iter()
            .map(|(name, slug, dir_p, cfg_p, cmd)| {
                let detected = dir_p.exists() || cfg_p.exists();
                let mcp_wired = std::fs::read_to_string(&cfg_p)
                    .map(|s| s.to_ascii_lowercase().contains("kiroku"))
                    .unwrap_or(false);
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
        let sock = data_dir.join("chronicle.sock");
        let sock_alt = data_dir.join("kiroku.sock");
        let daemon_socket_present = sock.exists() || sock_alt.exists();
        let daemon_pid = std::fs::read_to_string(data_dir.join("chronicle.pid"))
            .or_else(|_| std::fs::read_to_string(data_dir.join("kiroku.pid")))
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        let (pending_sessions_hint, unconsolidated_episodes_hint) =
            if let Ok(raw) = std::fs::read_to_string(data_dir.join(".maintenance_cache.json"))
                && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
            {
                let p = val
                    .get("pending_sessions")
                    .or_else(|| val.get("unreviewed_sessions"))
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                let u = val
                    .get("unconsolidated_episodes")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0);
                (p, u)
            } else {
                (0, 0)
            };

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

    pub fn read_config_redacted(&self) -> Result<RedactedConfigSnapshot> {
        let data_dir = self.path.parent().unwrap_or_else(|| Path::new("."));
        let cfg_path = data_dir.join("config.toml");
        let exists = cfg_path.exists();
        let val: toml::Value = if exists {
            let raw = std::fs::read_to_string(&cfg_path).unwrap_or_default();
            toml::from_str(&raw).unwrap_or(toml::Value::Table(toml::map::Map::new()))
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
                        agent_id: t.get("agent_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        harness: t.get("harness").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        model: t.get("model").and_then(|v| v.as_str()).unwrap_or("default").to_string(),
                        tool_policy: t
                            .get("tool_policy")
                            .and_then(|v| v.as_str())
                            .unwrap_or("kiroku_only")
                            .to_string(),
                        dream_on_idle: t.get("dream_on_idle").and_then(|v| v.as_bool()).unwrap_or(false),
                    })
                    .collect()
            })
            .unwrap_or_default();

        let home = std::env::var("HOME").unwrap_or_default();
        let expand_path = |p: &str| -> PathBuf {
            if let Some(rest) = p.strip_prefix("~/") {
                PathBuf::from(&home).join(rest)
            } else {
                PathBuf::from(p)
            }
        };

        let raw_dests = get_str_vec("backup", "dest");
        let backup_dests = if raw_dests.is_empty() {
            let def_p = data_dir.join("backups");
            vec![BackupDestPreview {
                mounted: def_p.exists(),
                path: def_p.display().to_string(),
            }]
        } else {
            raw_dests
                .into_iter()
                .map(|p| {
                    let ep = expand_path(&p);
                    let mounted = ep.exists() || ep.parent().is_some_and(|par| par.exists());
                    BackupDestPreview { path: p, mounted }
                })
                .collect()
        };

        let integrity_hmac_configured = get_tbl("integrity")
            .and_then(|t| t.get("key_file"))
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty())
            || std::env::var("KIROKU_INTEGRITY_KEY").is_ok();

        Ok(RedactedConfigSnapshot {
            config_path: cfg_path.display().to_string(),
            exists,
            default_agent_id: get_str("defaults", "agent_id", "default"),
            timezone: get_str("defaults", "timezone", "America/New_York"),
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
                .map(str::to_string),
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
        ) {
            if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
                for (id, c) in rows.flatten() {
                    map.insert(id, c);
                }
            }
        }
        map
    }

    fn lookup_node(&self, conn: &Connection, id: &str, hop: u8) -> GraphNode {
        if let Ok(node) = conn.query_row(
            "SELECT title, author_agent, local_date, category, narrative FROM episodes WHERE id = ?1",
            params![id],
            |r| {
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
                })
            },
        ) {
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
                })
            },
        ) {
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
        }
    }
}

fn parse_episode_row(r: &rusqlite::Row<'_>, link_counts: &HashMap<String, i64>) -> rusqlite::Result<EpisodeRow> {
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

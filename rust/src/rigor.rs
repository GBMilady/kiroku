//! Opt-in Research Rigor Layer & Taste-Driven Sleep Discovery (GBMilady/kiroku#12).
//!
//! All write-time enforcement, prior-art lookup, drift auditing, tag-entropy diagnostics,
//! evidence genealogy analysis, and morning-eureka candidate ranking live here so `storage.rs`
//! stays modular and everyday `mode = "off"` users incur zero overhead.

use std::collections::{HashMap, HashSet, VecDeque};

use anyhow::{Result, anyhow};
use chrono::{Duration, Utc};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::config::{ChronicleConfig, GROUP_SCOPE};
use crate::embedder::{decode_vector_into, min_similarity};
use crate::models::{
    EPISTEMIC_STATUSES, EVIDENCE_BASES, EVIDENCE_REL_TYPES, EpistemicTransition, EvidenceLink,
    INVESTIGATION_STATUSES, RigorCue, perspective_for,
};

/// Maximum hops walked by bounded evidence-genealogy BFS.
const GENEALOGY_MAX_DEPTH: usize = 6;
const GENEALOGY_MAX_NODES: usize = 128;

pub fn normalize_opt_text(raw: Option<&str>) -> Option<String> {
    raw.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

pub fn normalize_epistemic_status(raw: Option<&str>) -> Result<Option<String>> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let lc = s.to_ascii_lowercase();
    if !EPISTEMIC_STATUSES.contains(&lc.as_str()) {
        return Err(anyhow!(
            "epistemic_status must be one of: {} (got {s:?})",
            EPISTEMIC_STATUSES.join(", ")
        ));
    }
    Ok(Some(lc))
}

pub fn normalize_investigation_status(raw: Option<&str>) -> Result<Option<String>> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let lc = s.to_ascii_lowercase();
    if !INVESTIGATION_STATUSES.contains(&lc.as_str()) {
        return Err(anyhow!(
            "investigation_status must be one of: {} (got {s:?})",
            INVESTIGATION_STATUSES.join(", ")
        ));
    }
    Ok(Some(lc))
}

pub fn normalize_evidence_basis(raw: Option<&str>) -> Result<Option<String>> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let lc = s.to_ascii_lowercase();
    if !EVIDENCE_BASES.contains(&lc.as_str()) {
        return Err(anyhow!(
            "evidence_basis must be one of: {} (got {s:?})",
            EVIDENCE_BASES.join(", ")
        ));
    }
    Ok(Some(lc))
}

pub fn validate_evidence_rel(rel: &str) -> Result<String> {
    let lc = rel.trim().to_ascii_lowercase();
    if !EVIDENCE_REL_TYPES.contains(&lc.as_str()) {
        return Err(anyhow!(
            "evidence_links[].rel must be one of: {} (got {rel:?})",
            EVIDENCE_REL_TYPES.join(", ")
        ));
    }
    Ok(lc)
}

/// Hard invariant across ALL modes (`off`, `advisory`, `strict`): on any in-scope empirical item,
/// stamping `epistemic_status = "confirmed"` MUST include a non-empty `evidence_ref`.
/// Untagged writes, non-`confirmed` statuses, and Soul Boundary / private / `[user]` items remain
/// 100% exempt.
pub fn require_confirmed_evidence_ref(
    in_scope: bool,
    item_kind: &str,
    epistemic_status: Option<&str>,
    evidence_ref: Option<&str>,
) -> Result<()> {
    if !in_scope || epistemic_status != Some("confirmed") {
        return Ok(());
    }
    let has_ev = evidence_ref.map(|s| !s.trim().is_empty()).unwrap_or(false);
    if !has_ev {
        return Err(anyhow!(
            "`epistemic_status=\"confirmed\"` on in-scope {item_kind} requires a non-empty `evidence_ref` (commit SHA, test command+output, log path, URL, or #episode_id). Omit `epistemic_status` for proposals, snapshots, or routine logs, or use `inferred` / `speculation`."
        ));
    }
    Ok(())
}

/// Validate a write against `[rigor]` rules when `in_scope` is true.
///
/// - `!in_scope`: always returns `Ok(vec![])` (Soul Boundary / private / `[user]` stays zero friction).
/// - Universal invariant (all modes): `epistemic_status == "confirmed"` on an in-scope item ALWAYS
///   requires a non-empty `evidence_ref`.
/// - `mode == "off"`: returns `Ok(vec![])` for all other writes.
/// - `mode == "advisory"`: never fails on untagged writes or missing `rival_refutation`/`reconsider_if`;
///   returns non-blocking advisory hints.
/// - `mode == "strict"`: fails closed before DB mutation if `epistemic_status` is missing or
///   `epistemic_status == "confirmed"` lacks non-empty `evidence_ref`; returns non-blocking hints
///   for missing `rival_refutation` / `reconsider_if` on `refuted` / `parked` / `closed`.
#[allow(clippy::too_many_arguments)]
pub fn validate_rigor_write(
    config: &ChronicleConfig,
    in_scope: bool,
    item_kind: &str,
    epistemic_status: Option<&str>,
    investigation_status: Option<&str>,
    evidence_ref: Option<&str>,
    rival_refutation: Option<&str>,
    reconsider_if: Option<&str>,
    confidence: Option<f64>,
) -> Result<Vec<String>> {
    if !in_scope {
        return Ok(Vec::new());
    }
    require_confirmed_evidence_ref(in_scope, item_kind, epistemic_status, evidence_ref)?;
    if !config.rigor.is_enabled() {
        return Ok(Vec::new());
    }
    let has_ev = evidence_ref.map(|s| !s.trim().is_empty()).unwrap_or(false);
    let has_rival = rival_refutation
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_recon = reconsider_if.map(|s| !s.trim().is_empty()).unwrap_or(false);

    if config.rigor.is_strict() && epistemic_status.is_none() {
        let extra = if item_kind == "episode" {
            " (Note: episode `category` defaults to \"engineering\"; pass category=\"relational\"|\"self_model\"|\"creative\"|\"group_event\" for non-research memories.)"
        } else {
            ""
        };
        return Err(anyhow!(
            "[rigor.mode=\"strict\"] {item_kind} in configured rigor scope requires `epistemic_status` (one of: {}).{extra}",
            EPISTEMIC_STATUSES.join(", ")
        ));
    }

    let mut hints = Vec::new();
    if item_kind == "fact"
        && confidence.unwrap_or(0.0) >= 0.85
        && !has_ev
        && epistemic_status != Some("refuted")
    {
        hints.push(
            "Advisory: high-confidence (>=0.85) technical fact recorded without `evidence_ref`; consider attaching primary grounding.".to_string(),
        );
    }
    if epistemic_status == Some("refuted") && !has_rival {
        hints.push(format!(
            "Advisory: {item_kind} marked `refuted` without `rival_refutation`; record the rival explanation tested or ruled out so future sessions do not prematurely re-litigate."
        ));
    }
    if matches!(investigation_status, Some("parked" | "closed")) && !has_recon {
        hints.push(format!(
            "Advisory: {item_kind} marked `investigation_status=\"{}\"` without `reconsider_if`; add a concise boundary condition stating when it should be reopened.",
            investigation_status.unwrap_or("parked")
        ));
    }
    Ok(hints)
}

/// Validate post-amend rigor state on `kiroku_amend` / in-place transitions:
/// - Universal invariant (all modes when `in_scope`): promoting into `confirmed` without a non-empty
///   `effective_evidence_ref` is always rejected.
/// - In `strict` mode:
///   - A post-amend `confirmed` item MUST have a non-empty `effective_evidence_ref` (blocks clearing
///     `evidence_ref=""` on an already-confirmed item).
///   - Promoting into `confirmed` from any non-confirmed status MUST supply a fresh non-empty
///     `newly_supplied_evidence_ref` in the same call (blocks coasting on a stale pre-amend ref).
/// - In `advisory` (or non-blocking checks in `strict`): returns non-blocking hints.
/// - Reopening (`investigation_status = "reopened"`) never auto-promotes `epistemic_status`.
#[allow(clippy::too_many_arguments)]
pub fn validate_rigor_amend_transition(
    config: &ChronicleConfig,
    in_scope: bool,
    item_kind: &str,
    prev_epistemic_status: Option<&str>,
    effective_epistemic_status: Option<&str>,
    effective_investigation_status: Option<&str>,
    effective_evidence_ref: Option<&str>,
    newly_supplied_evidence_ref: Option<&str>,
    effective_rival_refutation: Option<&str>,
    effective_reconsider_if: Option<&str>,
) -> Result<Vec<String>> {
    if !in_scope {
        return Ok(Vec::new());
    }
    let has_eff_ev = effective_evidence_ref
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_new_ev = newly_supplied_evidence_ref
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_rival = effective_rival_refutation
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let has_recon = effective_reconsider_if
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    let promoting_to_confirmed = effective_epistemic_status == Some("confirmed")
        && prev_epistemic_status != Some("confirmed");

    if promoting_to_confirmed && !has_eff_ev {
        require_confirmed_evidence_ref(
            in_scope,
            item_kind,
            effective_epistemic_status,
            effective_evidence_ref,
        )?;
    }
    if !config.rigor.is_enabled() {
        return Ok(Vec::new());
    }

    if config.rigor.is_strict() {
        if effective_epistemic_status == Some("confirmed") && !has_eff_ev {
            return Err(anyhow!(
                "[rigor.mode=\"strict\"] In-scope {item_kind} with `epistemic_status=\"confirmed\"` requires non-empty `evidence_ref` (cannot clear or omit evidence)."
            ));
        }
        if promoting_to_confirmed && !has_new_ev {
            return Err(anyhow!(
                "[rigor.mode=\"strict\"] Promoting an in-scope {item_kind} to `epistemic_status=\"confirmed\"` requires supplying a fresh non-empty `evidence_ref` in the same call."
            ));
        }
    }

    let mut hints = Vec::new();
    if effective_epistemic_status == Some("confirmed") && !has_eff_ev {
        hints.push(format!(
            "Advisory: {item_kind} has `epistemic_status=\"confirmed\"` without `evidence_ref`; attach a commit SHA, test/benchmark result, or #episode_id."
        ));
    } else if promoting_to_confirmed && !has_new_ev {
        hints.push(format!(
            "Advisory: {item_kind} promoted to `epistemic_status=\"confirmed\"` without supplying a fresh `evidence_ref` in this transition; consider updating `evidence_ref` to cite the confirming evidence."
        ));
    }
    if effective_epistemic_status == Some("refuted") && !has_rival {
        hints.push(format!(
            "Advisory: {item_kind} marked `refuted` without `rival_refutation`; record the rival explanation tested or ruled out."
        ));
    }
    if matches!(effective_investigation_status, Some("parked" | "closed")) && !has_recon {
        hints.push(format!(
            "Advisory: {item_kind} marked `investigation_status=\"{}\"` without `reconsider_if`; add a boundary condition stating when it should be reopened.",
            effective_investigation_status.unwrap_or("parked")
        ));
    }
    Ok(hints)
}

/// True when an episode falls inside empirical calibration scope (respecting the Soul Boundary
/// and configured `rigor.categories` / `rigor.projects` allowlist) regardless of whether
/// `rigor.mode` is `"off"`, `"advisory"`, or `"strict"`.
pub fn is_empirical_episode_scope(
    config: &ChronicleConfig,
    visibility: &str,
    category: &str,
    projects: &[String],
) -> bool {
    if visibility.trim().eq_ignore_ascii_case("private") {
        return false;
    }
    let cat = category.trim().to_ascii_lowercase();
    if !config.rigor.categories.iter().any(|c| c == &cat) {
        return false;
    }
    if config.rigor.projects.is_empty() {
        return true;
    }
    projects.iter().any(|p| {
        let pt = p.trim();
        !pt.is_empty()
            && config
                .rigor
                .projects
                .iter()
                .any(|rp| rp.eq_ignore_ascii_case(pt))
    })
}

/// True when a fact falls inside empirical calibration scope (exempting private lineage facts,
/// `[user]` alias subjects, and `preference` predicates) regardless of `rigor.mode`.
pub fn is_empirical_fact_scope(
    config: &ChronicleConfig,
    scope: &str,
    subject: &str,
    predicate: &str,
) -> bool {
    if config.rigor.fact_scope == "off" {
        return false;
    }
    if !scope.trim().eq_ignore_ascii_case(GROUP_SCOPE) {
        return false;
    }
    let subj = subject.trim();
    if subj.is_empty() {
        return false;
    }
    if config
        .user_aliases
        .iter()
        .any(|ua| ua.eq_ignore_ascii_case(subj))
    {
        return false;
    }
    if predicate.trim().eq_ignore_ascii_case("preference") {
        return false;
    }
    if config.rigor.fact_scope == "projects_only" || !config.rigor.projects.is_empty() {
        return config
            .rigor
            .projects
            .iter()
            .any(|rp| rp.eq_ignore_ascii_case(subj));
    }
    true
}

/// Non-blocking write-time anti-rubber-stamping hints that fire whenever a caller explicitly
/// stamps `epistemic_status = "confirmed"` on an in-scope empirical item without grounding or with
/// `evidence_basis = "derived"` — even when `[rigor] mode = "off"`.
///
/// Soul-boundary items (`!in_scope`) and untagged writes (`epistemic_status = None`) always return
/// an empty list so routine logs and personal/relational memories remain zero-friction.
pub fn calibration_write_hints(
    in_scope: bool,
    item_kind: &str,
    epistemic_status: Option<&str>,
    evidence_basis: Option<&str>,
    evidence_ref: Option<&str>,
    existing_hints: &[String],
) -> Vec<String> {
    if !in_scope || epistemic_status != Some("confirmed") {
        return Vec::new();
    }
    let has_ev = evidence_ref.map(|s| !s.trim().is_empty()).unwrap_or(false);
    let mut hints = Vec::new();
    if !has_ev && !existing_hints.iter().any(|h| h.contains("evidence_ref")) {
        hints.push(format!(
            "[CALIBRATION] {item_kind} tagged `epistemic_status=\"confirmed\"` without `evidence_ref` — reserve `confirmed` for directly executed, reproduced, or measured results with a concrete pointer (commit SHA, test command+output, log, or #episode_id); use `inferred` for static code reads or unexecuted audits, or omit `epistemic_status` on routine logs."
        ));
    }
    if evidence_basis == Some("derived") {
        hints.push(format!(
            "[CALIBRATION] {item_kind} pairs `evidence_basis=\"derived\"` with `epistemic_status=\"confirmed\"` — static code reads and logical deductions usually belong in `inferred` unless backed by direct execution (`observed_directly` or `reproduced`) with `evidence_ref`."
        ));
    }
    hints
}

// ---------------------------------------------------------------------------
// Evidence Genealogy (`causal_links` typed evidence edges + circularity BFS)
// ---------------------------------------------------------------------------

pub fn load_evidence_links(
    conn: &Connection,
    src_type: &str,
    src_id: &str,
) -> Result<Vec<EvidenceLink>> {
    let mut stmt = conn.prepare(
        "SELECT rel_type, target_id FROM causal_links
         WHERE src_type = ?1 AND src_id = ?2
           AND rel_type IN ('derived_from', 'independently_reproduced', 'contradicts', 'supersedes')
         ORDER BY rel_type ASC, target_id ASC",
    )?;
    let rows = stmt
        .query_map(params![src_type, src_id], |r| {
            Ok(EvidenceLink {
                rel: r.get(0)?,
                target_id: r.get(1)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

pub fn replace_evidence_links<F>(
    conn: &Connection,
    src_type: &str,
    src_id: &str,
    links: &[EvidenceLink],
    now: &str,
    mut resolve_target: F,
) -> Result<Vec<EvidenceLink>>
where
    F: FnMut(&Connection, &str) -> Result<String>,
{
    conn.execute(
        "DELETE FROM causal_links
         WHERE src_type = ?1 AND src_id = ?2
           AND rel_type IN ('derived_from', 'independently_reproduced', 'contradicts', 'supersedes')",
        params![src_type, src_id],
    )?;
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for link in links {
        let rel = validate_evidence_rel(&link.rel)?;
        let tid = resolve_target(conn, &link.target_id)?;
        if !tid.is_empty() && tid != src_id && seen.insert((rel.clone(), tid.clone())) {
            conn.execute(
                "INSERT OR IGNORE INTO causal_links(src_type, src_id, rel_type, target_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![src_type, src_id, rel, tid, now],
            )?;
        }
    }
    load_evidence_links(conn, src_type, src_id)
}

/// Append/merge outgoing evidence links onto an existing item without deleting prior links.
/// Used when a non-author lineage updates a shared `scope="group"` fact in place so original
/// provenance edges cannot be silently wiped.
pub fn merge_evidence_links<F>(
    conn: &Connection,
    src_type: &str,
    src_id: &str,
    links: &[EvidenceLink],
    now: &str,
    mut resolve_target: F,
) -> Result<Vec<EvidenceLink>>
where
    F: FnMut(&Connection, &str) -> Result<String>,
{
    let mut seen: HashSet<(String, String)> = HashSet::new();
    for link in links {
        let rel = validate_evidence_rel(&link.rel)?;
        let tid = resolve_target(conn, &link.target_id)?;
        if !tid.is_empty() && tid != src_id && seen.insert((rel.clone(), tid.clone())) {
            conn.execute(
                "INSERT OR IGNORE INTO causal_links(src_type, src_id, rel_type, target_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![src_type, src_id, rel, tid, now],
            )?;
        }
    }
    load_evidence_links(conn, src_type, src_id)
}

fn summarize_evidence_node(
    conn: &Connection,
    item_id: &str,
    caller: &str,
) -> Result<Option<Value>> {
    struct EpRow {
        id: String,
        date: String,
        author: String,
        vis: String,
        cat: String,
        title: String,
        discreet: bool,
        discreet_challenged_by: Option<String>,
        discreet_challenge_reason: Option<String>,
        ep_st: Option<String>,
        inv_st: Option<String>,
    }
    let ep: Option<EpRow> = conn
        .query_row(
            "SELECT id, local_date, author_agent, visibility, category, title,
                    COALESCE(discreet, 0), discreet_challenged_by, discreet_challenge_reason,
                    epistemic_status, investigation_status
             FROM episodes WHERE id = ?1",
            params![item_id],
            |r| {
                Ok(EpRow {
                    id: r.get(0)?,
                    date: r.get(1)?,
                    author: r.get(2)?,
                    vis: r.get(3)?,
                    cat: r.get(4)?,
                    title: r.get(5)?,
                    discreet: r.get::<_, i64>(6).unwrap_or(0) != 0,
                    discreet_challenged_by: r.get(7)?,
                    discreet_challenge_reason: r.get(8)?,
                    ep_st: r.get(9)?,
                    inv_st: r.get(10)?,
                })
            },
        )
        .optional()?;
    if let Some(EpRow {
        id,
        date,
        author,
        vis,
        cat,
        title,
        discreet,
        discreet_challenged_by,
        discreet_challenge_reason,
        ep_st,
        inv_st,
    }) = ep
    {
        if vis == "private" && author != caller {
            return Ok(None);
        }
        let mut node = json!({
            "item_type": "episode",
            "id": id,
            "date": date,
            "author_agent": author,
            "perspective": perspective_for(&author, caller),
            "category": cat,
            "title": title,
            "epistemic_status": ep_st,
            "investigation_status": inv_st,
        });
        if let Some(obj) = node.as_object_mut() {
            if discreet {
                obj.insert("discreet".into(), json!(true));
            }
            if let Some(ref cb) = discreet_challenged_by {
                obj.insert("discreet_challenged_by".into(), json!(cb));
            }
            if let Some(ref cr) = discreet_challenge_reason {
                obj.insert("discreet_challenge_reason".into(), json!(cr));
            }
            if discreet && discreet_challenged_by.is_none() && author != caller {
                obj.insert(
                    "discretion_note".into(),
                    json!(crate::models::DISCREET_COURTESY_NOTE),
                );
            }
        }
        return Ok(Some(node));
    }
    struct FactRow {
        id: String,
        subj: String,
        pred: String,
        scope: String,
        author: String,
        vf: String,
        ep_st: Option<String>,
        inv_st: Option<String>,
    }
    let fact: Option<FactRow> = conn
        .query_row(
            "SELECT id, subject, predicate, scope, author_agent, valid_from, epistemic_status, investigation_status
             FROM facts WHERE id = ?1",
            params![item_id],
            |r| {
                Ok(FactRow {
                    id: r.get(0)?,
                    subj: r.get(1)?,
                    pred: r.get(2)?,
                    scope: r.get(3)?,
                    author: r.get(4)?,
                    vf: r.get(5)?,
                    ep_st: r.get(6)?,
                    inv_st: r.get(7)?,
                })
            },
        )
        .optional()?;
    if let Some(FactRow {
        id,
        subj,
        pred,
        scope,
        author,
        vf,
        ep_st,
        inv_st,
    }) = fact
    {
        if !scope.eq_ignore_ascii_case(GROUP_SCOPE) && !scope.eq_ignore_ascii_case(caller) {
            return Ok(None);
        }
        let eff = if scope.eq_ignore_ascii_case(GROUP_SCOPE) {
            GROUP_SCOPE
        } else {
            author.as_str()
        };
        return Ok(Some(json!({
            "item_type": "fact",
            "id": id,
            "date": vf.chars().take(10).collect::<String>(),
            "author_agent": author,
            "scope": scope,
            "perspective": perspective_for(eff, caller),
            "title": format!("{subj}.{pred}"),
            "epistemic_status": ep_st,
            "investigation_status": inv_st,
        })));
    }
    Ok(Some(json!({ "item_type": "external", "id": item_id })))
}

#[derive(Debug, Clone)]
struct EvidenceNodeMeta {
    item_type: &'static str,
    author_agent: String,
    visible: bool,
    archived: bool,
    discreet_veiled_for_caller: bool,
    epistemic_status: Option<String>,
    category: Option<String>,
    projects: Vec<String>,
    scope: Option<String>,
    subject: Option<String>,
    predicate: Option<String>,
}

fn load_evidence_node_meta(
    conn: &Connection,
    item_id: &str,
    caller: &str,
) -> Option<EvidenceNodeMeta> {
    if let Ok(Some((author, vis, archived, discreet, challenged_by, ep_st, cat, projs_json))) = conn
        .query_row(
            "SELECT author_agent, visibility, archived, COALESCE(discreet, 0), discreet_challenged_by, epistemic_status, category, projects_json
             FROM episodes WHERE id = ?1",
            params![item_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3).unwrap_or(0) != 0,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                ))
            },
        )
        .optional()
    {
        let visible = vis != "private" || author.eq_ignore_ascii_case(caller);
        let discreet_veiled_for_caller =
            discreet && challenged_by.is_none() && !author.eq_ignore_ascii_case(caller);
        let projects: Vec<String> = serde_json::from_str(&projs_json).unwrap_or_default();
        return Some(EvidenceNodeMeta {
            item_type: "episode",
            author_agent: author,
            visible,
            archived: archived != 0,
            discreet_veiled_for_caller,
            epistemic_status: ep_st,
            category: Some(cat),
            projects,
            scope: None,
            subject: None,
            predicate: None,
        });
    }
    if let Ok(Some((author, scope, valid_to, superseded_by, ep_st, subj, pred))) = conn
        .query_row(
            "SELECT author_agent, scope, valid_to, superseded_by, epistemic_status, subject, predicate
             FROM facts WHERE id = ?1",
            params![item_id],
            |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<String>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .optional()
    {
        let visible = scope.eq_ignore_ascii_case(GROUP_SCOPE) || scope.eq_ignore_ascii_case(caller);
        let archived = valid_to.is_some() || superseded_by.is_some();
        return Some(EvidenceNodeMeta {
            item_type: "fact",
            author_agent: author,
            visible,
            archived,
            discreet_veiled_for_caller: false,
            epistemic_status: ep_st,
            category: None,
            projects: Vec::new(),
            scope: Some(scope),
            subject: Some(subj),
            predicate: Some(pred),
        });
    }
    None
}

fn node_is_in_rigor_scope(config: &ChronicleConfig, meta: &EvidenceNodeMeta) -> bool {
    match meta.item_type {
        "episode" => {
            config.rigor_applies_to_episode(meta.category.as_deref().unwrap_or(""), &meta.projects)
        }
        "fact" => config.rigor_applies_to_fact(
            meta.scope.as_deref().unwrap_or(""),
            meta.subject.as_deref().unwrap_or(""),
            meta.predicate.as_deref().unwrap_or(""),
        ),
        _ => false,
    }
}

/// Hydrate outgoing/incoming typed evidence links AND compute bounded evidence genealogy
/// (independent root count vs derived transmission count) to defeat multi-lineage circular
/// corroboration. Only consumes sealed-owner edges (`src_type IN ('episode','fact')` joined to live rows).
pub fn hydrate_evidence_graph(
    conn: &Connection,
    src_type: &str,
    src_id: &str,
    caller: &str,
) -> Result<(Vec<Value>, Vec<Value>, Value)> {
    let outgoing_raw = load_evidence_links(conn, src_type, src_id)?;
    let mut outgoing = Vec::new();
    for l in &outgoing_raw {
        if let Some(mut node) = summarize_evidence_node(conn, &l.target_id, caller)? {
            if let Some(obj) = node.as_object_mut() {
                obj.insert("rel".into(), json!(l.rel));
            }
            outgoing.push(node);
        }
    }

    let mut in_stmt = conn.prepare(
        "SELECT cl.src_id, cl.rel_type FROM causal_links cl
         WHERE cl.target_id = ?1
           AND cl.rel_type IN ('derived_from', 'independently_reproduced', 'contradicts', 'supersedes')
           AND (
               (cl.src_type = 'episode' AND EXISTS (SELECT 1 FROM episodes e WHERE e.id = cl.src_id))
               OR (cl.src_type = 'fact' AND EXISTS (SELECT 1 FROM facts f WHERE f.id = cl.src_id))
           )
         ORDER BY cl.created_at ASC, cl.src_id ASC",
    )?;
    let incoming_raw: Vec<(String, String)> = in_stmt
        .query_map(params![src_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    let mut incoming = Vec::new();
    for (sid, rel) in &incoming_raw {
        if let Some(mut node) = summarize_evidence_node(conn, sid, caller)? {
            if let Some(obj) = node.as_object_mut() {
                obj.insert("rel".into(), json!(rel));
            }
            incoming.push(node);
        }
    }

    let summary = compute_genealogy_summary(conn, src_id, caller)?;
    Ok((outgoing, incoming, summary))
}

/// Bounded BFS over `derived_from` / `independently_reproduced` / `contradicts` edges to separate
/// transmission chains from genuinely independent observations.
///
/// Security & epistemic invariants:
/// - Only consumes `causal_links` owned by live `('episode'|'fact')` rows (matches Option C sealing).
/// - Unresolved/dangling/invisible/archived/refuted nodes NEVER count as independent sources.
/// - `independently_reproduced` only counts when the reproducer is live, visible, non-archived,
///   non-refuted, outside the derived/root cluster, and authored by a different lineage than the root(s).
/// - Derivation cycles (e.g. `A derived_from B` and `B derived_from A`) explicitly trigger
///   `has_derivation_cycle` and `circular_corroboration_warning`.
pub fn compute_genealogy_summary(conn: &Connection, item_id: &str, caller: &str) -> Result<Value> {
    let mut meta_cache: HashMap<String, Option<EvidenceNodeMeta>> = HashMap::new();
    let mut get_meta = |id: &str| -> Option<EvidenceNodeMeta> {
        if let Some(cached) = meta_cache.get(id) {
            return cached.clone();
        }
        let m = load_evidence_node_meta(conn, id, caller);
        meta_cache.insert(id.to_string(), m.clone());
        m
    };

    // 1. Walk upstream `derived_from` edges from `item_id` to find real, visible ultimate root(s)
    //    and collect the directed upstream subgraph for exact cycle detection (diamonds are valid DAGs).
    let mut up_visited: HashSet<String> = HashSet::from([item_id.to_string()]);
    let mut up_queue: VecDeque<(String, usize)> = VecDeque::from([(item_id.to_string(), 0)]);
    let mut roots: HashSet<String> = HashSet::new();
    let mut directed_edges: HashSet<(String, String)> = HashSet::new();

    let mut up_stmt = conn.prepare(
        "SELECT cl.target_id FROM causal_links cl
         WHERE cl.src_id = ?1
           AND cl.rel_type = 'derived_from'
           AND (
               (cl.src_type = 'episode' AND EXISTS (SELECT 1 FROM episodes e WHERE e.id = cl.src_id))
               OR (cl.src_type = 'fact' AND EXISTS (SELECT 1 FROM facts f WHERE f.id = cl.src_id))
           )",
    )?;
    while let Some((cur, depth)) = up_queue.pop_front() {
        let raw_parents: Vec<String> = up_stmt
            .query_map(params![cur], |r| r.get::<_, String>(0))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        let valid_parents: Vec<String> = raw_parents
            .into_iter()
            .filter(|pid| get_meta(pid).map(|m| m.visible).unwrap_or(false))
            .collect();
        if valid_parents.is_empty() || depth >= GENEALOGY_MAX_DEPTH {
            if get_meta(&cur).map(|m| m.visible).unwrap_or(false) {
                roots.insert(cur);
            }
            continue;
        }
        for p in valid_parents {
            directed_edges.insert((cur.clone(), p.clone()));
            if up_visited.len() < GENEALOGY_MAX_NODES && up_visited.insert(p.clone()) {
                up_queue.push_back((p, depth + 1));
            }
        }
    }

    // Collect root authors & refuted-root propagation flag.
    let mut root_authors: HashSet<String> = HashSet::new();
    let mut has_refuted_root = false;
    for r in &roots {
        if let Some(m) = get_meta(r) {
            root_authors.insert(m.author_agent.to_ascii_lowercase());
            if m.epistemic_status.as_deref() == Some("refuted") {
                has_refuted_root = true;
            }
        }
    }
    if root_authors.is_empty()
        && let Some(m) = get_meta(item_id)
    {
        root_authors.insert(m.author_agent.to_ascii_lowercase());
    }

    // 2. Walk downstream `derived_from` from every root (and `item_id`) to collect all derived
    //    transmissions, candidate independent reproductions, and contradictions.
    let mut down_visited: HashSet<String> = HashSet::new();
    let mut down_queue: VecDeque<(String, usize)> = VecDeque::new();
    for r in &roots {
        if down_visited.insert(r.clone()) {
            down_queue.push_back((r.clone(), 0));
        }
    }
    if down_visited.insert(item_id.to_string()) {
        down_queue.push_back((item_id.to_string(), 0));
    }

    let mut derived_nodes: HashSet<String> = HashSet::new();
    let mut repro_candidates: HashSet<String> = HashSet::new();
    let mut contra_nodes: HashSet<String> = HashSet::new();

    let mut down_stmt = conn.prepare(
        "SELECT cl.src_id, cl.rel_type FROM causal_links cl
         WHERE cl.target_id = ?1
           AND cl.rel_type IN ('derived_from', 'independently_reproduced', 'contradicts')
           AND (
               (cl.src_type = 'episode' AND EXISTS (SELECT 1 FROM episodes e WHERE e.id = cl.src_id))
               OR (cl.src_type = 'fact' AND EXISTS (SELECT 1 FROM facts f WHERE f.id = cl.src_id))
           )",
    )?;
    while let Some((cur, depth)) = down_queue.pop_front() {
        if depth >= GENEALOGY_MAX_DEPTH {
            continue;
        }
        let edges: Vec<(String, String)> = down_stmt
            .query_map(params![cur], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (sid, rel) in edges {
            let Some(meta) = get_meta(&sid) else {
                continue;
            };
            if !meta.visible {
                continue;
            }
            match rel.as_str() {
                "derived_from" => {
                    directed_edges.insert((sid.clone(), cur.clone()));
                    derived_nodes.insert(sid.clone());
                    if down_visited.len() < GENEALOGY_MAX_NODES && down_visited.insert(sid.clone())
                    {
                        down_queue.push_back((sid, depth + 1));
                    }
                }
                "independently_reproduced" => {
                    repro_candidates.insert(sid);
                }
                "contradicts" if !meta.archived => {
                    contra_nodes.insert(sid);
                }
                _ => {}
            }
        }
    }

    // Exact topological cycle detection (Kahn's algorithm) over collected `derived_from` edges:
    // chains, diamonds, and multi-root joins are acyclic (has_cycle = false); true directed cycles
    // (self-loop, 2-cycle, k-cycle) leave unvisited nodes (has_cycle = true).
    let has_cycle = {
        let mut nodes: HashSet<&str> = HashSet::new();
        let mut indegree: HashMap<&str, usize> = HashMap::new();
        let mut adj: HashMap<&str, Vec<&str>> = HashMap::new();
        for (src, dst) in &directed_edges {
            nodes.insert(src.as_str());
            nodes.insert(dst.as_str());
            indegree.entry(src.as_str()).or_insert(0);
            *indegree.entry(dst.as_str()).or_insert(0) += 1;
            adj.entry(src.as_str()).or_default().push(dst.as_str());
        }
        let mut q: VecDeque<&str> = indegree
            .iter()
            .filter_map(|(&n, &deg)| if deg == 0 { Some(n) } else { None })
            .collect();
        let mut visited_cnt = 0usize;
        while let Some(u) = q.pop_front() {
            visited_cnt += 1;
            if let Some(nbrs) = adj.get(u) {
                for &v in nbrs {
                    if let Some(d) = indegree.get_mut(v) {
                        *d -= 1;
                        if *d == 0 {
                            q.push_back(v);
                        }
                    }
                }
            }
        }
        visited_cnt < nodes.len()
    };

    // 3. Validate candidate independent reproductions strictly:
    //    must be live, visible, non-archived, non-refuted, outside the derived/root cluster,
    //    and authored by a distinct lineage from the root observation(s).
    let mut repro_nodes: HashSet<String> = HashSet::new();
    for rid in repro_candidates {
        if roots.contains(&rid) || derived_nodes.contains(&rid) {
            continue;
        }
        let Some(meta) = get_meta(&rid) else {
            continue;
        };
        if !meta.visible || meta.archived || meta.epistemic_status.as_deref() == Some("refuted") {
            continue;
        }
        if root_authors.contains(&meta.author_agent.to_ascii_lowercase()) {
            continue;
        }
        repro_nodes.insert(rid);
    }

    let mut root_ids: Vec<String> = roots.into_iter().collect();
    root_ids.sort();
    let independent_sources = root_ids.len() + repro_nodes.len();
    let derived_citations = derived_nodes.len();
    let circular_warning = has_cycle || (derived_citations >= 3 && independent_sources <= 1);

    Ok(json!({
        "root_ids": root_ids,
        "independent_sources": independent_sources,
        "derived_citations": derived_citations,
        "independent_reproductions": repro_nodes.len(),
        "contradictions": contra_nodes.len(),
        "has_derivation_cycle": has_cycle,
        "has_refuted_root": has_refuted_root,
        "circular_corroboration_warning": circular_warning,
    }))
}

// ---------------------------------------------------------------------------
// First-Class Epistemic Status Transitions (Claude Fable #1)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn record_epistemic_transition(
    tx: &Connection,
    integrity_key: Option<&[u8]>,
    scope: &str,
    visibility: &str,
    item_type: &str,
    item_id: &str,
    actor_agent: &str,
    from_epistemic_status: Option<&str>,
    to_epistemic_status: Option<&str>,
    from_investigation_status: Option<&str>,
    to_investigation_status: Option<&str>,
    evidence_ref: Option<&str>,
    rival_refutation: Option<&str>,
    reconsider_if: Option<&str>,
    reason: &str,
    transitioned_at: &str,
) -> Result<i64> {
    let vis = if visibility.eq_ignore_ascii_case("private") {
        "private"
    } else {
        "group"
    };
    tx.execute(
        "INSERT INTO epistemic_transitions(
             scope, visibility, item_type, item_id, actor_agent,
             from_epistemic_status, to_epistemic_status,
             from_investigation_status, to_investigation_status,
             evidence_ref, rival_refutation, reconsider_if, reason, transitioned_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
        params![
            scope,
            vis,
            item_type,
            item_id,
            actor_agent,
            from_epistemic_status,
            to_epistemic_status,
            from_investigation_status,
            to_investigation_status,
            evidence_ref,
            rival_refutation,
            reconsider_if,
            reason.trim(),
            transitioned_at,
        ],
    )?;
    let tid = tx.last_insert_rowid();
    crate::integrity::seal_epistemic_transition_by_id(
        tx,
        integrity_key,
        tid,
        "status_transition",
        transitioned_at,
    )?;
    Ok(tid)
}

pub fn load_epistemic_transitions(
    conn: &Connection,
    item_type: &str,
    item_id: &str,
) -> Result<Vec<EpistemicTransition>> {
    let mut stmt = conn.prepare(
        "SELECT id, item_type, item_id, actor_agent,
                from_epistemic_status, to_epistemic_status,
                from_investigation_status, to_investigation_status,
                evidence_ref, rival_refutation, reconsider_if, reason, transitioned_at
         FROM epistemic_transitions
         WHERE item_type = ?1 AND item_id = ?2
         ORDER BY id ASC",
    )?;
    let rows = stmt
        .query_map(params![item_type, item_id], |r| {
            Ok(EpistemicTransition {
                id: r.get(0)?,
                item_type: r.get(1)?,
                item_id: r.get(2)?,
                actor_agent: r.get(3)?,
                from_epistemic_status: r.get(4)?,
                to_epistemic_status: r.get(5)?,
                from_investigation_status: r.get(6)?,
                to_investigation_status: r.get(7)?,
                evidence_ref: r.get(8)?,
                rival_refutation: r.get(9)?,
                reconsider_if: r.get(10)?,
                reason: r.get(11)?,
                transitioned_at: r.get(12)?,
            })
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// Caller-scoped epistemic transition reader: when a sibling inspects an episode that was
/// originally recorded `visibility = "private"` and later promoted to `visibility = "group"`,
/// transitions recorded while the episode was private (tracked durably via
/// `epistemic_transitions.visibility = 'private'` — surviving `--force-rebuild-chain` — AND
/// cross-checked against `integrity_ledger` / `promoted_from_private_amend_id` for legacy rows)
/// are hidden so pre-promotion private reasons and evidence refs cannot leak across lineages.
pub fn load_epistemic_transitions_for_caller(
    conn: &Connection,
    item_type: &str,
    item_id: &str,
    author_agent: &str,
    promoted_from_private_amend_id: Option<i64>,
    caller: &str,
) -> Result<Vec<EpistemicTransition>> {
    if item_type != "episode" || author_agent.eq_ignore_ascii_case(caller) {
        return load_epistemic_transitions(conn, item_type, item_id);
    }
    let mut stmt = conn.prepare(
        "SELECT id, item_type, item_id, actor_agent,
                from_epistemic_status, to_epistemic_status,
                from_investigation_status, to_investigation_status,
                evidence_ref, rival_refutation, reconsider_if, reason, transitioned_at,
                COALESCE(visibility, 'group')
         FROM epistemic_transitions
         WHERE item_type = ?1 AND item_id = ?2
         ORDER BY id ASC",
    )?;
    let all_with_vis: Vec<(EpistemicTransition, String)> = stmt
        .query_map(params![item_type, item_id], |r| {
            Ok((
                EpistemicTransition {
                    id: r.get(0)?,
                    item_type: r.get(1)?,
                    item_id: r.get(2)?,
                    actor_agent: r.get(3)?,
                    from_epistemic_status: r.get(4)?,
                    to_epistemic_status: r.get(5)?,
                    from_investigation_status: r.get(6)?,
                    to_investigation_status: r.get(7)?,
                    evidence_ref: r.get(8)?,
                    rival_refutation: r.get(9)?,
                    reconsider_if: r.get(10)?,
                    reason: r.get(11)?,
                    transitioned_at: r.get(12)?,
                },
                r.get::<_, String>(13)?,
            ))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    if all_with_vis.is_empty() {
        return Ok(Vec::new());
    }
    let ledger_promo = crate::integrity::episode_promotion_ledger_seq(conn, item_id)?;
    let promo_amend_at: Option<String> = match promoted_from_private_amend_id {
        Some(aid) => conn
            .query_row(
                "SELECT amended_at FROM amendment_history WHERE id = ?1",
                params![aid],
                |r| r.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten(),
        None => None,
    };
    let mut visible = Vec::with_capacity(all_with_vis.len());
    for (tr, vis) in all_with_vis {
        if vis.eq_ignore_ascii_case("private") {
            continue;
        }
        if let Some((promoted_seq, ref promoted_at)) = ledger_promo {
            let tr_seq: Option<i64> = conn
                .query_row(
                    "SELECT MIN(seq) FROM integrity_ledger
                     WHERE item_type = 'epistemic_transition' AND item_id = ?1",
                    params![tr.id.to_string()],
                    |r| r.get(0),
                )
                .optional()
                .ok()
                .flatten();
            let keep = match tr_seq {
                Some(seq) => seq > promoted_seq,
                None => tr.transitioned_at.as_str() > promoted_at.as_str(),
            };
            if !keep {
                continue;
            }
        } else if let Some(ref pat) = promo_amend_at
            && tr.transitioned_at.as_str() <= pat.as_str()
        {
            continue;
        }
        visible.push(tr);
    }
    Ok(visible)
}

// ---------------------------------------------------------------------------
// Rigor Cues Queue (`morning_eureka`, `drift_review`, etc.)
// ---------------------------------------------------------------------------

pub const MAX_RIGOR_CUE_SUMMARY_CHARS: usize = 1000;

#[allow(clippy::too_many_arguments)]
pub fn queue_rigor_cue(
    conn: &Connection,
    agent_id: &str,
    created_by: &str,
    cue_kind: &str,
    item_type: Option<&str>,
    item_id: Option<&str>,
    trigger_item_id: Option<&str>,
    summary: &str,
    now: &str,
) -> Result<Value> {
    let kind = cue_kind.trim().to_ascii_lowercase();
    if !matches!(
        kind.as_str(),
        "drift_review" | "morning_eureka" | "circular_corroboration" | "tag_entropy"
    ) {
        return Err(anyhow!(
            "cue_kind must be one of: drift_review, morning_eureka, circular_corroboration, tag_entropy (got {cue_kind:?})"
        ));
    }
    let clean_summary = summary.trim();
    if clean_summary.is_empty() {
        return Err(anyhow!("summary must be non-empty"));
    }
    let summary_len = clean_summary.chars().count();
    if summary_len > MAX_RIGOR_CUE_SUMMARY_CHARS {
        return Err(anyhow!(
            "rigor cue summary exceeds maximum length ({summary_len} > {MAX_RIGOR_CUE_SUMMARY_CHARS} chars)"
        ));
    }
    let creator = created_by.trim();
    let it = item_type.map(str::trim).filter(|s| !s.is_empty());
    let iid = item_id.map(str::trim).filter(|s| !s.is_empty());
    let trig = trigger_item_id.map(str::trim).filter(|s| !s.is_empty());

    // Deduplicate open cues for the exact same (agent_id, cue_kind, item_id, trigger_item_id)
    let existing_open: Option<String> = conn
        .query_row(
            "SELECT id FROM rigor_cues
             WHERE agent_id = ?1 AND cue_kind = ?2
               AND COALESCE(item_id, '') = COALESCE(?3, '')
               AND COALESCE(trigger_item_id, '') = COALESCE(?4, '')
               AND status = 'open'
             LIMIT 1",
            params![agent_id, kind, iid, trig],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(eid) = existing_open {
        return Ok(json!({
            "queued": false,
            "duplicate": true,
            "cue_id": eid,
        }));
    }

    // Cooldown: do not re-queue a cue that was explicitly dismissed within the past 7 days.
    let cooldown_cutoff = (Utc::now() - Duration::days(7))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let recent_dismissed: Option<String> = conn
        .query_row(
            "SELECT id FROM rigor_cues
             WHERE agent_id = ?1 AND cue_kind = ?2
               AND COALESCE(item_id, '') = COALESCE(?3, '')
               AND COALESCE(trigger_item_id, '') = COALESCE(?4, '')
               AND status = 'dismissed'
               AND resolved_at >= ?5
             LIMIT 1",
            params![agent_id, kind, iid, trig, cooldown_cutoff],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(did) = recent_dismissed {
        return Ok(json!({
            "queued": false,
            "suppressed_by_cooldown": true,
            "prior_cue_id": did,
        }));
    }

    let short_hex = &Uuid::new_v4().simple().to_string()[..8];
    let cue_id = format!("cue-{}-{short_hex}", kind.replace('_', "-"));
    let inserted = conn.execute(
        "INSERT OR IGNORE INTO rigor_cues(
             id, agent_id, created_by, cue_kind, item_type, item_id, trigger_item_id, summary, status, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 'open', ?9)",
        params![cue_id, agent_id, creator, kind, it, iid, trig, clean_summary, now],
    )?;
    if inserted == 0 {
        let race_existing: Option<String> = conn
            .query_row(
                "SELECT id FROM rigor_cues
                 WHERE agent_id = ?1 AND cue_kind = ?2
                   AND COALESCE(item_id, '') = COALESCE(?3, '')
                   AND COALESCE(trigger_item_id, '') = COALESCE(?4, '')
                   AND status = 'open'
                 LIMIT 1",
                params![agent_id, kind, iid, trig],
                |r| r.get(0),
            )
            .optional()?;
        return Ok(json!({
            "queued": false,
            "duplicate": true,
            "cue_id": race_existing.unwrap_or(cue_id),
        }));
    }
    Ok(json!({
        "queued": true,
        "cue_id": cue_id,
        "agent_id": agent_id,
        "created_by": creator,
        "cue_kind": kind,
    }))
}

pub fn list_rigor_cues(
    conn: &Connection,
    caller_agent: &str,
    status_filter: Option<&str>,
    limit: usize,
) -> Result<Vec<RigorCue>> {
    let st = status_filter.unwrap_or("open").trim().to_ascii_lowercase();
    if !matches!(st.as_str(), "open" | "acknowledged" | "dismissed" | "all") {
        return Err(anyhow!(
            "cue status filter must be one of: open, acknowledged, dismissed, all (got {st:?})"
        ));
    }
    let lim = limit.clamp(1, 50) as i64;
    let mut stmt = if st == "all" {
        conn.prepare(
            "SELECT id, agent_id, created_by, cue_kind, item_type, item_id, trigger_item_id, summary,
                    status, created_at, resolved_at, resolved_by, resolution_note
             FROM rigor_cues
             WHERE lower(agent_id) IN ('group', lower(?1))
             ORDER BY created_at DESC, id DESC
             LIMIT ?2",
        )?
    } else {
        conn.prepare(
            "SELECT id, agent_id, created_by, cue_kind, item_type, item_id, trigger_item_id, summary,
                    status, created_at, resolved_at, resolved_by, resolution_note
             FROM rigor_cues
             WHERE lower(agent_id) IN ('group', lower(?1)) AND status = ?2
             ORDER BY created_at DESC, id DESC
             LIMIT ?3",
        )?
    };
    let map_row = |r: &rusqlite::Row<'_>| -> rusqlite::Result<RigorCue> {
        Ok(RigorCue {
            id: r.get(0)?,
            agent_id: r.get(1)?,
            created_by: r.get(2)?,
            cue_kind: r.get(3)?,
            item_type: r.get(4)?,
            item_id: r.get(5)?,
            trigger_item_id: r.get(6)?,
            summary: r.get(7)?,
            status: r.get(8)?,
            created_at: r.get(9)?,
            resolved_at: r.get(10)?,
            resolved_by: r.get(11)?,
            resolution_note: r.get(12)?,
        })
    };
    let rows = if st == "all" {
        stmt.query_map(params![caller_agent, lim], map_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?
    } else {
        stmt.query_map(params![caller_agent, st, lim], map_row)?
            .collect::<std::result::Result<Vec<_>, _>>()?
    };
    Ok(rows)
}

pub fn resolve_rigor_cue(
    conn: &Connection,
    caller_agent: &str,
    cue_id: &str,
    new_status: &str,
    note: &str,
    now: &str,
) -> Result<Value> {
    let st = new_status.trim().to_ascii_lowercase();
    if st != "acknowledged" && st != "dismissed" {
        return Err(anyhow!(
            "status must be 'acknowledged' or 'dismissed' (got {new_status:?})"
        ));
    }
    let cid = cue_id.trim();
    if cid.is_empty() {
        return Err(anyhow!("cue_id must be non-empty"));
    }
    let changed = conn.execute(
        "UPDATE rigor_cues
         SET status = ?1, resolved_at = ?2, resolved_by = ?3, resolution_note = ?4
         WHERE id = ?5 AND status = 'open' AND lower(agent_id) IN ('group', lower(?3))",
        params![st, now, caller_agent, note.trim(), cid],
    )?;
    if changed == 0 {
        return Err(anyhow!(
            "Open rigor cue not found or not visible to '{caller_agent}' (already resolved or missing): {cid}"
        ));
    }
    Ok(json!({
        "resolved": true,
        "cue_id": cid,
        "status": st,
        "resolved_by": caller_agent,
        "resolved_at": now,
    }))
}

pub fn open_rigor_cue_summary(conn: &Connection, caller_agent: &str) -> Result<Value> {
    let mut stmt = conn.prepare(
        "SELECT cue_kind, COUNT(*) FROM rigor_cues
         WHERE lower(agent_id) IN ('group', lower(?1)) AND status = 'open'
         GROUP BY cue_kind",
    )?;
    let mut eureka = 0i64;
    let mut drift = 0i64;
    let mut other = 0i64;
    for row in stmt.query_map(params![caller_agent], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })? {
        let (kind, cnt) = row?;
        match kind.as_str() {
            "morning_eureka" => eureka += cnt,
            "drift_review" => drift += cnt,
            _ => other += cnt,
        }
    }
    Ok(json!({
        "total_open": eureka + drift + other,
        "eureka_open": eureka,
        "drift_open": drift,
        "other_open": other,
    }))
}

// ---------------------------------------------------------------------------
// Tag-Entropy Collapse Diagnostic (Claude Fable #2)
// ---------------------------------------------------------------------------

/// Rolling window cap per item kind so long-lived vaults can detect recent collapse AND recover
/// once tagging discipline improves.
const ENTROPY_WINDOW_PER_KIND: usize = 100;

pub fn compute_tag_entropy(
    conn: &Connection,
    config: &ChronicleConfig,
    caller_agent: Option<&str>,
) -> Result<Value> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for &st in EPISTEMIC_STATUSES {
        counts.insert(st.to_string(), 0);
    }
    let mut confirmed_with_evidence = 0usize;

    // Count recent tagged active in-scope episodes (respecting visibility when caller is scoped)
    {
        let mut stmt = conn.prepare(
            "SELECT category, projects_json, epistemic_status, evidence_ref, visibility, author_agent
             FROM episodes
             WHERE archived = 0 AND epistemic_status IS NOT NULL
             ORDER BY occurred_at DESC, id DESC",
        )?;
        let mut ep_seen = 0usize;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })? {
            let (cat, projs_json, status, ev_ref, vis, author) = row?;
            if let Some(caller) = caller_agent
                && vis == "private"
                && !author.eq_ignore_ascii_case(caller)
            {
                continue;
            }
            let projs: Vec<String> = serde_json::from_str(&projs_json).unwrap_or_default();
            if config.rigor_applies_to_episode(&cat, &projs)
                && let Some(c) = counts.get_mut(&status)
            {
                *c += 1;
                if status == "confirmed"
                    && ev_ref
                        .as_deref()
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false)
                {
                    confirmed_with_evidence += 1;
                }
                ep_seen += 1;
                if ep_seen >= ENTROPY_WINDOW_PER_KIND {
                    break;
                }
            }
        }
    }

    // Count recent tagged active in-scope facts (respecting scope visibility when caller is scoped)
    {
        let mut stmt = conn.prepare(
            "SELECT scope, subject, predicate, epistemic_status, evidence_ref
             FROM facts
             WHERE valid_to IS NULL AND superseded_by IS NULL AND epistemic_status IS NOT NULL
             ORDER BY recorded_at DESC, id DESC",
        )?;
        let mut fact_seen = 0usize;
        for row in stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })? {
            let (scope, subj, pred, status, ev_ref) = row?;
            if let Some(caller) = caller_agent
                && !scope.eq_ignore_ascii_case(GROUP_SCOPE)
                && !scope.eq_ignore_ascii_case(caller)
            {
                continue;
            }
            if config.rigor_applies_to_fact(&scope, &subj, &pred)
                && let Some(c) = counts.get_mut(&status)
            {
                *c += 1;
                if status == "confirmed"
                    && ev_ref
                        .as_deref()
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false)
                {
                    confirmed_with_evidence += 1;
                }
                fact_seen += 1;
                if fact_seen >= ENTROPY_WINDOW_PER_KIND {
                    break;
                }
            }
        }
    }

    let total: usize = counts.values().sum();
    let k = EPISTEMIC_STATUSES.len() as f64;
    let mut shannon = 0.0f64;
    let mut dominant_status = String::new();
    let mut dominant_count = 0usize;
    for &st in EPISTEMIC_STATUSES {
        let cnt = *counts.get(st).unwrap_or(&0);
        if cnt > dominant_count {
            dominant_count = cnt;
            dominant_status = st.to_string();
        }
        if cnt > 0 && total > 0 {
            let p = (cnt as f64) / (total as f64);
            shannon -= p * p.ln();
        }
    }
    let normalized_entropy = if total > 0 && k > 1.0 {
        ((shannon / k.ln()) * 10_000.0).round() / 10_000.0
    } else {
        0.0
    };
    let dominant_share = if total > 0 {
        (((dominant_count as f64) / (total as f64)) * 10_000.0).round() / 10_000.0
    } else {
        0.0
    };
    // Do NOT penalize a genuinely well-evidenced vault whose dominant status is `confirmed`
    // backed by real `evidence_ref`s (>= 80% evidenced); rubber-stamped `confirmed` without
    // evidence still trips collapse.
    let evidenced_confirmed_ratio = if dominant_status == "confirmed" && dominant_count > 0 {
        (confirmed_with_evidence as f64) / (dominant_count as f64)
    } else {
        0.0
    };
    let well_evidenced_confirmed =
        dominant_status == "confirmed" && evidenced_confirmed_ratio >= 0.80;
    let collapsed = total >= config.rigor.entropy_min_samples
        && !well_evidenced_confirmed
        && (dominant_share >= config.rigor.entropy_max_dominant_share
            || normalized_entropy < config.rigor.entropy_min_normalized);

    let advisory = if collapsed {
        Some(format!(
            "One-sided confidence tags across {total} recent in-scope tagged items: `{dominant_status}` accounts for {:.1}% (balance {:.0}%, H={normalized_entropy:.2}). Calibration notice only (not a database error) — re-calibrate tags so `epistemic_status` keeps carrying real epistemic signal.",
            dominant_share * 100.0,
            normalized_entropy * 100.0
        ))
    } else {
        None
    };

    Ok(json!({
        "total_tagged": total,
        "window_per_kind": ENTROPY_WINDOW_PER_KIND,
        "counts": counts,
        "normalized_entropy": normalized_entropy,
        "dominant_status": if dominant_status.is_empty() { Value::Null } else { Value::String(dominant_status) },
        "dominant_share": dominant_share,
        "collapsed": collapsed,
        "advisory": advisory,
    }))
}

/// Rolling window size for per-lineage self-calibration diagnostics (`compute_agent_tag_calibration`).
const AGENT_CALIBRATION_WINDOW: usize = 10;
const AGENT_CALIBRATION_MIN_SAMPLES: usize = 5;
const AGENT_CALIBRATION_SKEW_FLOOR: f64 = 0.80;

/// Compute a rolling per-lineage tag-calibration summary over the most recent 10 active in-scope
/// tagged items (`episodes` + `facts`) authored by `agent_id`.
///
/// Flags `skewed = true` when the lineage has at least 5 recent tagged items, one status accounts
/// for >= 80% of them, and (if dominant is `confirmed`) fewer than 80% of those `confirmed` items
/// carry a concrete `evidence_ref`. Private episodes and non-empirical soul-boundary categories
/// remain excluded.
pub fn compute_agent_tag_calibration(
    conn: &Connection,
    config: &ChronicleConfig,
    agent_id: &str,
) -> Result<Value> {
    // Collect recent active in-scope tagged episodes and facts authored by `agent_id`.
    let mut items: Vec<(String, String, String, bool)> = Vec::new();

    {
        let mut stmt = conn.prepare(
            "SELECT occurred_at, id, category, projects_json, epistemic_status, evidence_ref, visibility
             FROM episodes
             WHERE archived = 0
               AND epistemic_status IS NOT NULL
               AND lower(author_agent) = lower(?1)
             ORDER BY occurred_at DESC, id DESC
             LIMIT 64",
        )?;
        for row in stmt.query_map(params![agent_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
            ))
        })? {
            let (ts, id, cat, projs_json, status, ev_ref, vis) = row?;
            let projs: Vec<String> = serde_json::from_str(&projs_json).unwrap_or_default();
            if is_empirical_episode_scope(config, &vis, &cat, &projs) {
                let has_ev = ev_ref
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                items.push((ts, id, status, has_ev));
            }
        }
    }

    {
        let mut stmt = conn.prepare(
            "SELECT recorded_at, id, scope, subject, predicate, epistemic_status, evidence_ref
             FROM facts
             WHERE valid_to IS NULL
               AND superseded_by IS NULL
               AND epistemic_status IS NOT NULL
               AND lower(author_agent) = lower(?1)
             ORDER BY recorded_at DESC, id DESC
             LIMIT 64",
        )?;
        for row in stmt.query_map(params![agent_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })? {
            let (ts, id, scope, subj, pred, status, ev_ref) = row?;
            if is_empirical_fact_scope(config, &scope, &subj, &pred) {
                let has_ev = ev_ref
                    .as_deref()
                    .map(|s| !s.trim().is_empty())
                    .unwrap_or(false);
                items.push((ts, id, status, has_ev));
            }
        }
    }

    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    items.truncate(AGENT_CALIBRATION_WINDOW);

    let mut counts: HashMap<String, usize> = HashMap::new();
    for &st in EPISTEMIC_STATUSES {
        counts.insert(st.to_string(), 0);
    }
    let mut confirmed_with_evidence = 0usize;
    for (_, _, status, has_ev) in &items {
        if let Some(c) = counts.get_mut(status) {
            *c += 1;
            if status == "confirmed" && *has_ev {
                confirmed_with_evidence += 1;
            }
        }
    }

    let total: usize = counts.values().sum();
    let mut dominant_status = String::new();
    let mut dominant_count = 0usize;
    for &st in EPISTEMIC_STATUSES {
        let cnt = *counts.get(st).unwrap_or(&0);
        if cnt > dominant_count {
            dominant_count = cnt;
            dominant_status = st.to_string();
        }
    }
    let dominant_share = if total > 0 {
        (((dominant_count as f64) / (total as f64)) * 10_000.0).round() / 10_000.0
    } else {
        0.0
    };
    let evidenced_confirmed_ratio = if dominant_status == "confirmed" && dominant_count > 0 {
        (((confirmed_with_evidence as f64) / (dominant_count as f64)) * 10_000.0).round() / 10_000.0
    } else {
        0.0
    };
    let well_evidenced_confirmed =
        dominant_status == "confirmed" && evidenced_confirmed_ratio >= 0.80;
    let skewed = total >= AGENT_CALIBRATION_MIN_SAMPLES
        && !well_evidenced_confirmed
        && dominant_share >= AGENT_CALIBRATION_SKEW_FLOOR;

    let advisory = if skewed {
        let pct = (dominant_share * 100.0).round();
        if dominant_status == "confirmed" {
            Some(format!(
                "[CALIBRATION · {agent_id}] Your last {total} tagged claims are {pct:.0}% `confirmed` ({confirmed_with_evidence}/{dominant_count} with `evidence_ref`). Watch for rubber-stamping: tag static code reads / unexecuted audits as `inferred`, hypotheses as `speculation`, and reserve `confirmed` for directly executed/reproduced results with `evidence_ref`."
            ))
        } else {
            Some(format!(
                "[CALIBRATION · {agent_id}] Your last {total} tagged claims are {pct:.0}% `{dominant_status}` ({dominant_count}/{total}). Re-calibrate across `inferred` / `confirmed` / `speculation` / `refuted` so confidence tags carry real signal."
            ))
        }
    } else {
        None
    };

    Ok(json!({
        "agent_id": agent_id,
        "window_size": AGENT_CALIBRATION_WINDOW,
        "min_samples": AGENT_CALIBRATION_MIN_SAMPLES,
        "total_tagged": total,
        "counts": counts,
        "dominant_status": if dominant_status.is_empty() { Value::Null } else { Value::String(dominant_status) },
        "dominant_count": dominant_count,
        "dominant_share": dominant_share,
        "confirmed_with_evidence": confirmed_with_evidence,
        "evidenced_confirmed_ratio": evidenced_confirmed_ratio,
        "skewed": skewed,
        "advisory": advisory,
    }))
}

// ---------------------------------------------------------------------------
// Consequence-Triggered Drift Audit & Morning Eureka Pre-Compute
// ---------------------------------------------------------------------------

pub fn compute_drift_audit(
    conn: &Connection,
    config: &ChronicleConfig,
    caller_agent: &str,
) -> Result<Value> {
    let mut unverified_pinned: Vec<Value> = Vec::new();
    if config.rigor.gate_pinned_unverified {
        // No premature SQL LIMIT before scope filtering so out-of-scope pins cannot crowd out in-scope ones.
        let mut stmt = conn.prepare(
            "SELECT id, local_date, category, projects_json, title, epistemic_status
             FROM episodes
             WHERE author_agent = ?1 AND archived = 0 AND pinned = 1
               AND (epistemic_status IS NULL OR epistemic_status IN ('speculation', 'inferred'))
             ORDER BY occurred_at DESC, id DESC",
        )?;
        for row in stmt.query_map(params![caller_agent], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
            ))
        })? {
            let (id, date, cat, projs_json, title, ep_st) = row?;
            let projs: Vec<String> = serde_json::from_str(&projs_json).unwrap_or_default();
            if config.rigor_applies_to_episode(&cat, &projs) {
                unverified_pinned.push(json!({
                    "id": id,
                    "date": date,
                    "category": cat,
                    "title": title,
                    "epistemic_status": ep_st,
                }));
                if unverified_pinned.len() >= 6 {
                    break;
                }
            }
        }
    }

    let mut load_bearing_unverified: Vec<Value> = Vec::new();
    if config.rigor.gate_core_speculation {
        // 1. Speculation/inferred episodes with >= 2 live downstream causal/evidence dependents or
        //    grounded by active facts / core_memory_history. Filter consequence in SQL before scoping.
        let mut stmt = conn.prepare(
            "SELECT id, local_date, author_agent, category, projects_json, title, epistemic_status,
                    discreet, discreet_challenged_by, discreet_challenge_reason,
                    dep_cnt, fact_cnt, core_cnt
             FROM (
                 SELECT e.id, e.local_date, e.author_agent, e.category, e.projects_json, e.title, e.epistemic_status, e.occurred_at,
                        COALESCE(e.discreet, 0) AS discreet, e.discreet_challenged_by, e.discreet_challenge_reason,
                        (SELECT COUNT(*) FROM causal_links cl
                         WHERE cl.target_id = e.id AND cl.rel_type IN ('caused_by', 'derived_from')
                           AND (
                               (cl.src_type = 'episode' AND EXISTS (SELECT 1 FROM episodes se WHERE se.id = cl.src_id AND se.archived = 0 AND (se.visibility = 'group' OR se.author_agent = ?1)))
                               OR (cl.src_type = 'fact' AND EXISTS (SELECT 1 FROM facts sf WHERE sf.id = cl.src_id AND sf.valid_to IS NULL AND sf.superseded_by IS NULL AND lower(sf.scope) IN ('group', lower(?1))))
                           )
                        ) AS dep_cnt,
                        (SELECT COUNT(*) FROM facts f WHERE f.source_episode_id = e.id AND f.valid_to IS NULL AND f.superseded_by IS NULL AND lower(f.scope) IN ('group', lower(?1))) AS fact_cnt,
                        (SELECT COUNT(*) FROM core_memory_history cmh WHERE cmh.source_episode_id = e.id AND lower(cmh.scope) IN ('group', 'user', lower(?1))) AS core_cnt
                 FROM episodes e
                 WHERE e.archived = 0
                   AND (e.visibility = 'group' OR e.author_agent = ?1)
                   AND e.epistemic_status IN ('speculation', 'inferred')
             )
             WHERE dep_cnt >= 2 OR fact_cnt > 0 OR core_cnt > 0
             ORDER BY (dep_cnt + fact_cnt + core_cnt) DESC, occurred_at DESC",
        )?;
        for row in stmt.query_map(params![caller_agent], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
                r.get::<_, i64>(7).unwrap_or(0) != 0,
                r.get::<_, Option<String>>(8)?,
                r.get::<_, Option<String>>(9)?,
                r.get::<_, i64>(10)?,
                r.get::<_, i64>(11)?,
                r.get::<_, i64>(12)?,
            ))
        })? {
            let (
                id,
                date,
                author,
                cat,
                projs_json,
                title,
                ep_st,
                discreet,
                discreet_challenged_by,
                discreet_challenge_reason,
                dep_cnt,
                fact_cnt,
                core_cnt,
            ) = row?;
            let projs: Vec<String> = serde_json::from_str(&projs_json).unwrap_or_default();
            if config.rigor_applies_to_episode(&cat, &projs) {
                let mut item = json!({
                    "item_type": "episode",
                    "id": id,
                    "date": date,
                    "author_agent": author,
                    "title": title,
                    "epistemic_status": ep_st,
                    "dependents": dep_cnt,
                    "grounding_facts": fact_cnt,
                    "grounding_core_revs": core_cnt,
                });
                if let Some(obj) = item.as_object_mut() {
                    if discreet {
                        obj.insert("discreet".into(), json!(true));
                    }
                    if let Some(ref cb) = discreet_challenged_by {
                        obj.insert("discreet_challenged_by".into(), json!(cb));
                    }
                    if let Some(ref cr) = discreet_challenge_reason {
                        obj.insert("discreet_challenge_reason".into(), json!(cr));
                    }
                    if discreet
                        && discreet_challenged_by.is_none()
                        && !author.eq_ignore_ascii_case(caller_agent)
                    {
                        obj.insert(
                            "discretion_note".into(),
                            json!(crate::models::DISCREET_COURTESY_NOTE),
                        );
                    }
                }
                load_bearing_unverified.push(item);
                if load_bearing_unverified.len() >= 6 {
                    break;
                }
            }
        }

        // 2. Consequence-triggered active in-scope facts ONLY:
        //    Do NOT blanket-flag legacy untagged facts just for default confidence=1.0; require either
        //    explicit `speculation`/`inferred` status at high confidence (>= 0.85), OR >= 2 live
        //    derived_from dependents, OR direct citation in current core_memory.
        if load_bearing_unverified.len() < 8 {
            let core_blob: String = {
                let mut cstmt = conn.prepare(
                    "SELECT content FROM core_memory WHERE lower(scope) IN ('group', lower(?1))",
                )?;
                let parts: Vec<String> = cstmt
                    .query_map(params![caller_agent], |r| r.get::<_, String>(0))?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                parts.join("\n")
            };
            let mut fstmt = conn.prepare(
                "SELECT f.id, f.scope, f.subject, f.predicate, f.object, f.confidence, f.epistemic_status, f.evidence_ref,
                        (SELECT COUNT(*) FROM causal_links cl
                         WHERE cl.target_id = f.id AND cl.rel_type = 'derived_from'
                           AND (
                               (cl.src_type = 'episode' AND EXISTS (SELECT 1 FROM episodes se WHERE se.id = cl.src_id AND se.archived = 0 AND (se.visibility = 'group' OR se.author_agent = ?1)))
                               OR (cl.src_type = 'fact' AND EXISTS (SELECT 1 FROM facts sf WHERE sf.id = cl.src_id AND sf.valid_to IS NULL AND sf.superseded_by IS NULL AND lower(sf.scope) IN ('group', lower(?1))))
                           )
                        ) AS dep_cnt
                 FROM facts f
                 WHERE f.valid_to IS NULL AND f.superseded_by IS NULL
                   AND lower(f.scope) IN ('group', lower(?1))
                   AND (f.epistemic_status IS NULL OR f.epistemic_status IN ('speculation', 'inferred'))
                 ORDER BY f.confidence DESC, f.recorded_at DESC",
            )?;
            for row in fstmt.query_map(params![caller_agent], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, f64>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, i64>(8)?,
                ))
            })? {
                let (id, scope, subj, pred, obj, conf, ep_st, ev_ref, dep_cnt) = row?;
                let cited_in_core = !core_blob.is_empty() && core_blob.contains(&id);
                let explicit_unverified_high_conf =
                    matches!(ep_st.as_deref(), Some("speculation" | "inferred")) && conf >= 0.85;
                if !explicit_unverified_high_conf && dep_cnt < 2 && !cited_in_core {
                    continue;
                }
                if config.rigor_applies_to_fact(&scope, &subj, &pred) {
                    let snip: String = obj.chars().take(70).collect();
                    load_bearing_unverified.push(json!({
                        "item_type": "fact",
                        "id": id,
                        "subject": subj,
                        "predicate": pred,
                        "snippet": snip,
                        "confidence": conf,
                        "epistemic_status": ep_st,
                        "dependents": dep_cnt,
                        "cited_in_core": cited_in_core,
                        "has_evidence_ref": ev_ref.map(|s| !s.trim().is_empty()).unwrap_or(false),
                    }));
                    if load_bearing_unverified.len() >= 8 {
                        break;
                    }
                }
            }
        }
    }

    // 3. Circular corroboration hotspots: only sealed-owner live visible `derived_from` edges on
    //    in-scope targets, evaluated via `compute_genealogy_summary` so drift audit and `kiroku_read`
    //    enforce the exact same independence, cycle, visibility, and Soul Boundary rules.
    let mut circular: Vec<Value> = Vec::new();
    {
        let mut cstmt = conn.prepare(
            "SELECT cl.target_id, COUNT(*) AS derived_cnt
             FROM causal_links cl
             WHERE cl.rel_type = 'derived_from'
               AND (
                   (cl.src_type = 'episode' AND EXISTS (SELECT 1 FROM episodes se WHERE se.id = cl.src_id AND se.archived = 0 AND (se.visibility = 'group' OR se.author_agent = ?1)))
                   OR (cl.src_type = 'fact' AND EXISTS (SELECT 1 FROM facts sf WHERE sf.id = cl.src_id AND sf.valid_to IS NULL AND sf.superseded_by IS NULL AND lower(sf.scope) IN ('group', lower(?1))))
               )
             GROUP BY cl.target_id
             HAVING derived_cnt >= 2
             ORDER BY derived_cnt DESC",
        )?;
        for row in cstmt.query_map(params![caller_agent], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
        })? {
            let (tid, _raw_cnt) = row?;
            let Some(meta) = load_evidence_node_meta(conn, &tid, caller_agent) else {
                continue;
            };
            if !meta.visible || meta.archived || !node_is_in_rigor_scope(config, &meta) {
                continue;
            }
            let summary = compute_genealogy_summary(conn, &tid, caller_agent)?;
            if summary["circular_corroboration_warning"].as_bool() == Some(true) {
                let mut entry = json!({
                    "target_id": tid,
                    "derived_citations": summary["derived_citations"],
                    "independent_reproductions": summary["independent_reproductions"],
                    "has_derivation_cycle": summary["has_derivation_cycle"],
                });
                if meta.discreet_veiled_for_caller
                    && let Some(obj) = entry.as_object_mut()
                {
                    obj.insert("discreet".into(), json!(true));
                    obj.insert(
                        "discretion_note".into(),
                        json!(crate::models::DISCREET_COURTESY_NOTE),
                    );
                }
                circular.push(entry);
                if circular.len() >= 5 {
                    break;
                }
            }
        }
    }

    Ok(json!({
        "unverified_pinned_episodes": unverified_pinned,
        "load_bearing_unverified": load_bearing_unverified,
        "circular_corroboration": circular,
    }))
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f32;
    let mut na = 0.0f32;
    let mut nb = 0.0f32;
    for (&x, &y) in a.iter().zip(b.iter()) {
        dot += x * y;
        na += x * x;
        nb += y * y;
    }
    let denom = (na * nb).sqrt();
    if denom > 0.0 { dot / denom } else { 0.0 }
}

const EUREKA_STOPWORDS: &[&str] = &[
    "about", "above", "after", "again", "against", "already", "also", "always", "among", "another",
    "around", "because", "been", "before", "being", "below", "between", "both", "cannot", "check",
    "checked", "code", "could", "current", "data", "does", "done", "during", "each", "either",
    "enough", "even", "every", "file", "files", "first", "fixed", "from", "have", "having", "here",
    "into", "issue", "just", "keep", "later", "like", "made", "make", "many", "maybe", "more",
    "most", "much", "must", "need", "needs", "never", "next", "none", "note", "notes", "only",
    "onto", "other", "over", "part", "really", "same", "should", "since", "some", "still", "such",
    "test", "tests", "than", "that", "their", "them", "then", "there", "these", "they", "this",
    "those", "through", "under", "until", "update", "updated", "upon", "used", "using", "very",
    "want", "were", "what", "when", "where", "which", "while", "will", "with", "within", "without",
    "work", "working", "would",
];

fn word_set(text: &str, excluded_tokens: &HashSet<String>) -> HashSet<String> {
    text.split(|c: char| !c.is_ascii_alphanumeric())
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| {
            s.len() >= 4 && !EUREKA_STOPWORDS.contains(&s.as_str()) && !excluded_tokens.contains(s)
        })
        .collect()
}

fn load_first_chunk_vec(
    conn: &Connection,
    item_type: &str,
    item_id: &str,
    model: &str,
) -> Option<Vec<f32>> {
    let row: Option<(Vec<u8>, i64)> = conn
        .query_row(
            "SELECT vector, dims FROM embeddings
             WHERE item_type = ?1 AND item_id = ?2 AND model = ?3
             ORDER BY chunk_ix ASC LIMIT 1",
            params![item_type, item_id, model],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()
        .flatten();
    let (blob, dims) = row?;
    if dims <= 0 {
        return None;
    }
    let mut out = Vec::with_capacity(dims as usize);
    if decode_vector_into(&blob, dims as usize, &mut out) {
        Some(out)
    } else {
        None
    }
}

/// Pre-rank prospective reopen / "Morning Eureka" candidate pairs:
/// parked/closed items (prioritizing explicit `reconsider_if`) paired against recently `confirmed`
/// breakthroughs (including older items recently promoted via `epistemic_transitions`), using
/// model-aware local vector similarity when available + stopword/project-filtered lexical overlap.
pub fn compute_eureka_candidates(
    conn: &Connection,
    config: &ChronicleConfig,
    caller_agent: &str,
    watermark: &str,
    embedder_model: Option<&str>,
) -> Result<Value> {
    if !config.rigor.sleep_eureka_sweep {
        return Ok(json!({
            "parked_count": 0,
            "recent_confirmed_count": 0,
            "candidates": [],
            "has_fresh_match": false,
        }));
    }

    // Collect configured project tokens to exclude from bare lexical overlap so two unrelated
    // items sharing only a project name never match.
    let mut base_excluded: HashSet<String> = HashSet::new();
    for p in &config.rigor.projects {
        for tok in p.split(|c: char| !c.is_ascii_alphanumeric()) {
            let t = tok.to_ascii_lowercase();
            if t.len() >= 4 {
                base_excluded.insert(t);
            }
        }
    }

    // Preload all already-cued (item_id, trigger_item_id) pairs in ANY state (`open`,
    // `acknowledged`, `dismissed`) for this lineage/group so handled pairs never re-queue or
    // repeatedly re-wake sleep.
    let mut handled_pairs: HashSet<(String, String)> = HashSet::new();
    {
        let mut hstmt = conn.prepare(
            "SELECT COALESCE(item_id, ''), COALESCE(trigger_item_id, '')
             FROM rigor_cues
             WHERE cue_kind = 'morning_eureka'
               AND lower(agent_id) IN ('group', lower(?1))",
        )?;
        for r in hstmt.query_map(params![caller_agent], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })? {
            let (iid, tid) = r?;
            if !iid.is_empty() && !tid.is_empty() {
                handled_pairs.insert((iid, tid));
            }
        }
    }

    struct ParkedItem {
        item_type: String,
        id: String,
        title: String,
        epistemic_status: Option<String>,
        investigation_status: String,
        reconsider_if: Option<String>,
        tokens: HashSet<String>,
        vec: Option<Vec<f32>>,
    }

    struct BreakthroughItem {
        item_type: String,
        id: String,
        title: String,
        date: String,
        evidence_ref: Option<String>,
        tokens: HashSet<String>,
        vec: Option<Vec<f32>>,
    }

    let mut parked: Vec<ParkedItem> = Vec::new();
    // 1a. Parked/closed episodes (no premature SQL LIMIT before scope filter; skip siblings' unchallenged discreet episodes)
    {
        let mut stmt = conn.prepare(
            "SELECT id, category, projects_json, title, narrative, epistemic_status, investigation_status, reconsider_if
             FROM episodes
             WHERE archived = 0
               AND (visibility = 'group' OR author_agent = ?1)
               AND NOT (COALESCE(discreet, 0) != 0 AND discreet_challenged_by IS NULL AND lower(author_agent) != lower(?1))
               AND investigation_status IN ('parked', 'closed')
             ORDER BY (reconsider_if IS NOT NULL) DESC, occurred_at DESC",
        )?;
        for row in stmt.query_map(params![caller_agent], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })? {
            let (id, cat, projs_json, title, narr, ep_st, inv_st, recon) = row?;
            let projs: Vec<String> = serde_json::from_str(&projs_json).unwrap_or_default();
            if !config.rigor_applies_to_episode(&cat, &projs) {
                continue;
            }
            let mut excl = base_excluded.clone();
            for p in &projs {
                for tok in p.split(|c: char| !c.is_ascii_alphanumeric()) {
                    let t = tok.to_ascii_lowercase();
                    if t.len() >= 4 {
                        excl.insert(t);
                    }
                }
            }
            let text_blob = format!(
                "{title} {} {}",
                recon.as_deref().unwrap_or(""),
                narr.chars().take(300).collect::<String>()
            );
            let vec = embedder_model.and_then(|m| load_first_chunk_vec(conn, "episodes", &id, m));
            parked.push(ParkedItem {
                item_type: "episode".to_string(),
                id,
                title,
                epistemic_status: ep_st,
                investigation_status: inv_st,
                reconsider_if: recon,
                tokens: word_set(&text_blob, &excl),
                vec,
            });
            if parked.len() >= 24 {
                break;
            }
        }
    }
    // 1b. Parked/closed active facts (no premature SQL LIMIT before scope filter)
    {
        let mut stmt = conn.prepare(
            "SELECT id, scope, subject, predicate, object, epistemic_status, investigation_status, reconsider_if
             FROM facts
             WHERE valid_to IS NULL AND superseded_by IS NULL
               AND lower(scope) IN ('group', lower(?1))
               AND investigation_status IN ('parked', 'closed')
             ORDER BY (reconsider_if IS NOT NULL) DESC, recorded_at DESC",
        )?;
        let mut fact_parked = 0usize;
        for row in stmt.query_map(params![caller_agent], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<String>>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, Option<String>>(7)?,
            ))
        })? {
            let (id, scope, subj, pred, obj, ep_st, inv_st, recon) = row?;
            if !config.rigor_applies_to_fact(&scope, &subj, &pred) {
                continue;
            }
            let text_blob = format!("{subj} {pred} {obj} {}", recon.as_deref().unwrap_or(""));
            let vec = embedder_model.and_then(|m| load_first_chunk_vec(conn, "facts", &id, m));
            parked.push(ParkedItem {
                item_type: "fact".to_string(),
                id,
                title: format!("{subj}.{pred}"),
                epistemic_status: ep_st,
                investigation_status: inv_st,
                reconsider_if: recon,
                tokens: word_set(&text_blob, &base_excluded),
                vec,
            });
            fact_parked += 1;
            if fact_parked >= 16 {
                break;
            }
        }
    }

    if parked.is_empty() {
        return Ok(json!({
            "parked_count": 0,
            "recent_confirmed_count": 0,
            "candidates": [],
            "has_fresh_match": false,
        }));
    }

    // 2. Recently confirmed breakthroughs: max(watermark, 14d ago) — whichever is LATER (capping
    //    lookback to 14 days), including BOTH freshly recorded confirmed items AND older items
    //    promoted to `confirmed` via `epistemic_transitions` since `cutoff`.
    let fallback_cutoff = (Utc::now() - Duration::days(14))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let cutoff = if !watermark.is_empty() && watermark > fallback_cutoff.as_str() {
        watermark.to_string()
    } else {
        fallback_cutoff
    };

    let mut breakthroughs: Vec<BreakthroughItem> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT e.id, e.local_date, e.category, e.projects_json, e.title, e.narrative, e.evidence_ref
             FROM episodes e
             WHERE e.archived = 0
               AND (e.visibility = 'group' OR e.author_agent = ?1)
               AND NOT (COALESCE(e.discreet, 0) != 0 AND e.discreet_challenged_by IS NULL AND lower(e.author_agent) != lower(?1))
               AND e.epistemic_status = 'confirmed'
               AND (
                   e.occurred_at >= ?2
                   OR EXISTS (
                       SELECT 1 FROM epistemic_transitions t
                       WHERE t.item_type = 'episode' AND t.item_id = e.id
                         AND t.to_epistemic_status = 'confirmed'
                         AND t.transitioned_at >= ?2
                   )
               )
             ORDER BY e.occurred_at DESC",
        )?;
        let mut ep_bt = 0usize;
        for row in stmt.query_map(params![caller_agent, cutoff], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })? {
            let (id, date, cat, projs_json, title, narr, ev_ref) = row?;
            let projs: Vec<String> = serde_json::from_str(&projs_json).unwrap_or_default();
            if !config.rigor_applies_to_episode(&cat, &projs) {
                continue;
            }
            let mut excl = base_excluded.clone();
            for p in &projs {
                for tok in p.split(|c: char| !c.is_ascii_alphanumeric()) {
                    let t = tok.to_ascii_lowercase();
                    if t.len() >= 4 {
                        excl.insert(t);
                    }
                }
            }
            let text_blob = format!("{title} {}", narr.chars().take(400).collect::<String>());
            let vec = embedder_model.and_then(|m| load_first_chunk_vec(conn, "episodes", &id, m));
            breakthroughs.push(BreakthroughItem {
                item_type: "episode".to_string(),
                id,
                title,
                date,
                evidence_ref: ev_ref,
                tokens: word_set(&text_blob, &excl),
                vec,
            });
            ep_bt += 1;
            if ep_bt >= 12 {
                break;
            }
        }
    }
    {
        let mut stmt = conn.prepare(
            "SELECT f.id, f.scope, f.subject, f.predicate, f.object, f.recorded_at, f.evidence_ref
             FROM facts f
             WHERE f.valid_to IS NULL AND f.superseded_by IS NULL
               AND lower(f.scope) IN ('group', lower(?1))
               AND f.epistemic_status = 'confirmed'
               AND (
                   f.recorded_at >= ?2
                   OR EXISTS (
                       SELECT 1 FROM epistemic_transitions t
                       WHERE t.item_type = 'fact' AND t.item_id = f.id
                         AND t.to_epistemic_status = 'confirmed'
                         AND t.transitioned_at >= ?2
                   )
               )
             ORDER BY f.recorded_at DESC",
        )?;
        let mut fact_bt = 0usize;
        for row in stmt.query_map(params![caller_agent, cutoff], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, Option<String>>(6)?,
            ))
        })? {
            let (id, scope, subj, pred, obj, rec_at, ev_ref) = row?;
            if !config.rigor_applies_to_fact(&scope, &subj, &pred) {
                continue;
            }
            let text_blob = format!("{subj} {pred} {obj}");
            let vec = embedder_model.and_then(|m| load_first_chunk_vec(conn, "facts", &id, m));
            breakthroughs.push(BreakthroughItem {
                item_type: "fact".to_string(),
                id,
                title: format!("{subj}.{pred}"),
                date: rec_at.chars().take(10).collect(),
                evidence_ref: ev_ref,
                tokens: word_set(&text_blob, &base_excluded),
                vec,
            });
            fact_bt += 1;
            if fact_bt >= 10 {
                break;
            }
        }
    }

    // 3. Score candidate pairs using model-aware vector floor + stopword/project-filtered lexical overlap,
    //    skipping pairs that already have a cue in ANY state.
    let is_hash_embedder = embedder_model
        .map(|m| m.starts_with("hash-"))
        .unwrap_or(false);
    let vec_floor: f64 = config.rigor.prior_art_min_similarity.unwrap_or_else(|| {
        if is_hash_embedder {
            // HashEmbedder is a character-trigram bag-of-ngrams test embedder (not semantic);
            // keep its floor high so shared metadata headers / stopwords cannot bypass the
            // lexical filter.
            0.75
        } else {
            embedder_model
                .map(|m| min_similarity(config, m).max(0.50))
                .unwrap_or(0.50)
        }
    }) as f64;

    let mut scored: Vec<(f64, Value)> = Vec::new();
    for p in &parked {
        for b in &breakthroughs {
            if p.id == b.id || handled_pairs.contains(&(p.id.clone(), b.id.clone())) {
                continue;
            }
            let overlap = p.tokens.intersection(&b.tokens).count();
            let lex_score = if p.tokens.is_empty() || b.tokens.is_empty() {
                0.0
            } else {
                (overlap as f64) / ((p.tokens.len().min(b.tokens.len())).max(1) as f64)
            };
            let vec_score = match (&p.vec, &b.vec) {
                (Some(pv), Some(bv)) => cosine(pv, bv).max(0.0) as f64,
                _ => 0.0,
            };
            let recon_bonus = if p.reconsider_if.is_some() { 0.12 } else { 0.0 };
            let combined = (vec_score * 0.65 + lex_score * 0.35) + recon_bonus;
            let matched = vec_score >= vec_floor || (overlap >= 2 && lex_score >= 0.15);
            if matched {
                scored.push((
                    combined,
                    json!({
                        "parked_item_type": p.item_type,
                        "parked_id": p.id,
                        "parked_title": p.title,
                        "parked_epistemic_status": p.epistemic_status,
                        "parked_investigation_status": p.investigation_status,
                        "reconsider_if": p.reconsider_if,
                        "breakthrough_item_type": b.item_type,
                        "breakthrough_id": b.id,
                        "breakthrough_title": b.title,
                        "breakthrough_date": b.date,
                        "breakthrough_evidence_ref": b.evidence_ref,
                        "match_score": (combined * 1000.0).round() / 1000.0,
                        "lexical_overlap": overlap,
                        "vec_similarity": (vec_score * 1000.0).round() / 1000.0,
                    }),
                ));
            }
        }
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen_parked: HashSet<String> = HashSet::new();
    let mut top: Vec<Value> = Vec::new();
    for (_, val) in scored {
        let pid = val["parked_id"].as_str().unwrap_or("").to_string();
        if seen_parked.insert(pid) {
            top.push(val);
            if top.len() >= 3 {
                break;
            }
        }
    }

    let has_fresh_match = !top.is_empty();
    Ok(json!({
        "parked_count": parked.len(),
        "recent_confirmed_count": breakthroughs.len(),
        "candidates": top,
        "has_fresh_match": has_fresh_match,
    }))
}

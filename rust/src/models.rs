//! Typed domain models matching the Kiroku SQLite & JSON schema 1:1.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::config::GROUP_SCOPE;

pub const EPISODE_CATEGORIES: &[&str] = &[
    "self_model",
    "relational",
    "engineering",
    "research",
    "creative",
    "group_event",
];

pub const EPISTEMIC_STATUSES: &[&str] = &["confirmed", "inferred", "speculation", "refuted"];
pub const INVESTIGATION_STATUSES: &[&str] = &["active", "parked", "closed", "reopened"];
pub const EVIDENCE_BASES: &[&str] = &["observed_directly", "derived", "reproduced"];
pub const EVIDENCE_REL_TYPES: &[&str] = &[
    "derived_from",
    "independently_reproduced",
    "contradicts",
    "supersedes",
];

pub const RAW_THREAD_KINDS: &[&str] = &["direct", "delegated", "subagent"];

pub const DISCREET_COURTESY_NOTE: &str = "Author later wished this had been recorded private — please treat with discretion and avoid bringing it up or rubbing it in unless genuinely relevant.";

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct EvidenceLink {
    pub rel: String,
    pub target_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EpistemicTransition {
    pub id: i64,
    pub item_type: String,
    pub item_id: String,
    pub actor_agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_epistemic_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_epistemic_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_investigation_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_investigation_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rival_refutation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconsider_if: Option<String>,
    pub reason: String,
    pub transitioned_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RigorCue {
    pub id: String,
    pub agent_id: String,
    #[serde(default)]
    pub created_by: String,
    pub cue_kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger_item_id: Option<String>,
    pub summary: String,
    pub status: String,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_by: Option<String>,
    pub resolution_note: String,
}

pub fn perspective_for(author_agent: &str, caller_agent: &str) -> &'static str {
    if author_agent == GROUP_SCOPE {
        "group"
    } else if author_agent == caller_agent {
        "self"
    } else {
        "other"
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentProfile {
    pub agent_id: String,
    pub display_name: String,
    pub model_family: String,
    pub harness: String,
    pub voice_summary: String,
    pub created_at: String,
    pub updated_at: String,
}

/// Canonical validator/normalizer for episode `dream_kind` structural provenance.
/// Accepts ONLY exact `"dream"` (Pass 1 sleep consolidation) or `"dream_lab"` (Pass 2 dream-time /
/// dream lab), trimmed ASCII case-insensitively; everything else resolves to `None`.
pub fn normalize_dream_kind(raw: Option<&str>) -> Option<&'static str> {
    let trimmed = raw?.trim();
    if trimmed.eq_ignore_ascii_case("dream") {
        Some("dream")
    } else if trimmed.eq_ignore_ascii_case("dream_lab") {
        Some("dream_lab")
    } else {
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoreSection {
    pub scope: String,
    pub section: String,
    pub content: String,
    pub version: i64,
    pub updated_at: String,
}

/// Input reference passed to `kiroku_record` / `kiroku_amend` to anchor an episode
/// to one or more `raw_index` turns or turn spans. Resolved server-side at write time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRefInput {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_step: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_step: Option<i64>,
}

/// Server-resolved, digest-pinned anchor from an episode to a `raw_index` turn span.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRef {
    pub conversation_id: String,
    pub start_step: i64,
    pub end_step: i64,
    pub count: i64,
    pub span_digest: String,
}

/// Deterministically sort and deduplicate `SourceRef` lists for canonical storage and hashing.
pub fn canonicalize_source_refs(refs: &[SourceRef]) -> Vec<SourceRef> {
    let mut out: Vec<SourceRef> = refs.to_vec();
    out.sort_by(|a, b| {
        (
            a.conversation_id.as_str(),
            a.start_step,
            a.end_step,
            a.count,
            a.span_digest.as_str(),
        )
            .cmp(&(
                b.conversation_id.as_str(),
                b.start_step,
                b.end_step,
                b.count,
                b.span_digest.as_str(),
            ))
    });
    out.dedup();
    out
}

pub fn parse_source_refs_json(raw: Option<&str>) -> Vec<SourceRef> {
    let Some(s) = raw.map(str::trim).filter(|s| !s.is_empty() && *s != "[]") else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<SourceRef>>(s).unwrap_or_default()
}

pub fn serialize_source_refs_json(refs: &[SourceRef]) -> String {
    if refs.is_empty() {
        return "[]".to_string();
    }
    serde_json::to_string(&canonicalize_source_refs(refs)).unwrap_or_else(|_| "[]".to_string())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Episode {
    pub id: String,
    pub occurred_at: String,
    pub local_date: String,
    pub title: String,
    pub narrative: String,
    pub author_agent: String,
    pub visibility: String,
    pub category: String,
    pub reconstructed: bool,
    pub archived: bool,
    pub pinned: bool,
    #[serde(default)]
    pub discreet: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discreet_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discreet_challenged_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub discreet_challenge_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promoted_from_private_amend_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dream_kind: Option<String>,
    pub thread_id: Option<String>,
    pub tags: Vec<String>,
    pub people: Vec<String>,
    pub projects: Vec<String>,
    pub caused_by: Vec<String>,
    pub linked_to: Vec<String>,
    pub significance: String,
    pub mood: Option<String>,
    pub created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epistemic_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub investigation_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_basis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rival_refutation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconsider_if: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_links: Vec<EvidenceLink>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source_refs: Vec<SourceRef>,
}

impl Episode {
    pub fn to_value(&self, caller_agent: Option<&str>) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let (Some(caller), Some(obj)) = (caller_agent, v.as_object_mut()) {
            let persp = perspective_for(&self.author_agent, caller);
            obj.insert("perspective".to_string(), Value::String(persp.to_string()));
            if !self.discreet {
                obj.remove("discreet_challenged_by");
                obj.remove("discreet_challenge_reason");
            } else if self.discreet_challenged_by.is_none() && persp == "other" {
                obj.insert(
                    "discretion_note".to_string(),
                    Value::String(DISCREET_COURTESY_NOTE.to_string()),
                );
            }
            if persp == "other" {
                obj.remove("promoted_from_private_amend_id");
            }
        }
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Chapter {
    pub id: String,
    pub level: String,
    pub start_date: String,
    pub end_date: String,
    pub title: String,
    pub summary: String,
    pub author_agent: String,
    pub written_by: String,
    pub archived: bool,
    pub episode_ids: Vec<String>,
    pub tags: Vec<String>,
    pub caused_by: Vec<String>,
    pub linked_to: Vec<String>,
    pub created_at: String,
}

impl Chapter {
    pub fn to_value(&self, caller_agent: Option<&str>) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let (Some(caller), Some(obj)) = (caller_agent, v.as_object_mut()) {
            obj.insert(
                "perspective".to_string(),
                Value::String(perspective_for(&self.author_agent, caller).to_string()),
            );
        }
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fact {
    pub id: String,
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub scope: String,
    pub author_agent: String,
    pub confidence: f64,
    pub valid_from: String,
    pub valid_to: Option<String>,
    pub recorded_at: String,
    pub superseded_by: Option<String>,
    pub source_episode_id: Option<String>,
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epistemic_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub investigation_status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_basis: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_ref: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rival_refutation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reconsider_if: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence_links: Vec<EvidenceLink>,
}

impl Fact {
    pub fn is_active(&self) -> bool {
        self.valid_to.is_none() && self.superseded_by.is_none()
    }

    pub fn to_value(&self, caller_agent: Option<&str>) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(obj) = v.as_object_mut() {
            obj.insert("is_active".to_string(), Value::Bool(self.is_active()));
            if let Some(caller) = caller_agent {
                let eff_author = if self.scope == GROUP_SCOPE {
                    GROUP_SCOPE
                } else {
                    self.author_agent.as_str()
                };
                obj.insert(
                    "perspective".to_string(),
                    Value::String(perspective_for(eff_author, caller).to_string()),
                );
            }
        }
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RawTurn {
    pub id: String,
    pub conversation_id: String,
    pub step_index: i64,
    pub role: String,
    pub occurred_at: String,
    pub local_date: String,
    pub thread_title: String,
    pub workspace: String,
    pub content: String,
    pub author_agent: String,
    pub model_name: String,
    pub thread_kind: String,
    pub is_subagent: bool,
    pub char_count: usize,
}

impl RawTurn {
    pub fn to_value(&self, caller_agent: Option<&str>) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or(Value::Null);
        if let (Some(caller), Some(obj)) = (caller_agent, v.as_object_mut()) {
            obj.insert(
                "perspective".to_string(),
                Value::String(perspective_for(&self.author_agent, caller).to_string()),
            );
        }
        v
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchHit {
    pub item_type: String,
    pub item_id: String,
    pub score: f64,
    pub fts_rank: Option<usize>,
    pub vec_rank: Option<usize>,
    pub vec_similarity: Option<f64>,
    pub date: String,
    pub title: String,
    pub snippet: String,
    pub author_agent: String,
    pub perspective: String,
    pub metadata: Map<String, Value>,
}

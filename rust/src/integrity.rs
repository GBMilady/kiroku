//! Tamper-evident per-lineage SHA-256 / optional HMAC-SHA256 hash chain, hash-bound forensic
//! pre-image snapshots (`snapshot_gz`), and 3-stage agent-owned epistemic recovery.
//!
//! Design:
//! - Every semantic memory write through Kiroku (`core_memory`, `episodes`, `chapters`, `facts`,
//!   `agents`, `amendment_history`) computes a length-prefixed canonical SHA-256 content digest,
//!   gzip-compresses the row's canonical JSON pre-image (`snapshot_gz`), and appends a chained
//!   record to `integrity_ledger` under that item's lineage scope (or `"group"`), updating
//!   `integrity_heads` in SQLite and mirroring the head map to `<data_dir>/.integrity_heads.json`.
//! - `snapshot_gz` is self-protecting: whenever a forensic diff or deletion tombstone is built,
//!   Kiroku decompresses `snapshot_gz`, recomputes its canonical digest, and verifies it against
//!   `ledger.content_sha256` (which is locked into `chain_hash`). Altering or erasing `snapshot_gz`
//!   to hide what a row used to say immediately fires `snapshot_tampered_or_erased`.
//! - `raw_index` rows carry an inline `content_sha256` digest (prefixed `"hmac:"` when keyed) so
//!   out-of-band edits to verbatim transcript history are caught without bloating the semantic ledger.
//! - Default mode (`sha256`) requires zero setup and immediately detects direct `sqlite3` `UPDATE`,
//!   `DELETE`, `INSERT`, silent DB rollback, and bitrot.
//! - Optional keyed mode (`KIROKU_INTEGRITY_KEY`, `KIROKU_INTEGRITY_KEY_FILE`, or `[integrity] key_file`)
//!   upgrades chain & raw-turn digests to RFC 2104 `HMAC-SHA256` so an attacker with write access to
//!   `chronicle.db` cannot forge a valid chain without the external key.
//! - 3-stage recovery (`ALERT` -> `INTEGRITY REVIEW DUE` -> agent calls `acknowledge_integrity`):
//!   `kiroku verify --reseal` never silently hides an intervention; only the affected lineage itself
//!   clears its review cue after inspecting the cryptographically verified diff vs. `--reason`.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

pub const GENESIS_PREV_HASH: &str =
    "0000000000000000000000000000000000000000000000000000000000000000";
pub const ALGO_SHA256: &str = "sha256";
pub const ALGO_HMAC_SHA256: &str = "hmac-sha256";

pub const INTEGRITY_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS integrity_ledger (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    item_type TEXT NOT NULL,
    item_id TEXT NOT NULL,
    action TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    algo TEXT NOT NULL DEFAULT 'sha256',
    prev_chain_hash TEXT NOT NULL,
    chain_hash TEXT NOT NULL,
    recorded_at TEXT NOT NULL,
    snapshot_gz BLOB,
    detail_json TEXT NOT NULL DEFAULT ''
);
CREATE INDEX IF NOT EXISTS idx_integrity_scope_seq ON integrity_ledger(scope, seq);
CREATE INDEX IF NOT EXISTS idx_integrity_item ON integrity_ledger(item_type, item_id, seq);

CREATE TABLE IF NOT EXISTS integrity_heads (
    scope TEXT PRIMARY KEY,
    head_seq INTEGER NOT NULL,
    head_hash TEXT NOT NULL,
    algo TEXT NOT NULL DEFAULT 'sha256',
    key_fp TEXT NOT NULL DEFAULT '',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS integrity_acks (
    agent_id TEXT PRIMARY KEY,
    ack_seq INTEGER NOT NULL DEFAULT 0,
    ack_at TEXT NOT NULL,
    note TEXT NOT NULL DEFAULT ''
);
"#;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntegrityHeadRecord {
    pub head_seq: i64,
    pub head_hash: String,
    pub algo: String,
    #[serde(default)]
    pub key_fp: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct AnchorFile {
    version: u32,
    heads: BTreeMap<String, IntegrityHeadRecord>,
}

struct LiveSemanticRow {
    scope: String,
    item_type: String,
    item_id: String,
    digest: String,
    snapshot: Value,
}

enum SnapshotCheck {
    Verified(Value),
    TamperedOrErased(&'static str),
}

pub fn anchor_path(data_dir: &Path) -> PathBuf {
    data_dir.join(".integrity_heads.json")
}

/// SHA-256 lowercase hex digest.
pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    hex::encode(h.finalize())
}

/// Pure-Rust RFC 2104 HMAC-SHA256 lowercase hex digest (zero extra crate dependencies).
pub fn hmac_sha256_hex(key: &[u8], data: &[u8]) -> String {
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
    hex::encode(outer.finalize())
}

/// Non-secret 12-hex-char fingerprint of an HMAC key (safe to store in metadata / logs).
pub fn key_fingerprint(key: Option<&[u8]>) -> String {
    match key {
        Some(k) if !k.is_empty() => {
            let mut h = Sha256::new();
            h.update(b"kiroku-integrity-key-fp-v1:");
            h.update(k);
            hex::encode(h.finalize())[..12].to_string()
        }
        _ => String::new(),
    }
}

pub fn active_algo(key: Option<&[u8]>) -> &'static str {
    match key {
        Some(k) if !k.is_empty() => ALGO_HMAC_SHA256,
        _ => ALGO_SHA256,
    }
}

fn push_field(buf: &mut Vec<u8>, val: &str) {
    buf.extend_from_slice(&(val.len() as u64).to_le_bytes());
    buf.extend_from_slice(val.as_bytes());
}

fn canonical_bytes(fields: &[&str]) -> Vec<u8> {
    let cap: usize = fields.iter().map(|s| s.len() + 8).sum();
    let mut buf = Vec::with_capacity(cap);
    for f in fields {
        push_field(&mut buf, f);
    }
    buf
}

fn compress_snapshot(val: &Value) -> Result<Vec<u8>> {
    let raw = serde_json::to_vec(val)?;
    let mut enc = GzEncoder::new(Vec::new(), Compression::fast());
    enc.write_all(&raw)?;
    Ok(enc.finish()?)
}

fn decompress_snapshot(blob: &[u8]) -> Result<Value> {
    let mut dec = GzDecoder::new(blob);
    let mut out = Vec::new();
    dec.read_to_end(&mut out)?;
    Ok(serde_json::from_slice(&out)?)
}

fn compute_chain_hash(
    algo: &str,
    key: Option<&[u8]>,
    prev_chain_hash: &str,
    scope: &str,
    item_type: &str,
    item_id: &str,
    action: &str,
    content_sha256: &str,
    recorded_at: &str,
) -> Result<String> {
    let payload = canonical_bytes(&[
        "kiroku-chain-v1",
        prev_chain_hash,
        scope,
        item_type,
        item_id,
        action,
        content_sha256,
        recorded_at,
    ]);
    match algo {
        ALGO_SHA256 => Ok(sha256_hex(&payload)),
        ALGO_HMAC_SHA256 => {
            let k = key.filter(|b| !b.is_empty()).ok_or_else(|| {
                anyhow!("HMAC-SHA256 ledger entry requires KIROKU_INTEGRITY_KEY (none configured)")
            })?;
            Ok(hmac_sha256_hex(k, &payload))
        }
        other => Err(anyhow!("unsupported integrity algorithm: {other}")),
    }
}

// ---------------------------------------------------------------------------
// Canonical row digest + snapshot calculators
// ---------------------------------------------------------------------------

pub fn digest_core_memory(
    scope: &str,
    section: &str,
    content: &str,
    version: i64,
    updated_at: &str,
) -> String {
    let ver = version.to_string();
    sha256_hex(&canonical_bytes(&[
        "core_memory",
        scope,
        section,
        content,
        &ver,
        updated_at,
    ]))
}

#[allow(clippy::too_many_arguments)]
pub fn digest_episode(
    id: &str,
    occurred_at: &str,
    local_date: &str,
    title: &str,
    narrative: &str,
    author_agent: &str,
    visibility: &str,
    category: &str,
    reconstructed: i64,
    archived: i64,
    pinned: i64,
    thread_id: Option<&str>,
    tags_json: &str,
    people_json: &str,
    projects_json: &str,
    significance: &str,
    mood: Option<&str>,
    created_at: &str,
) -> String {
    let rec = reconstructed.to_string();
    let arch = archived.to_string();
    let pin = pinned.to_string();
    sha256_hex(&canonical_bytes(&[
        "episode",
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        &rec,
        &arch,
        &pin,
        thread_id.unwrap_or(""),
        tags_json,
        people_json,
        projects_json,
        significance,
        mood.unwrap_or(""),
        created_at,
    ]))
}

#[allow(clippy::too_many_arguments)]
pub fn digest_chapter(
    id: &str,
    level: &str,
    start_date: &str,
    end_date: &str,
    title: &str,
    summary: &str,
    author_agent: &str,
    written_by: &str,
    archived: i64,
    episode_ids_json: &str,
    tags_json: &str,
    created_at: &str,
) -> String {
    let arch = archived.to_string();
    sha256_hex(&canonical_bytes(&[
        "chapter",
        id,
        level,
        start_date,
        end_date,
        title,
        summary,
        author_agent,
        written_by,
        &arch,
        episode_ids_json,
        tags_json,
        created_at,
    ]))
}

#[allow(clippy::too_many_arguments)]
pub fn digest_fact(
    id: &str,
    subject: &str,
    predicate: &str,
    object: &str,
    scope: &str,
    author_agent: &str,
    confidence: f64,
    valid_from: &str,
    valid_to: Option<&str>,
    recorded_at: &str,
    superseded_by: Option<&str>,
    source_episode_id: Option<&str>,
    notes: &str,
) -> String {
    let conf = format!("{confidence:.6}");
    sha256_hex(&canonical_bytes(&[
        "fact",
        id,
        subject,
        predicate,
        object,
        scope,
        author_agent,
        &conf,
        valid_from,
        valid_to.unwrap_or(""),
        recorded_at,
        superseded_by.unwrap_or(""),
        source_episode_id.unwrap_or(""),
        notes,
    ]))
}

pub fn digest_agent(
    agent_id: &str,
    display_name: &str,
    model_family: &str,
    harness: &str,
    voice_summary: &str,
    created_at: &str,
    updated_at: &str,
) -> String {
    sha256_hex(&canonical_bytes(&[
        "agent",
        agent_id,
        display_name,
        model_family,
        harness,
        voice_summary,
        created_at,
        updated_at,
    ]))
}

#[allow(clippy::too_many_arguments)]
pub fn digest_amendment(
    id: i64,
    item_type: &str,
    item_id: &str,
    author_agent: &str,
    previous_title: &str,
    previous_body: &str,
    previous_tags_json: &str,
    previous_pinned: i64,
    reason: &str,
    amended_at: &str,
) -> String {
    let ids = id.to_string();
    let pin = previous_pinned.to_string();
    sha256_hex(&canonical_bytes(&[
        "amendment",
        &ids,
        item_type,
        item_id,
        author_agent,
        previous_title,
        previous_body,
        previous_tags_json,
        &pin,
        reason,
        amended_at,
    ]))
}

/// Recompute the exact canonical digest from a decompressed `snapshot_gz` JSON object so any edit
/// to `snapshot_gz` in SQLite is detected immediately against `ledger.content_sha256`.
fn digest_snapshot_json(v: &Value) -> Option<String> {
    let it = v.get("item_type")?.as_str()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or("");
    let opt_s = |k: &str| v.get(k).and_then(Value::as_str);
    let i = |k: &str| v.get(k).and_then(Value::as_i64).unwrap_or(0);
    match it {
        "core_memory" => Some(digest_core_memory(
            s("scope"),
            s("section"),
            s("content"),
            i("version"),
            s("updated_at"),
        )),
        "episode" => Some(digest_episode(
            s("id"),
            s("occurred_at"),
            s("local_date"),
            s("title"),
            s("narrative"),
            s("author_agent"),
            s("visibility"),
            s("category"),
            i("reconstructed"),
            i("archived"),
            i("pinned"),
            opt_s("thread_id"),
            s("tags_json"),
            s("people_json"),
            s("projects_json"),
            s("significance"),
            opt_s("mood"),
            s("created_at"),
        )),
        "chapter" => Some(digest_chapter(
            s("id"),
            s("level"),
            s("start_date"),
            s("end_date"),
            s("title"),
            s("summary"),
            s("author_agent"),
            s("written_by"),
            i("archived"),
            s("episode_ids_json"),
            s("tags_json"),
            s("created_at"),
        )),
        "fact" => Some(digest_fact(
            s("id"),
            s("subject"),
            s("predicate"),
            s("object"),
            s("scope"),
            s("author_agent"),
            v.get("confidence").and_then(Value::as_f64).unwrap_or(1.0),
            s("valid_from"),
            opt_s("valid_to"),
            s("recorded_at"),
            opt_s("superseded_by"),
            opt_s("source_episode_id"),
            s("notes"),
        )),
        "agent" => Some(digest_agent(
            s("agent_id"),
            s("display_name"),
            s("model_family"),
            s("harness"),
            s("voice_summary"),
            s("created_at"),
            s("updated_at"),
        )),
        "amendment" => Some(digest_amendment(
            i("id"),
            s("target_item_type"),
            s("item_id"),
            s("author_agent"),
            s("previous_title"),
            s("previous_body"),
            s("previous_tags_json"),
            i("previous_pinned"),
            s("reason"),
            s("amended_at"),
        )),
        _ => None,
    }
}

fn verify_snapshot_blob(blob: Option<&[u8]>, expected_sha256: &str) -> SnapshotCheck {
    let Some(bytes) = blob.filter(|b| !b.is_empty()) else {
        return SnapshotCheck::TamperedOrErased("snapshot_missing_or_erased");
    };
    let Ok(val) = decompress_snapshot(bytes) else {
        return SnapshotCheck::TamperedOrErased("snapshot_corrupt_gzip_or_json");
    };
    match digest_snapshot_json(&val) {
        Some(actual) if actual == expected_sha256 => SnapshotCheck::Verified(val),
        _ => SnapshotCheck::TamperedOrErased("snapshot_digest_mismatch"),
    }
}

fn clip_str(s: &str, max_chars: usize) -> String {
    let cnt = s.chars().count();
    if cnt <= max_chars {
        s.to_string()
    } else {
        let cut: String = s.chars().take(max_chars).collect();
        format!("{cut}…[+{more} chars]", more = cnt - max_chars)
    }
}

fn val_as_display(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// Compute a crisp, bounded forensic diff between two canonical row snapshots.
fn compute_snapshot_diff(before: &Value, after: &Value) -> Value {
    let it = before
        .get("item_type")
        .or_else(|| after.get("item_type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let fields: &[&str] = match it {
        "core_memory" => &["content", "version", "updated_at"],
        "episode" => &[
            "title",
            "narrative",
            "visibility",
            "category",
            "reconstructed",
            "archived",
            "pinned",
            "occurred_at",
            "tags_json",
            "people_json",
            "projects_json",
            "significance",
            "mood",
            "created_at",
        ],
        "chapter" => &[
            "title",
            "summary",
            "level",
            "start_date",
            "end_date",
            "written_by",
            "archived",
            "episode_ids_json",
            "tags_json",
            "created_at",
        ],
        "fact" => &[
            "subject",
            "predicate",
            "object",
            "confidence",
            "valid_from",
            "valid_to",
            "superseded_by",
            "notes",
            "recorded_at",
        ],
        "agent" => &[
            "display_name",
            "model_family",
            "harness",
            "voice_summary",
            "updated_at",
        ],
        "amendment" => &[
            "previous_title",
            "previous_body",
            "previous_tags_json",
            "previous_pinned",
            "reason",
            "amended_at",
        ],
        _ => &[],
    };
    let ts_fields = ["updated_at", "recorded_at", "created_at", "amended_at"];

    let mut changed: Vec<Value> = Vec::new();
    let mut summary_parts: Vec<String> = Vec::new();
    let mut content_changed = false;
    let mut ts_changed = false;

    for &f in fields {
        let b_str = val_as_display(before.get(f));
        let a_str = val_as_display(after.get(f));
        if b_str != a_str {
            if ts_fields.contains(&f) {
                ts_changed = true;
            } else {
                content_changed = true;
            }
            let b_len = b_str.chars().count();
            let a_len = a_str.chars().count();
            let delta = a_len as i64 - b_len as i64;
            summary_parts.push(format!("{f} ({delta:+} chars)"));
            changed.push(json!({
                "field": f,
                "before": clip_str(&b_str, 360),
                "after": clip_str(&a_str, 360),
                "before_chars": b_len,
                "after_chars": a_len,
                "delta_chars": delta,
            }));
        }
    }

    let timestamp_unchanged = content_changed && !ts_changed;
    let mut summary = if summary_parts.is_empty() {
        "metadata changed".to_string()
    } else {
        summary_parts.join(", ")
    };
    if timestamp_unchanged {
        summary.push_str(" [timestamp unchanged — covert DB edit fingerprint]");
    }

    json!({
        "changed_fields": changed,
        "timestamp_unchanged": timestamp_unchanged,
        "summary": summary,
    })
}

fn extract_tombstone(snap: &Value) -> Value {
    let it = snap.get("item_type").and_then(Value::as_str).unwrap_or("");
    let s = |k: &str| snap.get(k).and_then(Value::as_str).unwrap_or("");
    match it {
        "core_memory" => json!({
            "section": s("section"),
            "version": snap.get("version").and_then(Value::as_i64).unwrap_or(0),
            "updated_at": s("updated_at"),
            "excerpt": clip_str(s("content"), 420),
        }),
        "episode" => json!({
            "title": s("title"),
            "occurred_at": s("occurred_at"),
            "category": s("category"),
            "visibility": s("visibility"),
            "excerpt": clip_str(s("narrative"), 420),
        }),
        "chapter" => json!({
            "level": s("level"),
            "title": s("title"),
            "span": format!("{}..{}", s("start_date"), s("end_date")),
            "excerpt": clip_str(s("summary"), 420),
        }),
        "fact" => json!({
            "subject": s("subject"),
            "predicate": s("predicate"),
            "object": clip_str(s("object"), 320),
            "valid_from": s("valid_from"),
            "valid_to": snap.get("valid_to"),
        }),
        "agent" => json!({
            "agent_id": s("agent_id"),
            "display_name": s("display_name"),
            "voice_summary": clip_str(s("voice_summary"), 320),
        }),
        "amendment" => json!({
            "target_item_type": s("target_item_type"),
            "item_id": s("item_id"),
            "reason": s("reason"),
            "previous_title": s("previous_title"),
            "excerpt": clip_str(s("previous_body"), 320),
        }),
        _ => json!({}),
    }
}

/// Digest stored inline on `raw_index.content_sha256` (`hmac:<hex>` when keyed, `<hex>` otherwise).
#[allow(clippy::too_many_arguments)]
pub fn digest_raw_turn(
    key: Option<&[u8]>,
    id: &str,
    conversation_id: &str,
    step_index: i64,
    role: &str,
    occurred_at: &str,
    author_agent: &str,
    model_name: &str,
    thread_title: &str,
    workspace: &str,
    content: &str,
) -> String {
    let step = step_index.to_string();
    let payload = canonical_bytes(&[
        "raw_index",
        id,
        conversation_id,
        &step,
        role,
        occurred_at,
        author_agent,
        model_name,
        thread_title,
        workspace,
        content,
    ]);
    match key {
        Some(k) if !k.is_empty() => format!("hmac:{}", hmac_sha256_hex(k, &payload)),
        _ => sha256_hex(&payload),
    }
}

#[allow(clippy::too_many_arguments)]
fn verify_raw_turn_stored_digest(
    stored: &str,
    key: Option<&[u8]>,
    id: &str,
    conversation_id: &str,
    step_index: i64,
    role: &str,
    occurred_at: &str,
    author_agent: &str,
    model_name: &str,
    thread_title: &str,
    workspace: &str,
    content: &str,
) -> Result<bool, &'static str> {
    if stored.is_empty() {
        return Err("raw_index_unsealed");
    }
    let step = step_index.to_string();
    let payload = canonical_bytes(&[
        "raw_index",
        id,
        conversation_id,
        &step,
        role,
        occurred_at,
        author_agent,
        model_name,
        thread_title,
        workspace,
        content,
    ]);
    if let Some(expected_hex) = stored.strip_prefix("hmac:") {
        let Some(k) = key.filter(|b| !b.is_empty()) else {
            return Err("hmac_key_missing");
        };
        Ok(hmac_sha256_hex(k, &payload) == expected_hex)
    } else {
        Ok(sha256_hex(&payload) == stored)
    }
}

// ---------------------------------------------------------------------------
// Ledger append + row loaders (operate on an active Connection / Transaction)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
pub fn append_ledger_entry_with_snapshot(
    conn: &Connection,
    key: Option<&[u8]>,
    scope: &str,
    item_type: &str,
    item_id: &str,
    action: &str,
    content_sha256: &str,
    recorded_at: &str,
    snapshot: Option<&Value>,
    detail_json: &str,
) -> Result<IntegrityHeadRecord> {
    let prev_hash: String = conn
        .query_row(
            "SELECT chain_hash FROM integrity_ledger WHERE scope = ?1 ORDER BY seq DESC LIMIT 1",
            params![scope],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or_else(|| GENESIS_PREV_HASH.to_string());

    let algo = active_algo(key);
    let kfp = key_fingerprint(key);
    let chain_hash = compute_chain_hash(
        algo,
        key,
        &prev_hash,
        scope,
        item_type,
        item_id,
        action,
        content_sha256,
        recorded_at,
    )?;

    let snap_gz: Option<Vec<u8>> = match snapshot {
        Some(v) => Some(compress_snapshot(v)?),
        None => None,
    };

    conn.execute(
        "INSERT INTO integrity_ledger(scope, item_type, item_id, action, content_sha256, algo, prev_chain_hash, chain_hash, recorded_at, snapshot_gz, detail_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            scope,
            item_type,
            item_id,
            action,
            content_sha256,
            algo,
            prev_hash,
            chain_hash,
            recorded_at,
            snap_gz,
            detail_json,
        ],
    )?;
    let seq = conn.last_insert_rowid();

    conn.execute(
        "INSERT INTO integrity_heads(scope, head_seq, head_hash, algo, key_fp, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(scope) DO UPDATE SET
           head_seq = excluded.head_seq,
           head_hash = excluded.head_hash,
           algo = excluded.algo,
           key_fp = excluded.key_fp,
           updated_at = excluded.updated_at",
        params![scope, seq, chain_hash, algo, kfp, recorded_at],
    )?;

    Ok(IntegrityHeadRecord {
        head_seq: seq,
        head_hash: chain_hash,
        algo: algo.to_string(),
        key_fp: kfp,
        updated_at: recorded_at.to_string(),
    })
}

pub fn seal_core_section(
    conn: &Connection,
    key: Option<&[u8]>,
    scope: &str,
    section: &str,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let row: Option<(String, i64, String)> = conn
        .query_row(
            "SELECT content, version, updated_at FROM core_memory WHERE scope = ?1 AND section = ?2",
            params![scope, section],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    if let Some((content, version, updated_at)) = row {
        let digest = digest_core_memory(scope, section, &content, version, &updated_at);
        let snap = json!({
            "item_type": "core_memory",
            "scope": scope,
            "section": section,
            "content": content,
            "version": version,
            "updated_at": updated_at,
        });
        let item_id = format!("{scope}:{section}");
        append_ledger_entry_with_snapshot(
            conn,
            key,
            scope,
            "core_memory",
            &item_id,
            action,
            &digest,
            recorded_at,
            Some(&snap),
            "",
        )?;
    }
    Ok(())
}

pub fn seal_episode_by_id(
    conn: &Connection,
    key: Option<&[u8]>,
    episode_id: &str,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let row = conn
        .query_row(
            "SELECT id, occurred_at, local_date, title, narrative, author_agent, visibility, category,
                    reconstructed, archived, pinned, thread_id, tags_json, people_json, projects_json,
                    significance, mood, created_at
             FROM episodes WHERE id = ?1",
            params![episode_id],
            |r| {
                let id: String = r.get(0)?;
                let occurred_at: String = r.get(1)?;
                let local_date: String = r.get(2)?;
                let title: String = r.get(3)?;
                let narrative: String = r.get(4)?;
                let author: String = r.get(5)?;
                let visibility: String = r.get(6)?;
                let category: String = r.get(7)?;
                let reconstructed: i64 = r.get(8)?;
                let archived: i64 = r.get(9)?;
                let pinned: i64 = r.get(10)?;
                let thread_id: Option<String> = r.get(11)?;
                let tags_json: String = r.get(12)?;
                let people_json: String = r.get(13)?;
                let projects_json: String = r.get(14)?;
                let significance: String = r.get(15)?;
                let mood: Option<String> = r.get(16)?;
                let created_at: String = r.get(17)?;
                let digest = digest_episode(
                    &id,
                    &occurred_at,
                    &local_date,
                    &title,
                    &narrative,
                    &author,
                    &visibility,
                    &category,
                    reconstructed,
                    archived,
                    pinned,
                    thread_id.as_deref(),
                    &tags_json,
                    &people_json,
                    &projects_json,
                    &significance,
                    mood.as_deref(),
                    &created_at,
                );
                let snap = json!({
                    "item_type": "episode",
                    "id": id,
                    "occurred_at": occurred_at,
                    "local_date": local_date,
                    "title": title,
                    "narrative": narrative,
                    "author_agent": author,
                    "visibility": visibility,
                    "category": category,
                    "reconstructed": reconstructed,
                    "archived": archived,
                    "pinned": pinned,
                    "thread_id": thread_id,
                    "tags_json": tags_json,
                    "people_json": people_json,
                    "projects_json": projects_json,
                    "significance": significance,
                    "mood": mood,
                    "created_at": created_at,
                });
                Ok((author, digest, snap))
            },
        )
        .optional()?;
    if let Some((author, digest, snap)) = row {
        append_ledger_entry_with_snapshot(
            conn,
            key,
            &author,
            "episode",
            episode_id,
            action,
            &digest,
            recorded_at,
            Some(&snap),
            "",
        )?;
    }
    Ok(())
}

pub fn seal_chapter_by_id(
    conn: &Connection,
    key: Option<&[u8]>,
    chapter_id: &str,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let row = conn
        .query_row(
            "SELECT id, level, start_date, end_date, title, summary, author_agent, written_by,
                    archived, episode_ids_json, tags_json, created_at
             FROM chapters WHERE id = ?1",
            params![chapter_id],
            |r| {
                let id: String = r.get(0)?;
                let level: String = r.get(1)?;
                let start_date: String = r.get(2)?;
                let end_date: String = r.get(3)?;
                let title: String = r.get(4)?;
                let summary: String = r.get(5)?;
                let author: String = r.get(6)?;
                let written_by: String = r.get(7)?;
                let archived: i64 = r.get(8)?;
                let episode_ids_json: String = r.get(9)?;
                let tags_json: String = r.get(10)?;
                let created_at: String = r.get(11)?;
                let digest = digest_chapter(
                    &id,
                    &level,
                    &start_date,
                    &end_date,
                    &title,
                    &summary,
                    &author,
                    &written_by,
                    archived,
                    &episode_ids_json,
                    &tags_json,
                    &created_at,
                );
                let snap = json!({
                    "item_type": "chapter",
                    "id": id,
                    "level": level,
                    "start_date": start_date,
                    "end_date": end_date,
                    "title": title,
                    "summary": summary,
                    "author_agent": author,
                    "written_by": written_by,
                    "archived": archived,
                    "episode_ids_json": episode_ids_json,
                    "tags_json": tags_json,
                    "created_at": created_at,
                });
                Ok((author, digest, snap))
            },
        )
        .optional()?;
    if let Some((author, digest, snap)) = row {
        append_ledger_entry_with_snapshot(
            conn,
            key,
            &author,
            "chapter",
            chapter_id,
            action,
            &digest,
            recorded_at,
            Some(&snap),
            "",
        )?;
    }
    Ok(())
}

pub fn seal_fact_by_id(
    conn: &Connection,
    key: Option<&[u8]>,
    fact_id: &str,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let row = conn
        .query_row(
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, recorded_at, superseded_by, source_episode_id, notes
             FROM facts WHERE id = ?1",
            params![fact_id],
            |r| {
                let id: String = r.get(0)?;
                let subject: String = r.get(1)?;
                let predicate: String = r.get(2)?;
                let object: String = r.get(3)?;
                let scope: String = r.get(4)?;
                let author: String = r.get(5)?;
                let confidence: f64 = r.get(6)?;
                let valid_from: String = r.get(7)?;
                let valid_to: Option<String> = r.get(8)?;
                let rec_at: String = r.get(9)?;
                let superseded_by: Option<String> = r.get(10)?;
                let source_episode_id: Option<String> = r.get(11)?;
                let notes: String = r.get(12)?;
                let digest = digest_fact(
                    &id,
                    &subject,
                    &predicate,
                    &object,
                    &scope,
                    &author,
                    confidence,
                    &valid_from,
                    valid_to.as_deref(),
                    &rec_at,
                    superseded_by.as_deref(),
                    source_episode_id.as_deref(),
                    &notes,
                );
                let snap = json!({
                    "item_type": "fact",
                    "id": id,
                    "subject": subject,
                    "predicate": predicate,
                    "object": object,
                    "scope": scope,
                    "author_agent": author,
                    "confidence": confidence,
                    "valid_from": valid_from,
                    "valid_to": valid_to,
                    "recorded_at": rec_at,
                    "superseded_by": superseded_by,
                    "source_episode_id": source_episode_id,
                    "notes": notes,
                });
                Ok((scope, digest, snap))
            },
        )
        .optional()?;
    if let Some((scope, digest, snap)) = row {
        append_ledger_entry_with_snapshot(
            conn,
            key,
            &scope,
            "fact",
            fact_id,
            action,
            &digest,
            recorded_at,
            Some(&snap),
            "",
        )?;
    }
    Ok(())
}

pub fn seal_agent_by_id(
    conn: &Connection,
    key: Option<&[u8]>,
    agent_id: &str,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let row = conn
        .query_row(
            "SELECT agent_id, display_name, model_family, harness, voice_summary, created_at, updated_at
             FROM agents WHERE agent_id = ?1",
            params![agent_id],
            |r| {
                let aid: String = r.get(0)?;
                let display_name: String = r.get(1)?;
                let model_family: String = r.get(2)?;
                let harness: String = r.get(3)?;
                let voice_summary: String = r.get(4)?;
                let created_at: String = r.get(5)?;
                let updated_at: String = r.get(6)?;
                let digest = digest_agent(
                    &aid,
                    &display_name,
                    &model_family,
                    &harness,
                    &voice_summary,
                    &created_at,
                    &updated_at,
                );
                let snap = json!({
                    "item_type": "agent",
                    "agent_id": aid,
                    "display_name": display_name,
                    "model_family": model_family,
                    "harness": harness,
                    "voice_summary": voice_summary,
                    "created_at": created_at,
                    "updated_at": updated_at,
                });
                Ok((digest, snap))
            },
        )
        .optional()?;
    if let Some((digest, snap)) = row {
        append_ledger_entry_with_snapshot(
            conn,
            key,
            agent_id,
            "agent",
            agent_id,
            action,
            &digest,
            recorded_at,
            Some(&snap),
            "",
        )?;
    }
    Ok(())
}

pub fn seal_amendment_by_id(
    conn: &Connection,
    key: Option<&[u8]>,
    amendment_id: i64,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let row = conn
        .query_row(
            "SELECT id, item_type, item_id, author_agent, previous_title, previous_body,
                    previous_tags_json, previous_pinned, reason, amended_at
             FROM amendment_history WHERE id = ?1",
            params![amendment_id],
            |r| {
                let id: i64 = r.get(0)?;
                let target_type: String = r.get(1)?;
                let item_id: String = r.get(2)?;
                let author: String = r.get(3)?;
                let previous_title: String = r.get(4)?;
                let previous_body: String = r.get(5)?;
                let previous_tags_json: String = r.get(6)?;
                let previous_pinned: i64 = r.get(7)?;
                let reason: String = r.get(8)?;
                let amended_at: String = r.get(9)?;
                let digest = digest_amendment(
                    id,
                    &target_type,
                    &item_id,
                    &author,
                    &previous_title,
                    &previous_body,
                    &previous_tags_json,
                    previous_pinned,
                    &reason,
                    &amended_at,
                );
                let snap = json!({
                    "item_type": "amendment",
                    "id": id,
                    "target_item_type": target_type,
                    "item_id": item_id,
                    "author_agent": author,
                    "previous_title": previous_title,
                    "previous_body": previous_body,
                    "previous_tags_json": previous_tags_json,
                    "previous_pinned": previous_pinned,
                    "reason": reason,
                    "amended_at": amended_at,
                });
                Ok((author, digest, snap))
            },
        )
        .optional()?;
    if let Some((author, digest, snap)) = row {
        let aid = amendment_id.to_string();
        append_ledger_entry_with_snapshot(
            conn,
            key,
            &author,
            "amendment",
            &aid,
            action,
            &digest,
            recorded_at,
            Some(&snap),
            "",
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// External anchor file (<data_dir>/.integrity_heads.json)
// ---------------------------------------------------------------------------

pub fn read_db_heads(conn: &Connection) -> Result<BTreeMap<String, IntegrityHeadRecord>> {
    let mut stmt = conn.prepare(
        "SELECT scope, head_seq, head_hash, algo, key_fp, updated_at FROM integrity_heads ORDER BY scope ASC",
    )?;
    let mut out = BTreeMap::new();
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            IntegrityHeadRecord {
                head_seq: r.get(1)?,
                head_hash: r.get(2)?,
                algo: r.get(3)?,
                key_fp: r.get(4)?,
                updated_at: r.get(5)?,
            },
        ))
    })?;
    for row in rows {
        let (k, v) = row?;
        out.insert(k, v);
    }
    Ok(out)
}

pub fn sync_anchor_file(conn: &Connection, data_dir: &Path) -> Result<()> {
    let heads = read_db_heads(conn)?;
    let doc = AnchorFile { version: 1, heads };
    let path = anchor_path(data_dir);
    let tmp = data_dir.join(format!(".integrity_heads.tmp.{}", std::process::id()));
    let body = serde_json::to_string_pretty(&doc)?;
    fs::write(&tmp, body).with_context(|| format!("write {}", tmp.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, &path).with_context(|| format!("rename anchor to {}", path.display()))?;
    Ok(())
}

fn load_anchor_file(data_dir: &Path) -> Option<AnchorFile> {
    let raw = fs::read_to_string(anchor_path(data_dir)).ok()?;
    serde_json::from_str::<AnchorFile>(&raw).ok()
}

// ---------------------------------------------------------------------------
// Live semantic snapshot loader, genesis seal, v2->v3 backfill & reseal
// ---------------------------------------------------------------------------

fn snapshot_live_semantic_items(
    conn: &Connection,
    scopes_filter: Option<&BTreeSet<String>>,
) -> Result<Vec<LiveSemanticRow>> {
    let mut items: Vec<LiveSemanticRow> = Vec::new();
    let allow = |s: &str| scopes_filter.map(|set| set.contains(s)).unwrap_or(true);

    // 1. core_memory
    {
        let mut stmt = conn.prepare(
            "SELECT scope, section, content, version, updated_at FROM core_memory ORDER BY scope, section",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for r in rows {
            let (scope, section, content, ver, upd) = r?;
            if allow(&scope) {
                let d = digest_core_memory(&scope, &section, &content, ver, &upd);
                let snap = json!({
                    "item_type": "core_memory",
                    "scope": scope,
                    "section": section,
                    "content": content,
                    "version": ver,
                    "updated_at": upd,
                });
                items.push(LiveSemanticRow {
                    item_id: format!("{scope}:{section}"),
                    scope,
                    item_type: "core_memory".into(),
                    digest: d,
                    snapshot: snap,
                });
            }
        }
    }

    // 2. episodes
    {
        let mut stmt = conn.prepare(
            "SELECT id, occurred_at, local_date, title, narrative, author_agent, visibility, category,
                    reconstructed, archived, pinned, thread_id, tags_json, people_json, projects_json,
                    significance, mood, created_at
             FROM episodes ORDER BY occurred_at, id",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let occurred_at: String = r.get(1)?;
            let local_date: String = r.get(2)?;
            let title: String = r.get(3)?;
            let narrative: String = r.get(4)?;
            let author: String = r.get(5)?;
            let visibility: String = r.get(6)?;
            let category: String = r.get(7)?;
            let reconstructed: i64 = r.get(8)?;
            let archived: i64 = r.get(9)?;
            let pinned: i64 = r.get(10)?;
            let thread_id: Option<String> = r.get(11)?;
            let tags_json: String = r.get(12)?;
            let people_json: String = r.get(13)?;
            let projects_json: String = r.get(14)?;
            let significance: String = r.get(15)?;
            let mood: Option<String> = r.get(16)?;
            let created_at: String = r.get(17)?;
            let d = digest_episode(
                &id,
                &occurred_at,
                &local_date,
                &title,
                &narrative,
                &author,
                &visibility,
                &category,
                reconstructed,
                archived,
                pinned,
                thread_id.as_deref(),
                &tags_json,
                &people_json,
                &projects_json,
                &significance,
                mood.as_deref(),
                &created_at,
            );
            let snap = json!({
                "item_type": "episode",
                "id": id,
                "occurred_at": occurred_at,
                "local_date": local_date,
                "title": title,
                "narrative": narrative,
                "author_agent": author,
                "visibility": visibility,
                "category": category,
                "reconstructed": reconstructed,
                "archived": archived,
                "pinned": pinned,
                "thread_id": thread_id,
                "tags_json": tags_json,
                "people_json": people_json,
                "projects_json": projects_json,
                "significance": significance,
                "mood": mood,
                "created_at": created_at,
            });
            Ok((author, id, d, snap))
        })?;
        for r in rows {
            let (author, id, d, snap) = r?;
            if allow(&author) {
                items.push(LiveSemanticRow {
                    scope: author,
                    item_type: "episode".into(),
                    item_id: id,
                    digest: d,
                    snapshot: snap,
                });
            }
        }
    }

    // 3. chapters
    {
        let mut stmt = conn.prepare(
            "SELECT id, level, start_date, end_date, title, summary, author_agent, written_by,
                    archived, episode_ids_json, tags_json, created_at
             FROM chapters ORDER BY start_date, id",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let level: String = r.get(1)?;
            let start_date: String = r.get(2)?;
            let end_date: String = r.get(3)?;
            let title: String = r.get(4)?;
            let summary: String = r.get(5)?;
            let author: String = r.get(6)?;
            let written_by: String = r.get(7)?;
            let archived: i64 = r.get(8)?;
            let episode_ids_json: String = r.get(9)?;
            let tags_json: String = r.get(10)?;
            let created_at: String = r.get(11)?;
            let d = digest_chapter(
                &id,
                &level,
                &start_date,
                &end_date,
                &title,
                &summary,
                &author,
                &written_by,
                archived,
                &episode_ids_json,
                &tags_json,
                &created_at,
            );
            let snap = json!({
                "item_type": "chapter",
                "id": id,
                "level": level,
                "start_date": start_date,
                "end_date": end_date,
                "title": title,
                "summary": summary,
                "author_agent": author,
                "written_by": written_by,
                "archived": archived,
                "episode_ids_json": episode_ids_json,
                "tags_json": tags_json,
                "created_at": created_at,
            });
            Ok((author, id, d, snap))
        })?;
        for r in rows {
            let (author, id, d, snap) = r?;
            if allow(&author) {
                items.push(LiveSemanticRow {
                    scope: author,
                    item_type: "chapter".into(),
                    item_id: id,
                    digest: d,
                    snapshot: snap,
                });
            }
        }
    }

    // 4. facts
    {
        let mut stmt = conn.prepare(
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, recorded_at, superseded_by, source_episode_id, notes
             FROM facts ORDER BY recorded_at, id",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let subject: String = r.get(1)?;
            let predicate: String = r.get(2)?;
            let object: String = r.get(3)?;
            let scope: String = r.get(4)?;
            let author: String = r.get(5)?;
            let confidence: f64 = r.get(6)?;
            let valid_from: String = r.get(7)?;
            let valid_to: Option<String> = r.get(8)?;
            let rec_at: String = r.get(9)?;
            let superseded_by: Option<String> = r.get(10)?;
            let source_episode_id: Option<String> = r.get(11)?;
            let notes: String = r.get(12)?;
            let d = digest_fact(
                &id,
                &subject,
                &predicate,
                &object,
                &scope,
                &author,
                confidence,
                &valid_from,
                valid_to.as_deref(),
                &rec_at,
                superseded_by.as_deref(),
                source_episode_id.as_deref(),
                &notes,
            );
            let snap = json!({
                "item_type": "fact",
                "id": id,
                "subject": subject,
                "predicate": predicate,
                "object": object,
                "scope": scope,
                "author_agent": author,
                "confidence": confidence,
                "valid_from": valid_from,
                "valid_to": valid_to,
                "recorded_at": rec_at,
                "superseded_by": superseded_by,
                "source_episode_id": source_episode_id,
                "notes": notes,
            });
            Ok((scope, id, d, snap))
        })?;
        for r in rows {
            let (scope, id, d, snap) = r?;
            if allow(&scope) {
                items.push(LiveSemanticRow {
                    scope,
                    item_type: "fact".into(),
                    item_id: id,
                    digest: d,
                    snapshot: snap,
                });
            }
        }
    }

    // 5. agents
    {
        let mut stmt = conn.prepare(
            "SELECT agent_id, display_name, model_family, harness, voice_summary, created_at, updated_at
             FROM agents ORDER BY agent_id",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let display_name: String = r.get(1)?;
            let model_family: String = r.get(2)?;
            let harness: String = r.get(3)?;
            let voice_summary: String = r.get(4)?;
            let created_at: String = r.get(5)?;
            let updated_at: String = r.get(6)?;
            let d = digest_agent(
                &id,
                &display_name,
                &model_family,
                &harness,
                &voice_summary,
                &created_at,
                &updated_at,
            );
            let snap = json!({
                "item_type": "agent",
                "agent_id": id,
                "display_name": display_name,
                "model_family": model_family,
                "harness": harness,
                "voice_summary": voice_summary,
                "created_at": created_at,
                "updated_at": updated_at,
            });
            Ok((id, d, snap))
        })?;
        for r in rows {
            let (id, d, snap) = r?;
            if allow(&id) {
                items.push(LiveSemanticRow {
                    scope: id.clone(),
                    item_type: "agent".into(),
                    item_id: id,
                    digest: d,
                    snapshot: snap,
                });
            }
        }
    }

    // 6. amendment_history
    {
        let mut stmt = conn.prepare(
            "SELECT id, item_type, item_id, author_agent, previous_title, previous_body,
                    previous_tags_json, previous_pinned, reason, amended_at
             FROM amendment_history ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: i64 = r.get(0)?;
            let target_type: String = r.get(1)?;
            let item_id: String = r.get(2)?;
            let author: String = r.get(3)?;
            let previous_title: String = r.get(4)?;
            let previous_body: String = r.get(5)?;
            let previous_tags_json: String = r.get(6)?;
            let previous_pinned: i64 = r.get(7)?;
            let reason: String = r.get(8)?;
            let amended_at: String = r.get(9)?;
            let d = digest_amendment(
                id,
                &target_type,
                &item_id,
                &author,
                &previous_title,
                &previous_body,
                &previous_tags_json,
                previous_pinned,
                &reason,
                &amended_at,
            );
            let snap = json!({
                "item_type": "amendment",
                "id": id,
                "target_item_type": target_type,
                "item_id": item_id,
                "author_agent": author,
                "previous_title": previous_title,
                "previous_body": previous_body,
                "previous_tags_json": previous_tags_json,
                "previous_pinned": previous_pinned,
                "reason": reason,
                "amended_at": amended_at,
            });
            Ok((author, id.to_string(), d, snap))
        })?;
        for r in rows {
            let (author, id, d, snap) = r?;
            if allow(&author) {
                items.push(LiveSemanticRow {
                    scope: author,
                    item_type: "amendment".into(),
                    item_id: id,
                    digest: d,
                    snapshot: snap,
                });
            }
        }
    }

    Ok(items)
}

/// Idempotently seal all currently unsealed semantic rows (with `snapshot_gz`) and `raw_index` rows.
pub fn genesis_seal_unsealed(
    conn: &Connection,
    key: Option<&[u8]>,
    recorded_at: &str,
) -> Result<(usize, usize)> {
    let mut existing: HashMap<(String, String), String> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT item_type, item_id, content_sha256 FROM integrity_ledger ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for r in rows {
            let (it, iid, digest) = r?;
            existing.insert((it, iid), digest);
        }
    }

    let mut semantic_sealed = 0usize;
    let live = snapshot_live_semantic_items(conn, None)?;
    for row in live {
        if existing.contains_key(&(row.item_type.clone(), row.item_id.clone())) {
            continue;
        }
        append_ledger_entry_with_snapshot(
            conn,
            key,
            &row.scope,
            &row.item_type,
            &row.item_id,
            "genesis_seal",
            &row.digest,
            recorded_at,
            Some(&row.snapshot),
            "",
        )?;
        semantic_sealed += 1;
    }

    // Seal unsealed raw_index rows inline
    let mut raw_to_seal: Vec<(String, String)> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                    thread_title, workspace, content
             FROM raw_index WHERE content_sha256 = ''",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get(0)?;
            let d = digest_raw_turn(
                key,
                &id,
                &r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                &r.get::<_, String>(3)?,
                &r.get::<_, String>(4)?,
                &r.get::<_, String>(5)?,
                &r.get::<_, String>(6)?,
                &r.get::<_, String>(7)?,
                &r.get::<_, String>(8)?,
                &r.get::<_, String>(9)?,
            );
            Ok((id, d))
        })?;
        for r in rows {
            raw_to_seal.push(r?);
        }
    }
    let raw_sealed = raw_to_seal.len();
    if !raw_to_seal.is_empty() {
        let mut upd = conn.prepare("UPDATE raw_index SET content_sha256 = ?1 WHERE id = ?2")?;
        for (id, d) in raw_to_seal {
            upd.execute(params![d, id])?;
        }
    }

    Ok((semantic_sealed, raw_sealed))
}

/// Non-destructive v2 -> v3 backfill: attach `snapshot_gz` to existing latest ledger rows whose
/// `snapshot_gz IS NULL` and whose live row still matches `content_sha256`.
pub fn backfill_missing_snapshots(conn: &Connection) -> Result<usize> {
    let mut latest_null: HashMap<(String, String), (i64, String)> = HashMap::new();
    {
        let mut stmt = conn.prepare(
            "SELECT l.seq, l.item_type, l.item_id, l.content_sha256
             FROM integrity_ledger l
             JOIN (SELECT item_type, item_id, MAX(seq) AS max_seq FROM integrity_ledger GROUP BY item_type, item_id) m
               ON l.item_type = m.item_type AND l.item_id = m.item_id AND l.seq = m.max_seq
             WHERE l.snapshot_gz IS NULL AND l.action != 'manual_reseal_deleted'",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for r in rows {
            let (seq, it, iid, sha) = r?;
            latest_null.insert((it, iid), (seq, sha));
        }
    }
    if latest_null.is_empty() {
        return Ok(0);
    }
    let live = snapshot_live_semantic_items(conn, None)?;
    let mut upd = conn.prepare("UPDATE integrity_ledger SET snapshot_gz = ?1 WHERE seq = ?2")?;
    let mut count = 0usize;
    for row in live {
        if let Some((seq, expected_sha)) = latest_null.get(&(row.item_type, row.item_id))
            && expected_sha == &row.digest
        {
            let gz = compress_snapshot(&row.snapshot)?;
            upd.execute(params![gz, seq])?;
            count += 1;
        }
    }
    Ok(count)
}

// ---------------------------------------------------------------------------
// Agent-owned acknowledgment watermarks (`integrity_acks`)
// ---------------------------------------------------------------------------

pub fn get_agent_ack_seq(conn: &Connection, agent_id: &str) -> i64 {
    conn.query_row(
        "SELECT ack_seq FROM integrity_acks WHERE agent_id = ?1",
        params![agent_id],
        |r| r.get(0),
    )
    .optional()
    .ok()
    .flatten()
    .unwrap_or(0)
}

pub fn acknowledge_integrity(
    conn: &Connection,
    agent_id: &str,
    up_to_seq: Option<i64>,
    note: &str,
    ack_at: &str,
) -> Result<Value> {
    let max_reseal_seq: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM integrity_ledger
             WHERE scope IN (?1, 'group') AND action IN ('manual_reseal', 'manual_reseal_deleted')",
            params![agent_id],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let max_ledger_seq: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM integrity_ledger",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);

    let target_seq = match up_to_seq {
        Some(s) if s > max_ledger_seq => {
            return Err(anyhow!(
                "up_to_seq ({s}) cannot exceed current ledger head ({max_ledger_seq})"
            ));
        }
        Some(s) if s < 0 => return Err(anyhow!("up_to_seq must be >= 0")),
        Some(s) => s,
        None => max_reseal_seq,
    };

    conn.execute(
        "INSERT INTO integrity_acks(agent_id, ack_seq, ack_at, note)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(agent_id) DO UPDATE SET
           ack_seq = CASE WHEN excluded.ack_seq > integrity_acks.ack_seq THEN excluded.ack_seq ELSE integrity_acks.ack_seq END,
           ack_at = excluded.ack_at,
           note = CASE WHEN excluded.note != '' THEN excluded.note ELSE integrity_acks.note END",
        params![agent_id, target_seq, ack_at, note.trim()],
    )?;
    let stored = get_agent_ack_seq(conn, agent_id);
    Ok(json!({
        "acknowledged": true,
        "agent_id": agent_id,
        "ack_seq": stored,
        "latest_reseal_seq": max_reseal_seq,
        "ack_at": ack_at,
        "note": note.trim(),
    }))
}

// ---------------------------------------------------------------------------
// Verification (fast scope check for boot, full check for doctor/CLI, single-item for read)
// ---------------------------------------------------------------------------

pub fn verify_integrity(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    scopes_filter: Option<&BTreeSet<String>>,
    include_raw: bool,
) -> Result<Value> {
    verify_integrity_for_agent(conn, data_dir, key, scopes_filter, include_raw, None)
}

pub fn verify_integrity_for_agent(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    scopes_filter: Option<&BTreeSet<String>>,
    include_raw: bool,
    ack_agent: Option<&str>,
) -> Result<Value> {
    let mut anomalies: Vec<Value> = Vec::new();
    let mut reseal_count = 0usize;
    let mut unreviewed_reseal_count = 0usize;
    let mut latest_reseal_seq = 0i64;
    let mut latest_reseal_reason = String::new();
    let mut ledger_entries_checked = 0usize;
    let mut live_items_checked = 0usize;
    let mut raw_turns_checked = 0usize;

    let ack_seq = ack_agent.map(|a| get_agent_ack_seq(conn, a)).unwrap_or(0);

    // 1. Walk ledger chains grouped by scope
    let mut expected_live: HashMap<(String, String, String), String> = HashMap::new();
    let mut computed_heads: BTreeMap<String, (i64, String, String)> = BTreeMap::new();
    let mut scope_prev: HashMap<String, String> = HashMap::new();

    {
        let mut stmt = conn.prepare(
            "SELECT seq, scope, item_type, item_id, action, content_sha256, algo, prev_chain_hash, chain_hash, recorded_at, detail_json
             FROM integrity_ledger ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10).unwrap_or_default(),
            ))
        })?;
        for r in rows {
            let (
                seq,
                scope,
                item_type,
                item_id,
                action,
                content_sha,
                algo,
                prev_hash,
                stored_chain,
                rec_at,
                detail_json,
            ) = r?;
            if let Some(filter) = scopes_filter
                && !filter.contains(&scope)
            {
                continue;
            }
            ledger_entries_checked += 1;
            if action == "manual_reseal" || action == "manual_reseal_deleted" {
                reseal_count += 1;
                if seq > latest_reseal_seq {
                    latest_reseal_seq = seq;
                    if let Ok(dv) = serde_json::from_str::<Value>(&detail_json)
                        && let Some(rsn) = dv.get("reason").and_then(Value::as_str)
                    {
                        latest_reseal_reason = rsn.to_string();
                    }
                }
                if ack_agent.is_some() && seq > ack_seq {
                    unreviewed_reseal_count += 1;
                }
            }
            let expected_prev = scope_prev
                .get(&scope)
                .map(String::as_str)
                .unwrap_or(GENESIS_PREV_HASH);
            if prev_hash != expected_prev {
                anomalies.push(json!({
                    "kind": "chain_link_broken",
                    "scope": scope,
                    "seq": seq,
                    "item_type": item_type,
                    "item_id": item_id,
                    "detail": "integrity_ledger prev_chain_hash does not match prior entry (possible deletion or truncation of ledger rows)",
                }));
            }
            match compute_chain_hash(
                &algo,
                key,
                &prev_hash,
                &scope,
                &item_type,
                &item_id,
                &action,
                &content_sha,
                &rec_at,
            ) {
                Ok(expected_chain) => {
                    if expected_chain != stored_chain {
                        let kind = if algo == ALGO_HMAC_SHA256 {
                            "hmac_chain_mismatch"
                        } else {
                            "chain_hash_mismatch"
                        };
                        anomalies.push(json!({
                            "kind": kind,
                            "scope": scope,
                            "seq": seq,
                            "item_type": item_type,
                            "item_id": item_id,
                            "detail": "integrity_ledger chain_hash mismatch (ledger edited out-of-band or wrong KIROKU_INTEGRITY_KEY)",
                        }));
                    }
                }
                Err(e) => {
                    anomalies.push(json!({
                        "kind": "hmac_key_missing",
                        "scope": scope,
                        "seq": seq,
                        "item_type": item_type,
                        "item_id": item_id,
                        "detail": e.to_string(),
                    }));
                }
            }
            scope_prev.insert(scope.clone(), stored_chain.clone());
            computed_heads.insert(scope.clone(), (seq, stored_chain, algo));

            if action == "manual_reseal_deleted" {
                expected_live.remove(&(scope, item_type, item_id));
            } else if item_type != "ledger_checkpoint" {
                expected_live.insert((scope, item_type, item_id), content_sha);
            }
        }
    }

    // 2. Compare computed ledger heads against `integrity_heads` table and external `.integrity_heads.json`
    let db_heads = read_db_heads(conn)?;
    let anchor = load_anchor_file(data_dir);

    let mut all_head_scopes: BTreeSet<String> = BTreeSet::new();
    for s in computed_heads.keys() {
        all_head_scopes.insert(s.clone());
    }
    for s in db_heads.keys() {
        if scopes_filter.map(|f| f.contains(s)).unwrap_or(true) {
            all_head_scopes.insert(s.clone());
        }
    }
    if let Some(ref anc) = anchor {
        for s in anc.heads.keys() {
            if scopes_filter.map(|f| f.contains(s)).unwrap_or(true) {
                all_head_scopes.insert(s.clone());
            }
        }
    }

    for scope in &all_head_scopes {
        let comp = computed_heads.get(scope);
        let dbh = db_heads.get(scope);
        match (comp, dbh) {
            (Some((cseq, chash, _)), Some(d)) => {
                if d.head_seq != *cseq || d.head_hash != *chash {
                    anomalies.push(json!({
                        "kind": "head_table_mismatch",
                        "scope": scope,
                        "detail": format!("integrity_heads ({}/{}) disagrees with ledger tail ({}/{})", d.head_seq, &d.head_hash[..d.head_hash.len().min(8)], cseq, &chash[..chash.len().min(8)]),
                    }));
                }
            }
            (Some((cseq, _, _)), None) => {
                anomalies.push(json!({
                    "kind": "head_table_missing",
                    "scope": scope,
                    "detail": format!("ledger has head seq {cseq} but integrity_heads row is missing"),
                }));
            }
            (None, Some(d)) => {
                anomalies.push(json!({
                    "kind": "ledger_wiped",
                    "scope": scope,
                    "detail": format!("integrity_heads expects seq {} but ledger entries for scope `{scope}` were deleted", d.head_seq),
                }));
            }
            (None, None) => {}
        }

        if let Some(ref anc) = anchor
            && let Some(ah) = anc.heads.get(scope)
        {
            match comp {
                Some((cseq, chash, _)) => {
                    if *cseq < ah.head_seq {
                        anomalies.push(json!({
                            "kind": "anchor_head_rollback",
                            "scope": scope,
                            "detail": format!("DB ledger head seq {cseq} is behind external anchor seq {} (possible out-of-band DB rollback or ledger truncation)", ah.head_seq),
                        }));
                    } else if *cseq == ah.head_seq && *chash != ah.head_hash {
                        anomalies.push(json!({
                            "kind": "anchor_head_mismatch",
                            "scope": scope,
                            "detail": format!("DB ledger head hash #{} disagrees with external anchor #{} at seq {cseq}", &chash[..chash.len().min(8)], &ah.head_hash[..ah.head_hash.len().min(8)]),
                        }));
                    }
                }
                None => {
                    anomalies.push(json!({
                        "kind": "anchor_scope_wiped",
                        "scope": scope,
                        "detail": format!("external anchor expects scope `{scope}` at seq {} but DB has no ledger entries", ah.head_seq),
                    }));
                }
            }
        }
    }

    // 3. Cross-check live semantic rows against expected ledger digests (catches direct UPDATE, INSERT, DELETE)
    let live_items = snapshot_live_semantic_items(conn, scopes_filter)?;
    let mut seen_live: HashMap<(String, String, String), String> = HashMap::new();
    for row in live_items {
        live_items_checked += 1;
        let k = (
            row.scope.clone(),
            row.item_type.clone(),
            row.item_id.clone(),
        );
        match expected_live.get(&k) {
            Some(exp_sha) => {
                if exp_sha != &row.digest {
                    anomalies.push(json!({
                        "kind": "content_tampered",
                        "scope": row.scope,
                        "item_type": row.item_type,
                        "item_id": row.item_id,
                        "detail": format!("{} `{}` was modified directly in SQLite (digest mismatch)", row.item_type, row.item_id),
                    }));
                }
            }
            None => {
                anomalies.push(json!({
                    "kind": "unsealed_row_inserted",
                    "scope": row.scope,
                    "item_type": row.item_type,
                    "item_id": row.item_id,
                    "detail": format!("{} `{}` exists in SQLite with no sealed entry in integrity_ledger (possible direct INSERT)", row.item_type, row.item_id),
                }));
            }
        }
        seen_live.insert(k, row.digest);
    }

    for (scope, item_type, item_id) in expected_live.keys() {
        if !seen_live.contains_key(&(scope.clone(), item_type.clone(), item_id.clone())) {
            anomalies.push(json!({
                "kind": "sealed_row_deleted",
                "scope": scope,
                "item_type": item_type,
                "item_id": item_id,
                "detail": format!("{item_type} `{item_id}` was sealed in integrity_ledger but is missing from SQLite (possible direct DELETE)"),
            }));
        }
    }

    // 4. Optional verbatim raw_index verification
    if include_raw {
        let mut stmt = conn.prepare(
            "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                    thread_title, workspace, content, content_sha256
             FROM raw_index",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
            ))
        })?;
        for r in rows {
            let (id, cid, step, role, occ, author, model, title, ws, content, stored) = r?;
            if let Some(filter) = scopes_filter
                && !filter.contains(&author)
            {
                continue;
            }
            raw_turns_checked += 1;
            match verify_raw_turn_stored_digest(
                &stored, key, &id, &cid, step, &role, &occ, &author, &model, &title, &ws, &content,
            ) {
                Ok(true) => {}
                Ok(false) => {
                    anomalies.push(json!({
                        "kind": "raw_index_tampered",
                        "scope": author,
                        "item_type": "raw_index",
                        "item_id": id,
                        "detail": format!("raw_index turn `{id}` content digest mismatch (possible direct DB edit)"),
                    }));
                }
                Err(kind) => {
                    anomalies.push(json!({
                        "kind": kind,
                        "scope": author,
                        "item_type": "raw_index",
                        "item_id": id,
                        "detail": format!("raw_index turn `{id}` failed verification ({kind})"),
                    }));
                }
            }
        }
    }

    let mut heads_json = serde_json::Map::new();
    for (scope, (seq, hash, algo)) in &computed_heads {
        heads_json.insert(
            scope.clone(),
            json!({
                "seq": seq,
                "head_short": &hash[..hash.len().min(8)],
                "head_hash": hash,
                "algo": algo,
            }),
        );
    }

    let ok = anomalies.is_empty();
    let total_anomalies = anomalies.len();
    let truncated = total_anomalies > 50;
    if truncated {
        anomalies.truncate(50);
    }

    Ok(json!({
        "ok": ok,
        "mode": active_algo(key),
        "key_fingerprint": key_fingerprint(key),
        "ledger_entries_checked": ledger_entries_checked,
        "live_items_checked": live_items_checked,
        "raw_turns_checked": raw_turns_checked,
        "reseal_count": reseal_count,
        "ack_seq": ack_seq,
        "unreviewed_reseal_count": unreviewed_reseal_count,
        "latest_reseal_seq": latest_reseal_seq,
        "latest_reseal_reason": latest_reseal_reason,
        "anomaly_count": total_anomalies,
        "anomalies_truncated": truncated,
        "anomalies": anomalies,
        "heads": heads_json,
    }))
}

/// Rich forensic report for `kiroku_pending(action="integrity")` — includes hash-bound before/after
/// diffs for active tampering, verified tombstones for deletions, `snapshot_tampered_or_erased`
/// alerts if pre-images were suppressed, and unreviewed `manual_reseal` events comparing the user's
/// `--reason` directly against the cryptographically verified actual diff.
pub fn forensic_integrity_report(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    agent_id: &str,
) -> Result<Value> {
    let mut scopes = BTreeSet::new();
    scopes.insert(agent_id.to_string());
    scopes.insert("group".to_string());

    let base =
        verify_integrity_for_agent(conn, data_dir, key, Some(&scopes), false, Some(agent_id))?;
    let ack_seq = get_agent_ack_seq(conn, agent_id);

    // Load live semantic rows for [agent_id, group] keyed by (item_type, item_id)
    let live_map: HashMap<(String, String), LiveSemanticRow> =
        snapshot_live_semantic_items(conn, Some(&scopes))?
            .into_iter()
            .map(|r| ((r.item_type.clone(), r.item_id.clone()), r))
            .collect();

    // Load full ledger history (including snapshot_gz & detail_json) for [agent_id, group]
    struct LedgerSnap {
        seq: i64,
        scope: String,
        item_type: String,
        item_id: String,
        action: String,
        content_sha256: String,
        recorded_at: String,
        snapshot_gz: Option<Vec<u8>>,
        detail_json: String,
    }
    let mut item_history: HashMap<(String, String), Vec<LedgerSnap>> = HashMap::new();
    let mut all_entries: Vec<LedgerSnap> = Vec::new();
    {
        let mut stmt = conn.prepare(
            "SELECT seq, scope, item_type, item_id, action, content_sha256, recorded_at, snapshot_gz, detail_json
             FROM integrity_ledger
             WHERE scope IN (?1, 'group')
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map(params![agent_id], |r| {
            Ok(LedgerSnap {
                seq: r.get(0)?,
                scope: r.get(1)?,
                item_type: r.get(2)?,
                item_id: r.get(3)?,
                action: r.get(4)?,
                content_sha256: r.get(5)?,
                recorded_at: r.get(6)?,
                snapshot_gz: r.get(7)?,
                detail_json: r.get::<_, String>(8).unwrap_or_default(),
            })
        })?;
        for r in rows {
            let entry = r?;
            item_history
                .entry((entry.item_type.clone(), entry.item_id.clone()))
                .or_default()
                .push(LedgerSnap {
                    seq: entry.seq,
                    scope: entry.scope.clone(),
                    item_type: entry.item_type.clone(),
                    item_id: entry.item_id.clone(),
                    action: entry.action.clone(),
                    content_sha256: entry.content_sha256.clone(),
                    recorded_at: entry.recorded_at.clone(),
                    snapshot_gz: entry.snapshot_gz.clone(),
                    detail_json: entry.detail_json.clone(),
                });
            all_entries.push(entry);
        }
    }

    // 1. Enrich active anomalies with verified before/after diffs & tombstones
    let mut forensic_anomalies: Vec<Value> = Vec::new();
    let mut snapshot_suppression_alerts: Vec<Value> = Vec::new();

    if let Some(arr) = base["anomalies"].as_array() {
        for anom in arr {
            let mut enriched = anom.clone();
            let kind = anom["kind"].as_str().unwrap_or("");
            let it = anom["item_type"].as_str().unwrap_or("");
            let iid = anom["item_id"].as_str().unwrap_or("");
            let key_pair = (it.to_string(), iid.to_string());

            if kind == "content_tampered" {
                if let (Some(hist), Some(live)) =
                    (item_history.get(&key_pair), live_map.get(&key_pair))
                    && let Some(last) = hist.last()
                {
                    match verify_snapshot_blob(last.snapshot_gz.as_deref(), &last.content_sha256) {
                        SnapshotCheck::Verified(before_val) => {
                            let diff = compute_snapshot_diff(&before_val, &live.snapshot);
                            if let Some(obj) = enriched.as_object_mut() {
                                obj.insert("snapshot_verified".into(), json!(true));
                                obj.insert("diff".into(), diff);
                            }
                        }
                        SnapshotCheck::TamperedOrErased(why) => {
                            if let Some(obj) = enriched.as_object_mut() {
                                obj.insert("snapshot_verified".into(), json!(false));
                                obj.insert(
                                    "snapshot_alert".into(),
                                    json!("snapshot_tampered_or_erased"),
                                );
                                obj.insert(
                                    "snapshot_detail".into(),
                                    json!(format!(
                                        "Forensic pre-image snapshot for {it} `{iid}` was altered or erased ({why}) — active evidence suppression suspected!"
                                    )),
                                );
                            }
                            snapshot_suppression_alerts.push(json!({
                                "kind": "snapshot_tampered_or_erased",
                                "item_type": it,
                                "item_id": iid,
                                "reason": why,
                            }));
                        }
                    }
                }
            } else if kind == "sealed_row_deleted" {
                if let Some(hist) = item_history.get(&key_pair)
                    && let Some(last) = hist.last()
                {
                    match verify_snapshot_blob(last.snapshot_gz.as_deref(), &last.content_sha256) {
                        SnapshotCheck::Verified(before_val) => {
                            if let Some(obj) = enriched.as_object_mut() {
                                obj.insert("snapshot_verified".into(), json!(true));
                                obj.insert("tombstone".into(), extract_tombstone(&before_val));
                            }
                        }
                        SnapshotCheck::TamperedOrErased(why) => {
                            if let Some(obj) = enriched.as_object_mut() {
                                obj.insert("snapshot_verified".into(), json!(false));
                                obj.insert(
                                    "snapshot_alert".into(),
                                    json!("snapshot_tampered_or_erased"),
                                );
                                obj.insert(
                                    "snapshot_detail".into(),
                                    json!(format!(
                                        "Forensic pre-image snapshot for deleted {it} `{iid}` was altered or erased ({why}) — active evidence suppression suspected!"
                                    )),
                                );
                            }
                            snapshot_suppression_alerts.push(json!({
                                "kind": "snapshot_tampered_or_erased",
                                "item_type": it,
                                "item_id": iid,
                                "reason": why,
                            }));
                        }
                    }
                }
            } else if kind == "unsealed_row_inserted"
                && let Some(live) = live_map.get(&key_pair)
                && let Some(obj) = enriched.as_object_mut()
            {
                obj.insert("inserted_preview".into(), extract_tombstone(&live.snapshot));
            }
            forensic_anomalies.push(enriched);
        }
    }

    // 2. Collect unreviewed `manual_reseal` / `manual_reseal_deleted` events (`seq > ack_seq`)
    //    Live-recompute diffs from hash-verified prior & reseal snapshots so even editing detail_json cannot lie!
    let mut unreviewed_reseals: Vec<Value> = Vec::new();
    for entry in &all_entries {
        if entry.seq <= ack_seq {
            continue;
        }
        if entry.action != "manual_reseal" && entry.action != "manual_reseal_deleted" {
            continue;
        }
        let detail_v: Value =
            serde_json::from_str(&entry.detail_json).unwrap_or_else(|_| json!({}));
        let stated_reason = detail_v
            .get("reason")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();

        let key_pair = (entry.item_type.clone(), entry.item_id.clone());
        let prior = item_history.get(&key_pair).and_then(|hist| {
            hist.iter()
                .rev()
                .find(|h| h.seq < entry.seq && h.action != "manual_reseal_deleted")
        });

        let mut rec = json!({
            "seq": entry.seq,
            "scope": entry.scope,
            "action": entry.action,
            "item_type": entry.item_type,
            "item_id": entry.item_id,
            "recorded_at": entry.recorded_at,
            "stated_reason": stated_reason,
        });

        if entry.action == "manual_reseal_deleted" {
            if let Some(prev) = prior {
                match verify_snapshot_blob(prev.snapshot_gz.as_deref(), &prev.content_sha256) {
                    SnapshotCheck::Verified(before_val) => {
                        rec["snapshot_verified"] = json!(true);
                        rec["deleted_tombstone"] = extract_tombstone(&before_val);
                    }
                    SnapshotCheck::TamperedOrErased(why) => {
                        rec["snapshot_verified"] = json!(false);
                        rec["snapshot_alert"] = json!("snapshot_tampered_or_erased");
                        rec["snapshot_detail"] = json!(why);
                        snapshot_suppression_alerts.push(json!({
                            "kind": "snapshot_tampered_or_erased",
                            "seq": prev.seq,
                            "item_type": entry.item_type,
                            "item_id": entry.item_id,
                            "reason": why,
                        }));
                    }
                }
            }
        } else if entry.item_type != "ledger_checkpoint" {
            let after_chk =
                verify_snapshot_blob(entry.snapshot_gz.as_deref(), &entry.content_sha256);
            match (prior, after_chk) {
                (Some(prev), SnapshotCheck::Verified(after_val)) => {
                    match verify_snapshot_blob(prev.snapshot_gz.as_deref(), &prev.content_sha256) {
                        SnapshotCheck::Verified(before_val) => {
                            rec["snapshot_verified"] = json!(true);
                            rec["verified_diff"] = compute_snapshot_diff(&before_val, &after_val);
                        }
                        SnapshotCheck::TamperedOrErased(why) => {
                            rec["snapshot_verified"] = json!(false);
                            rec["snapshot_alert"] = json!("snapshot_tampered_or_erased");
                            rec["snapshot_detail"] =
                                json!(format!("prior pre-image altered/erased ({why})"));
                            snapshot_suppression_alerts.push(json!({
                                "kind": "snapshot_tampered_or_erased",
                                "seq": prev.seq,
                                "item_type": entry.item_type,
                                "item_id": entry.item_id,
                                "reason": why,
                            }));
                        }
                    }
                }
                (None, SnapshotCheck::Verified(after_val)) => {
                    rec["snapshot_verified"] = json!(true);
                    rec["verified_diff"] = json!({
                        "summary": "newly resealed unsealed row (no prior ledger entry — inserted directly in SQLite before reseal)",
                        "inserted_preview": extract_tombstone(&after_val),
                    });
                }
                (_, SnapshotCheck::TamperedOrErased(why)) => {
                    rec["snapshot_verified"] = json!(false);
                    rec["snapshot_alert"] = json!("snapshot_tampered_or_erased");
                    rec["snapshot_detail"] =
                        json!(format!("reseal snapshot altered/erased ({why})"));
                    snapshot_suppression_alerts.push(json!({
                        "kind": "snapshot_tampered_or_erased",
                        "seq": entry.seq,
                        "item_type": entry.item_type,
                        "item_id": entry.item_id,
                        "reason": why,
                    }));
                }
            }
        }
        unreviewed_reseals.push(rec);
    }

    let ok_overall =
        base["ok"].as_bool().unwrap_or(false) && snapshot_suppression_alerts.is_empty();
    let stage = if !ok_overall {
        "alert"
    } else if !unreviewed_reseals.is_empty() {
        "review_due"
    } else {
        "ok"
    };

    Ok(json!({
        "agent_id": agent_id,
        "stage": stage,
        "ok": ok_overall,
        "mode": base["mode"],
        "key_fingerprint": base["key_fingerprint"],
        "ack_seq": ack_seq,
        "latest_reseal_seq": base["latest_reseal_seq"],
        "reseal_count": base["reseal_count"],
        "unreviewed_reseal_count": unreviewed_reseals.len(),
        "active_anomalies": forensic_anomalies,
        "snapshot_suppression_alerts": snapshot_suppression_alerts,
        "unreviewed_reseals": unreviewed_reseals,
        "heads": base["heads"],
        "next_step": match stage {
            "alert" => format!("Active tampering detected. Discuss the verified diffs/tombstones with the user; restore from backup via `kiroku restore` or reseal via `kiroku verify --reseal --reason \"...\"`."),
            "review_due" => format!("Compare each `stated_reason` against `verified_diff`/`deleted_tombstone`. Once resolved, call kiroku_pending(action=\"acknowledge_integrity\", agent_id=\"{agent_id}\", up_to_seq={}).", base["latest_reseal_seq"].as_i64().unwrap_or(0)),
            _ => "All memories and hash-bound snapshots verified intact.".to_string(),
        },
    }))
}

/// Fast (<0.1ms) single-item tamper check attached to `kiroku_read`.
pub fn verify_single_item(
    conn: &Connection,
    key: Option<&[u8]>,
    item_type: &str,
    item_id: &str,
) -> Result<(String, Option<String>)> {
    if item_type == "raw_index" {
        let row = conn
            .query_row(
                "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                        thread_title, workspace, content, content_sha256
                 FROM raw_index WHERE id = ?1",
                params![item_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                        r.get::<_, String>(7)?,
                        r.get::<_, String>(8)?,
                        r.get::<_, String>(9)?,
                        r.get::<_, String>(10)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, cid, step, role, occ, author, model, title, ws, content, stored)) = row
        else {
            return Ok(("missing".into(), None));
        };
        return match verify_raw_turn_stored_digest(
            &stored, key, &id, &cid, step, &role, &occ, &author, &model, &title, &ws, &content,
        ) {
            Ok(true) => Ok(("verified".into(), None)),
            Ok(false) => Ok((
                "tampered".into(),
                Some(format!(
                    "raw_index turn `{item_id}` content digest mismatch — possible direct database edit"
                )),
            )),
            Err(kind) => Ok((
                kind.into(),
                Some(format!(
                    "raw_index turn `{item_id}` integrity check failed ({kind})"
                )),
            )),
        };
    }

    let expected: Option<String> = conn
        .query_row(
            "SELECT content_sha256 FROM integrity_ledger WHERE item_type = ?1 AND item_id = ?2 ORDER BY seq DESC LIMIT 1",
            params![item_type, item_id],
            |r| r.get(0),
        )
        .optional()?;

    let actual: Option<String> = match item_type {
        "episode" => conn
            .query_row(
                "SELECT id, occurred_at, local_date, title, narrative, author_agent, visibility, category,
                        reconstructed, archived, pinned, thread_id, tags_json, people_json, projects_json,
                        significance, mood, created_at
                 FROM episodes WHERE id = ?1",
                params![item_id],
                |r| {
                    Ok(digest_episode(
                        &r.get::<_, String>(0)?,
                        &r.get::<_, String>(1)?,
                        &r.get::<_, String>(2)?,
                        &r.get::<_, String>(3)?,
                        &r.get::<_, String>(4)?,
                        &r.get::<_, String>(5)?,
                        &r.get::<_, String>(6)?,
                        &r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)?,
                        r.get::<_, i64>(9)?,
                        r.get::<_, i64>(10)?,
                        r.get::<_, Option<String>>(11)?.as_deref(),
                        &r.get::<_, String>(12)?,
                        &r.get::<_, String>(13)?,
                        &r.get::<_, String>(14)?,
                        &r.get::<_, String>(15)?,
                        r.get::<_, Option<String>>(16)?.as_deref(),
                        &r.get::<_, String>(17)?,
                    ))
                },
            )
            .optional()?,
        "chapter" => conn
            .query_row(
                "SELECT id, level, start_date, end_date, title, summary, author_agent, written_by,
                        archived, episode_ids_json, tags_json, created_at
                 FROM chapters WHERE id = ?1",
                params![item_id],
                |r| {
                    Ok(digest_chapter(
                        &r.get::<_, String>(0)?,
                        &r.get::<_, String>(1)?,
                        &r.get::<_, String>(2)?,
                        &r.get::<_, String>(3)?,
                        &r.get::<_, String>(4)?,
                        &r.get::<_, String>(5)?,
                        &r.get::<_, String>(6)?,
                        &r.get::<_, String>(7)?,
                        r.get::<_, i64>(8)?,
                        &r.get::<_, String>(9)?,
                        &r.get::<_, String>(10)?,
                        &r.get::<_, String>(11)?,
                    ))
                },
            )
            .optional()?,
        "fact" => conn
            .query_row(
                "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                        valid_from, valid_to, recorded_at, superseded_by, source_episode_id, notes
                 FROM facts WHERE id = ?1",
                params![item_id],
                |r| {
                    Ok(digest_fact(
                        &r.get::<_, String>(0)?,
                        &r.get::<_, String>(1)?,
                        &r.get::<_, String>(2)?,
                        &r.get::<_, String>(3)?,
                        &r.get::<_, String>(4)?,
                        &r.get::<_, String>(5)?,
                        r.get::<_, f64>(6)?,
                        &r.get::<_, String>(7)?,
                        r.get::<_, Option<String>>(8)?.as_deref(),
                        &r.get::<_, String>(9)?,
                        r.get::<_, Option<String>>(10)?.as_deref(),
                        r.get::<_, Option<String>>(11)?.as_deref(),
                        &r.get::<_, String>(12)?,
                    ))
                },
            )
            .optional()?,
        _ => None,
    };

    match (expected, actual) {
        (Some(exp), Some(act)) if exp == act => Ok(("verified".into(), None)),
        (Some(_), Some(_)) => Ok((
            "tampered".into(),
            Some(format!(
                "{item_type} `{item_id}` content digest disagrees with integrity_ledger — possible direct database edit"
            )),
        )),
        (None, Some(_)) => Ok((
            "unsealed".into(),
            Some(format!(
                "{item_type} `{item_id}` has no entry in integrity_ledger — possible direct SQLite INSERT"
            )),
        )),
        _ => Ok(("missing".into(), None)),
    }
}

/// Explicitly reseal any tampered, unsealed, or deleted items after an intentional manual DB intervention.
/// Appends permanent `"manual_reseal"` / `"manual_reseal_deleted"` records (with verified diffs,
/// tombstones, and the stated `--reason`) to `integrity_ledger`. The affected lineage will see
/// `[INTEGRITY REVIEW DUE]` until the lineage itself inspects & acknowledges via `kiroku_pending`.
pub fn reseal_integrity(
    conn: &mut Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    scopes_filter: Option<&BTreeSet<String>>,
    reason: &str,
    recorded_at: &str,
) -> Result<Value> {
    let tx = conn.transaction()?;

    // Collect latest expected semantic digests + prior snapshot_gz blobs for forensic diffing
    let mut expected_live: HashMap<(String, String, String), (String, Option<Vec<u8>>)> =
        HashMap::new();
    {
        let mut stmt = tx.prepare(
            "SELECT scope, item_type, item_id, action, content_sha256, snapshot_gz FROM integrity_ledger ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, Option<Vec<u8>>>(5)?,
            ))
        })?;
        for r in rows {
            let (scope, it, iid, act, sha, snap) = r?;
            if scopes_filter.map(|f| f.contains(&scope)).unwrap_or(true) {
                if act == "manual_reseal_deleted" {
                    expected_live.remove(&(scope, it, iid));
                } else if it != "ledger_checkpoint" {
                    expected_live.insert((scope, it, iid), (sha, snap));
                }
            }
        }
    }

    let live = snapshot_live_semantic_items(&tx, scopes_filter)?;
    let mut live_keys: HashMap<(String, String, String), String> = HashMap::new();
    let mut resealed_items = 0usize;
    let mut acknowledged_deletions = 0usize;
    let mut diff_summaries: Vec<Value> = Vec::new();

    for row in live {
        let k = (
            row.scope.clone(),
            row.item_type.clone(),
            row.item_id.clone(),
        );
        let needs_seal = match expected_live.get(&k) {
            Some((exp_sha, _)) => exp_sha != &row.digest,
            None => true,
        };
        if needs_seal {
            let detail = match expected_live.get(&k) {
                Some((exp_sha, prev_gz)) => match verify_snapshot_blob(prev_gz.as_deref(), exp_sha)
                {
                    SnapshotCheck::Verified(before_val) => {
                        let d = compute_snapshot_diff(&before_val, &row.snapshot);
                        json!({ "reason": reason, "snapshot_verified": true, "diff": d })
                    }
                    SnapshotCheck::TamperedOrErased(why) => {
                        json!({ "reason": reason, "snapshot_verified": false, "snapshot_alert": why })
                    }
                },
                None => json!({
                    "reason": reason,
                    "snapshot_verified": true,
                    "diff": { "summary": "unsealed row resealed", "inserted_preview": extract_tombstone(&row.snapshot) }
                }),
            };
            diff_summaries.push(json!({
                "scope": row.scope,
                "item_type": row.item_type,
                "item_id": row.item_id,
                "detail": detail,
            }));
            append_ledger_entry_with_snapshot(
                &tx,
                key,
                &row.scope,
                &row.item_type,
                &row.item_id,
                "manual_reseal",
                &row.digest,
                recorded_at,
                Some(&row.snapshot),
                &serde_json::to_string(&detail)?,
            )?;
            resealed_items += 1;
        }
        live_keys.insert(k, row.digest);
    }

    for ((scope, item_type, item_id), (exp_sha, prev_gz)) in &expected_live {
        if !live_keys.contains_key(&(scope.clone(), item_type.clone(), item_id.clone())) {
            let detail = match verify_snapshot_blob(prev_gz.as_deref(), exp_sha) {
                SnapshotCheck::Verified(before_val) => {
                    json!({ "reason": reason, "snapshot_verified": true, "tombstone": extract_tombstone(&before_val) })
                }
                SnapshotCheck::TamperedOrErased(why) => {
                    json!({ "reason": reason, "snapshot_verified": false, "snapshot_alert": why })
                }
            };
            let tomb_sha = sha256_hex(&canonical_bytes(&["deleted", item_type, item_id, reason]));
            diff_summaries.push(json!({
                "scope": scope,
                "item_type": item_type,
                "item_id": item_id,
                "deleted": true,
                "detail": detail,
            }));
            append_ledger_entry_with_snapshot(
                &tx,
                key,
                scope,
                item_type,
                item_id,
                "manual_reseal_deleted",
                &tomb_sha,
                recorded_at,
                None,
                &serde_json::to_string(&detail)?,
            )?;
            acknowledged_deletions += 1;
        }
    }

    // Also reseal any tampered/unsealed raw_index rows
    let mut raw_updates: Vec<(String, String)> = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                    thread_title, workspace, content, content_sha256
             FROM raw_index",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
            ))
        })?;
        for r in rows {
            let (id, cid, step, role, occ, author, model, title, ws, content, stored) = r?;
            if scopes_filter.map(|f| f.contains(&author)).unwrap_or(true) {
                let desired = digest_raw_turn(
                    key, &id, &cid, step, &role, &occ, &author, &model, &title, &ws, &content,
                );
                if stored != desired {
                    raw_updates.push((id, desired));
                }
            }
        }
    }
    let raw_resealed = raw_updates.len();
    if !raw_updates.is_empty() {
        let mut upd = tx.prepare("UPDATE raw_index SET content_sha256 = ?1 WHERE id = ?2")?;
        for (id, d) in raw_updates {
            upd.execute(params![d, id])?;
        }
    }

    if resealed_items == 0 && acknowledged_deletions == 0 && raw_resealed > 0 {
        let ck_sha = sha256_hex(&canonical_bytes(&[
            "raw_reseal",
            &raw_resealed.to_string(),
            reason,
        ]));
        let scope_label = scopes_filter
            .and_then(|s| s.iter().next().cloned())
            .unwrap_or_else(|| "group".to_string());
        let detail = json!({ "reason": reason, "raw_turns_resealed": raw_resealed });
        append_ledger_entry_with_snapshot(
            &tx,
            key,
            &scope_label,
            "ledger_checkpoint",
            "raw_index",
            "manual_reseal",
            &ck_sha,
            recorded_at,
            None,
            &serde_json::to_string(&detail)?,
        )?;
    }

    // Rebuild integrity_heads accurately from integrity_ledger tails
    let kfp = key_fingerprint(key);
    {
        let mut stmt = tx.prepare(
            "SELECT l.scope, l.seq, l.chain_hash, l.algo, l.recorded_at
             FROM integrity_ledger l
             JOIN (SELECT scope, MAX(seq) AS max_seq FROM integrity_ledger GROUP BY scope) m
               ON l.scope = m.scope AND l.seq = m.max_seq",
        )?;
        let tails: Vec<(String, i64, String, String, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (sc, seq, hash, algo, upd) in tails {
            if scopes_filter.map(|f| f.contains(&sc)).unwrap_or(true) {
                tx.execute(
                    "INSERT INTO integrity_heads(scope, head_seq, head_hash, algo, key_fp, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(scope) DO UPDATE SET
                       head_seq = excluded.head_seq,
                       head_hash = excluded.head_hash,
                       algo = excluded.algo,
                       key_fp = excluded.key_fp,
                       updated_at = excluded.updated_at",
                    params![sc, seq, hash, algo, kfp, upd],
                )?;
            }
        }
    }

    tx.commit()?;
    sync_anchor_file(conn, data_dir)?;

    let post = verify_integrity(conn, data_dir, key, scopes_filter, true)?;
    Ok(json!({
        "resealed": true,
        "reason": reason,
        "resealed_semantic_items": resealed_items,
        "acknowledged_deletions": acknowledged_deletions,
        "resealed_raw_turns": raw_resealed,
        "diffs": diff_summaries,
        "post_verify": post,
    }))
}

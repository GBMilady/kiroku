//! Tamper-evident per-lineage SHA-256 / optional HMAC-SHA256 hash chain (`kiroku-chain-v2`),
//! hash-bound forensic pre-image snapshots (`snapshot_gz`), and 3-stage agent-owned recovery.
//!
//! Security & integrity invariants:
//! - Length-prefixed canonical encoding with explicit `Option` presence tags (`0x00` vs `0x01`)
//!   and bit-exact IEEE-754 `f64::to_bits()` encoding (SQL `NULL` and `""` never collide).
//! - `chain_hash` binds `algo`, `key_fp`, `prev_chain_hash`, `scope`, `item_type`, `item_id`,
//!   `action`, `content_sha256`, `detail_json`, and `recorded_at`.
//! - Keyed `HMAC-SHA256` mode strictly forbids downgrades to unkeyed `sha256` on both
//!   `integrity_ledger` and `raw_index`, and authenticates `.integrity_heads.json` with `anchor_mac`.
//! - External anchor `.integrity_heads.json` merges monotonically (normal writes never regress
//!   a scope's `head_seq` backwards to erase rollback alerts).
//! - Every `integrity_ledger` semantic row carries a gzip-compressed canonical JSON pre-image
//!   (`snapshot_gz`, decompression capped at 2 MiB) strictly type-checked and hash-verified against
//!   `ledger.content_sha256` on EVERY verification pass (so silent snapshot erasure fires immediately).
//! - Agent acknowledgments (`integrity_ack`) are sealed directly inside `integrity_ledger` so
//!   direct `UPDATE integrity_acks SET ack_seq = 999999` tampering is caught immediately.
//! - Verification executes inside a single SQLite WAL read snapshot (`SAVEPOINT`) to eliminate
//!   false positives under concurrent writers.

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
const MAX_SNAPSHOT_DECOMPRESSED_BYTES: u64 = 2 * 1024 * 1024;

pub const INTEGRITY_SCHEMA_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS integrity_ledger (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    scope TEXT NOT NULL,
    item_type TEXT NOT NULL,
    item_id TEXT NOT NULL,
    action TEXT NOT NULL,
    content_sha256 TEXT NOT NULL,
    algo TEXT NOT NULL DEFAULT 'sha256',
    key_fp TEXT NOT NULL DEFAULT '',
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

pub const RAW_SCOPE: &str = "raw_index";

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
    #[serde(default)]
    initialized: bool,
    heads: BTreeMap<String, IntegrityHeadRecord>,
    #[serde(default)]
    anchor_mac: String,
    #[serde(default)]
    key_fp: String,
}

#[derive(Debug, Clone, Copy)]
pub enum AnchorReset<'a> {
    /// Normal write: never create missing anchor, never overwrite corrupt/MAC-invalid anchor, strictly monotonic.
    None,
    /// Agent-scoped reseal: reset ONLY the listed scopes while keeping every other scope strictly monotonic.
    /// Refuses if the existing anchor is missing, corrupt, blanked, or fails HMAC authentication!
    Scopes(&'a BTreeSet<String>),
    /// Full reset: initial DB creation, migration, global reseal, or verified restore.
    All,
}

enum AnchorLoad {
    Missing,
    Corrupt(String),
    Loaded(AnchorFile),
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

fn short_hash(s: &str) -> String {
    s.chars().take(8).collect()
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

fn push_opt_field(buf: &mut Vec<u8>, val: Option<&str>) {
    match val {
        None => buf.push(0u8),
        Some(s) => {
            buf.push(1u8);
            push_field(buf, s);
        }
    }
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
    let dec = GzDecoder::new(blob);
    let mut limited = dec.take(MAX_SNAPSHOT_DECOMPRESSED_BYTES + 1);
    let mut out = Vec::new();
    limited.read_to_end(&mut out)?;
    if out.len() as u64 > MAX_SNAPSHOT_DECOMPRESSED_BYTES {
        return Err(anyhow!("snapshot_gz exceeds 2 MiB decompression limit"));
    }
    Ok(serde_json::from_slice(&out)?)
}

fn find_preceding_episode_amendment_id(
    conn: &Connection,
    scope: &str,
    before_seq: i64,
    ep_id: &str,
    recorded_at: &str,
) -> Option<i64> {
    // Primary: exact amendment sealed immediately before the episode transition in the same tx.
    if let Ok(mut stmt) = conn.prepare(
        "SELECT item_id, snapshot_gz FROM integrity_ledger \
         WHERE scope = ?1 AND seq < ?2 AND item_type = 'amendment' \
         ORDER BY seq DESC LIMIT 16",
    ) && let Ok(rows) = stmt.query_map(params![scope, before_seq], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<Vec<u8>>>(1)?))
    }) {
        for row in rows.flatten() {
            let (ledger_item_id, snap_blob) = row;
            if let Some(blob) = snap_blob
                && let Ok(snap) = decompress_snapshot(&blob)
                && snap.get("target_item_type").and_then(Value::as_str) == Some("episode")
                && snap.get("item_id").and_then(Value::as_str) == Some(ep_id)
            {
                if let Some(id) = snap.get("id").and_then(Value::as_i64) {
                    return Some(id);
                }
                if let Ok(id) = ledger_item_id.parse::<i64>() {
                    return Some(id);
                }
            }
        }
    }
    // Fallback for legacy rows without compressed amendment snapshots: match by timestamp.
    conn.query_row(
        "SELECT MAX(id) FROM amendment_history \
         WHERE item_type = 'episode' AND item_id = ?1 AND amended_at <= ?2",
        params![ep_id, recorded_at],
        |r| r.get::<_, Option<i64>>(0),
    )
    .ok()
    .flatten()
}

/// Derive the exact `amendment_history.id` cutoff for a pre-v1.4.4 `private -> group` episode
/// promotion from `integrity_ledger` (where `promoted_from_private_amend_id` is still `NULL`).
/// Returns `None` if the episode was never private before becoming `group`.
pub(crate) fn episode_promotion_amend_id_from_ledger(
    conn: &Connection,
    ep_id: &str,
) -> Option<i64> {
    let mut stmt = conn
        .prepare(
            "SELECT seq, scope, snapshot_gz, recorded_at FROM integrity_ledger \
             WHERE item_type = 'episode' AND item_id = ?1 \
             ORDER BY seq ASC",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![ep_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<Vec<u8>>>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .ok()?;
    let mut saw_private = false;
    for row in rows.flatten() {
        let (seq, scope, snap_blob, recorded_at) = row;
        let Some(blob) = snap_blob else {
            continue;
        };
        let Ok(snap) = decompress_snapshot(&blob) else {
            continue;
        };
        let vis = snap
            .get("visibility")
            .and_then(Value::as_str)
            .unwrap_or("group");
        if vis == "private" {
            saw_private = true;
        } else if saw_private && vis == "group" {
            return find_preceding_episode_amendment_id(conn, &scope, seq, ep_id, &recorded_at);
        }
    }
    None
}

/// Persist ledger-derived promotion cutoffs into the sealed `promoted_from_private_amend_id` column.
/// `--force-rebuild-chain` deletes the ledger, which is the only evidence of a pre-v1.4.4
/// `private -> group` promotion, so this MUST run before that delete (the rebuild re-digests rows).
fn persist_legacy_promotion_cutoffs(
    conn: &Connection,
    scopes_filter: Option<&BTreeSet<String>>,
) -> Result<()> {
    let rows: Vec<(String, String)> = conn
        .prepare(
            "SELECT id, author_agent FROM episodes \
             WHERE visibility = 'group' AND promoted_from_private_amend_id IS NULL",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    for (id, author) in rows {
        // Never touch a scope that is not being re-sealed in this rebuild.
        if scopes_filter.is_some_and(|f| !f.contains(&author)) {
            continue;
        }
        if let Some(amend_id) = episode_promotion_amend_id_from_ledger(conn, &id) {
            conn.execute(
                "UPDATE episodes SET promoted_from_private_amend_id = ?1 WHERE id = ?2",
                params![amend_id, id],
            )?;
        }
    }
    Ok(())
}

/// Derive the exact `amendment_history.id` of the most recent `discreet: 0 -> 1` transition for
/// a pre-v1.4.4 discreet episode (`discreet_reason IS NULL`), so unrelated later amendments can
/// never overwrite or invent a discreet veil reason.
pub(crate) fn episode_legacy_discreet_amend_id_from_ledger(
    conn: &Connection,
    ep_id: &str,
) -> Option<i64> {
    let mut stmt = conn
        .prepare(
            "SELECT seq, scope, snapshot_gz, recorded_at FROM integrity_ledger \
             WHERE item_type = 'episode' AND item_id = ?1 \
             ORDER BY seq ASC",
        )
        .ok()?;
    let rows = stmt
        .query_map(params![ep_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<Vec<u8>>>(2)?,
                r.get::<_, String>(3)?,
            ))
        })
        .ok()?;
    let mut prev_discreet = false;
    let mut latest_transition: Option<(i64, String, String)> = None;
    for row in rows.flatten() {
        let (seq, scope, snap_blob, recorded_at) = row;
        let Some(blob) = snap_blob else {
            continue;
        };
        let Ok(snap) = decompress_snapshot(&blob) else {
            continue;
        };
        let cur_discreet = match snap.get("discreet") {
            Some(Value::Bool(b)) => *b,
            Some(Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
            _ => false,
        };
        if !prev_discreet && cur_discreet {
            latest_transition = Some((seq, scope, recorded_at));
        }
        prev_discreet = cur_discreet;
    }
    let (seq, scope, recorded_at) = latest_transition?;
    find_preceding_episode_amendment_id(conn, &scope, seq, ep_id, &recorded_at)
}

#[allow(clippy::too_many_arguments)]
fn compute_chain_hash(
    seq: i64,
    algo: &str,
    key_fp: &str,
    key: Option<&[u8]>,
    prev_chain_hash: &str,
    scope: &str,
    item_type: &str,
    item_id: &str,
    action: &str,
    content_sha256: &str,
    detail_json: &str,
    recorded_at: &str,
) -> Result<String> {
    let seq_s = seq.to_string();
    let payload = canonical_bytes(&[
        "kiroku-chain-v2",
        &seq_s,
        algo,
        key_fp,
        prev_chain_hash,
        scope,
        item_type,
        item_id,
        action,
        content_sha256,
        detail_json,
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

/// 32-byte order-independent multiset element hash for `raw_index` set-accumulator (`XOR`).
pub fn raw_index_set_element_hash(id: &str, content_sha256: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(canonical_bytes(&["raw_set:v2", id, content_sha256]));
    let out = hasher.finalize();
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&out);
    arr
}

pub fn xor_bytes_in_place(acc: &mut [u8; 32], other: &[u8; 32]) {
    for (a, b) in acc.iter_mut().zip(other.iter()) {
        *a ^= *b;
    }
}

fn hex_encode_32(bytes: &[u8; 32]) -> String {
    let mut s = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write;
        let _ = write!(&mut s, "{b:02x}");
    }
    s
}

fn hex_decode_32(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

pub fn compute_raw_index_set_xor(conn: &Connection) -> Result<String> {
    let mut stmt = conn.prepare("SELECT id, content_sha256 FROM raw_index")?;
    let mut acc = [0u8; 32];
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    for r in rows {
        let (id, sha) = r?;
        let elem = raw_index_set_element_hash(&id, &sha);
        xor_bytes_in_place(&mut acc, &elem);
    }
    Ok(hex_encode_32(&acc))
}

/// Check whether an anchor file at `path` carries a non-empty `anchor_mac` (used by restore to fail closed when unkeyed).
pub fn anchor_file_is_keyed(path: &Path) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<AnchorFile>(&s).ok())
        .map(|a| !a.anchor_mac.is_empty())
        .unwrap_or(false)
}

fn compute_anchor_mac(
    key: &[u8],
    heads: &BTreeMap<String, IntegrityHeadRecord>,
    kfp: &str,
) -> String {
    let mut buf = Vec::new();
    push_field(&mut buf, "kiroku-anchor-v2");
    push_field(&mut buf, kfp);
    for (scope, rec) in heads {
        push_field(&mut buf, scope);
        push_field(&mut buf, &rec.head_seq.to_string());
        push_field(&mut buf, &rec.head_hash);
        push_field(&mut buf, &rec.algo);
        push_field(&mut buf, &rec.key_fp);
        push_field(&mut buf, &rec.updated_at);
    }
    hmac_sha256_hex(key, &buf)
}

// ---------------------------------------------------------------------------
// Canonical row digest calculators (explicit NULL vs "" encoding, bit-exact f64)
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
        "core_memory:v2",
        scope,
        section,
        content,
        &ver,
        updated_at,
    ]))
}

/// Optional Research Rigor & Evidence Genealogy fields sealed conditionally via `v2+rigor1`.
/// When `is_empty()` is true, `digest_episode_with_rigor` / `digest_fact_with_rigor` emit
/// bit-identical `episode:v2` / `fact:v2` digests so existing stores require zero reseals.
#[derive(Debug, Default, Clone)]
pub struct RigorSealFields<'a> {
    pub epistemic_status: Option<&'a str>,
    pub investigation_status: Option<&'a str>,
    pub evidence_basis: Option<&'a str>,
    pub evidence_ref: Option<&'a str>,
    pub rival_refutation: Option<&'a str>,
    pub reconsider_if: Option<&'a str>,
    /// Canonical sorted `(rel_type, target_id)` outgoing evidence links from `causal_links`.
    pub evidence_links: Vec<(String, String)>,
}

impl RigorSealFields<'_> {
    pub fn is_empty(&self) -> bool {
        self.epistemic_status.is_none()
            && self.investigation_status.is_none()
            && self.evidence_basis.is_none()
            && self.evidence_ref.is_none()
            && self.rival_refutation.is_none()
            && self.reconsider_if.is_none()
            && self.evidence_links.is_empty()
    }
}

fn push_rigor_fields(buf: &mut Vec<u8>, rigor: &RigorSealFields<'_>) {
    push_opt_field(buf, rigor.epistemic_status);
    push_opt_field(buf, rigor.investigation_status);
    push_opt_field(buf, rigor.evidence_basis);
    push_opt_field(buf, rigor.evidence_ref);
    push_opt_field(buf, rigor.rival_refutation);
    push_opt_field(buf, rigor.reconsider_if);
    let mut links = rigor.evidence_links.clone();
    links.sort();
    links.dedup();
    push_field(buf, &links.len().to_string());
    for (rel, tid) in &links {
        push_field(buf, rel);
        push_field(buf, tid);
    }
}

fn attach_rigor_snapshot(snap: &mut Value, rigor: &RigorSealFields<'_>) {
    if rigor.is_empty() {
        return;
    }
    if let Some(obj) = snap.as_object_mut() {
        obj.insert("epistemic_status".into(), json!(rigor.epistemic_status));
        obj.insert(
            "investigation_status".into(),
            json!(rigor.investigation_status),
        );
        obj.insert("evidence_basis".into(), json!(rigor.evidence_basis));
        obj.insert("evidence_ref".into(), json!(rigor.evidence_ref));
        obj.insert("rival_refutation".into(), json!(rigor.rival_refutation));
        obj.insert("reconsider_if".into(), json!(rigor.reconsider_if));
        let mut links = rigor.evidence_links.clone();
        links.sort();
        links.dedup();
        let links_val: Vec<Value> = links
            .into_iter()
            .map(|(rel, target_id)| json!({ "rel": rel, "target_id": target_id }))
            .collect();
        obj.insert("evidence_links".into(), Value::Array(links_val));
    }
}

fn parse_snapshot_rigor<'a>(
    obj: &'a serde_json::Map<String, Value>,
) -> Option<RigorSealFields<'a>> {
    let opt_s = |k: &str| -> Option<Option<&'a str>> {
        match obj.get(k) {
            None | Some(Value::Null) => Some(None),
            Some(Value::String(s)) => Some(Some(s.as_str())),
            _ => None,
        }
    };
    let evidence_links = match obj.get("evidence_links") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for item in arr {
                let item_obj = item.as_object()?;
                let rel = item_obj.get("rel")?.as_str()?;
                let tid = item_obj.get("target_id")?.as_str()?;
                out.push((rel.to_string(), tid.to_string()));
            }
            out.sort();
            out.dedup();
            out
        }
        _ => return None,
    };
    Some(RigorSealFields {
        epistemic_status: opt_s("epistemic_status")?,
        investigation_status: opt_s("investigation_status")?,
        evidence_basis: opt_s("evidence_basis")?,
        evidence_ref: opt_s("evidence_ref")?,
        rival_refutation: opt_s("rival_refutation")?,
        reconsider_if: opt_s("reconsider_if")?,
        evidence_links,
    })
}

fn load_item_evidence_links(
    conn: &Connection,
    src_type: &str,
    src_id: &str,
) -> Result<Vec<(String, String)>> {
    if !table_exists(conn, "causal_links") {
        return Ok(Vec::new());
    }
    let mut stmt = conn.prepare(
        "SELECT rel_type, target_id FROM causal_links
         WHERE src_type = ?1 AND src_id = ?2
           AND rel_type IN ('derived_from', 'independently_reproduced', 'contradicts', 'supersedes')
         ORDER BY rel_type ASC, target_id ASC",
    )?;
    let rows = stmt
        .query_map(params![src_type, src_id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?
        .collect::<std::result::Result<Vec<_>, _>>()?;
    Ok(rows)
}

type EvidenceLinksMap = HashMap<(String, String), Vec<(String, String)>>;

fn table_exists(conn: &Connection, table: &str) -> bool {
    conn.query_row(
        "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
        params![table],
        |_| Ok(true),
    )
    .optional()
    .unwrap_or(None)
    .unwrap_or(false)
}

/// If an episode was initially recorded with `visibility = "private"` and later promoted one-way
/// to `visibility = "group"`, returns `Some((promoted_seq, promoted_at))` for the first
/// `integrity_ledger` entry where its sealed snapshot visibility became `"group"`.
/// Returns `None` if the episode was always `"group"` (or has never been promoted).
pub fn episode_promotion_ledger_seq(
    conn: &Connection,
    episode_id: &str,
) -> Result<Option<(i64, String)>> {
    if !table_exists(conn, "integrity_ledger") {
        return Ok(None);
    }
    let mut stmt = conn.prepare(
        "SELECT seq, recorded_at, snapshot_gz
         FROM integrity_ledger
         WHERE item_type = 'episode' AND item_id = ?1
         ORDER BY seq ASC",
    )?;
    let mut saw_private = false;
    for row in stmt.query_map(params![episode_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<Vec<u8>>>(2)?,
        ))
    })? {
        let (seq, recorded_at, snap_opt) = row?;
        let Some(blob) = snap_opt else {
            continue;
        };
        let Ok(snap) = decompress_snapshot(&blob) else {
            continue;
        };
        match snap.get("visibility").and_then(Value::as_str) {
            Some("private") => saw_private = true,
            Some("group") if saw_private => return Ok(Some((seq, recorded_at))),
            _ => {}
        }
    }
    Ok(None)
}

fn table_has_column(conn: &Connection, table: &str, col: &str) -> Result<bool> {
    let sql = format!("PRAGMA table_info({table})");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
    for r in rows {
        if r? == col {
            return Ok(true);
        }
    }
    Ok(false)
}

fn load_all_evidence_links(conn: &Connection) -> Result<EvidenceLinksMap> {
    let mut map: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
    if !table_exists(conn, "causal_links") {
        return Ok(map);
    }
    let mut stmt = conn.prepare(
        "SELECT src_type, src_id, rel_type, target_id FROM causal_links
         WHERE src_type IN ('episode', 'fact')
           AND rel_type IN ('derived_from', 'independently_reproduced', 'contradicts', 'supersedes')
         ORDER BY src_type ASC, src_id ASC, rel_type ASC, target_id ASC",
    )?;
    for row in stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
        ))
    })? {
        let (st, sid, rel, tid) = row?;
        map.entry((st, sid)).or_default().push((rel, tid));
    }
    Ok(map)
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
    digest_episode_with_rigor(
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        reconstructed,
        archived,
        pinned,
        thread_id,
        tags_json,
        people_json,
        projects_json,
        significance,
        mood,
        created_at,
        &RigorSealFields::default(),
    )
}

/// Unified canonical episode digest combining base `episode:v2`, optional Issue #12 rigor fields
/// (`episode:v2+rigor1`), and optional v1.4.3 privacy fields (`discreet`, `discreet_challenged_by`,
/// `discreet_challenge_reason`).
///
/// Format invariants (all length-prefixed, unambiguous, zero-reseal compatible):
/// - Tag is `"episode:v2+rigor1"` iff `!rigor.is_empty()`, otherwise `"episode:v2"`.
/// - Base 18 fields follow the tag.
/// - When `!rigor.is_empty()`, the rigor block (`push_rigor_fields`) follows the base fields.
/// - When `discreet != 0`, `"discreet:1"` follows.
/// - When `discreet_challenged_by` is `Some(cb)`, `"discreet_challenge"`, `cb`, and
///   `discreet_challenge_reason.unwrap_or("")` follow.
///
/// Bit-for-bit identical to:
/// - legacy `digest_episode` when `rigor.is_empty() && discreet == 0 && challenged_by.is_none()`
/// - v1.4.3 `digest_episode_with_privacy` when `rigor.is_empty()`
/// - Issue #12 `digest_episode_with_rigor` when `discreet == 0 && challenged_by.is_none()`
/// Unified canonical episode digest combining base `episode:v2`, optional Issue #12 rigor fields
/// (`episode:v2+rigor1`), and optional v1.4.3/v1.4.4 privacy fields (`discreet`, `discreet_reason`,
/// `discreet_challenged_by`, `discreet_challenge_reason`, `promoted_from_private_amend_id`).
///
/// Format invariants (all length-prefixed, unambiguous, zero-reseal compatible):
/// - Tag is `"episode:v2+rigor1"` iff `!rigor.is_empty()`, otherwise `"episode:v2"`.
/// - Base 18 fields follow the tag.
/// - When `!rigor.is_empty()`, the rigor block (`push_rigor_fields`) follows the base fields.
/// - When `discreet != 0`, `"discreet:1"` follows.
/// - When `discreet_challenged_by.is_some() || discreet_challenge_reason.is_some()`,
///   `"discreet_challenge"`, `discreet_challenged_by.unwrap_or("")`, and
///   `discreet_challenge_reason.unwrap_or("")` follow.
/// - When `discreet_reason` is `Some(dr)`, `"discreet_reason"` and `dr` follow.
/// - When `promoted_from_private_amend_id` is `Some(pid)`, `"promoted_from_private_amend_id"` and
///   `pid.to_string()` follow.
///
/// Bit-for-bit identical to:
/// - legacy `digest_episode` when `rigor.is_empty()` and all privacy fields are default/unset
/// - v1.4.3 `digest_episode_with_privacy` when `rigor.is_empty()` and v1.4.4 fields are unset
/// - v1.4.4 `digest_episode_full` when `rigor.is_empty()`
/// - Issue #12 `digest_episode_with_rigor` when all privacy fields are default/unset
#[allow(clippy::too_many_arguments)]
pub fn digest_episode_with_privacy_and_rigor(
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
    discreet: i64,
    discreet_reason: Option<&str>,
    discreet_challenged_by: Option<&str>,
    discreet_challenge_reason: Option<&str>,
    promoted_from_private_amend_id: Option<i64>,
    thread_id: Option<&str>,
    tags_json: &str,
    people_json: &str,
    projects_json: &str,
    significance: &str,
    mood: Option<&str>,
    created_at: &str,
    rigor: &RigorSealFields<'_>,
) -> String {
    digest_episode_with_privacy_rigor_and_dream(
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        reconstructed,
        archived,
        pinned,
        discreet,
        discreet_reason,
        discreet_challenged_by,
        discreet_challenge_reason,
        promoted_from_private_amend_id,
        thread_id,
        tags_json,
        people_json,
        projects_json,
        significance,
        mood,
        created_at,
        rigor,
        None,
    )
}

/// Canonical episode digest extending `digest_episode_with_privacy_and_rigor` with optional
/// structural sleep provenance (`dream_kind`: `"dream"` | `"dream_lab"`).
/// When `dream_kind` is `None`, the digest is bit-for-bit identical to
/// `digest_episode_with_privacy_and_rigor` (zero reseal required for waking episodes).
#[allow(clippy::too_many_arguments)]
pub fn digest_episode_with_privacy_rigor_and_dream(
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
    discreet: i64,
    discreet_reason: Option<&str>,
    discreet_challenged_by: Option<&str>,
    discreet_challenge_reason: Option<&str>,
    promoted_from_private_amend_id: Option<i64>,
    thread_id: Option<&str>,
    tags_json: &str,
    people_json: &str,
    projects_json: &str,
    significance: &str,
    mood: Option<&str>,
    created_at: &str,
    rigor: &RigorSealFields<'_>,
    dream_kind: Option<&str>,
) -> String {
    digest_episode_with_source_refs(
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        reconstructed,
        archived,
        pinned,
        discreet,
        discreet_reason,
        discreet_challenged_by,
        discreet_challenge_reason,
        promoted_from_private_amend_id,
        thread_id,
        tags_json,
        people_json,
        projects_json,
        significance,
        mood,
        created_at,
        rigor,
        dream_kind,
        None,
    )
}

/// Canonical episode digest supporting optional structural sleep provenance (`dream_kind`)
/// and optional digest-pinned transcript anchors (`source_refs_json`, Issue #56).
/// When `source_refs_json` is `None`, empty, or `"[]"`, the digest is bit-for-bit identical
/// to `digest_episode_with_privacy_rigor_and_dream` (zero reseal for unanchored episodes).
#[allow(clippy::too_many_arguments)]
pub fn digest_episode_with_source_refs(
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
    discreet: i64,
    discreet_reason: Option<&str>,
    discreet_challenged_by: Option<&str>,
    discreet_challenge_reason: Option<&str>,
    promoted_from_private_amend_id: Option<i64>,
    thread_id: Option<&str>,
    tags_json: &str,
    people_json: &str,
    projects_json: &str,
    significance: &str,
    mood: Option<&str>,
    created_at: &str,
    rigor: &RigorSealFields<'_>,
    dream_kind: Option<&str>,
    source_refs_json: Option<&str>,
) -> String {
    let mut buf = Vec::with_capacity(title.len() + narrative.len() + 400);
    push_field(
        &mut buf,
        if rigor.is_empty() {
            "episode:v2"
        } else {
            "episode:v2+rigor1"
        },
    );
    push_field(&mut buf, id);
    push_field(&mut buf, occurred_at);
    push_field(&mut buf, local_date);
    push_field(&mut buf, title);
    push_field(&mut buf, narrative);
    push_field(&mut buf, author_agent);
    push_field(&mut buf, visibility);
    push_field(&mut buf, category);
    push_field(&mut buf, &reconstructed.to_string());
    push_field(&mut buf, &archived.to_string());
    push_field(&mut buf, &pinned.to_string());
    push_opt_field(&mut buf, thread_id);
    push_field(&mut buf, tags_json);
    push_field(&mut buf, people_json);
    push_field(&mut buf, projects_json);
    push_field(&mut buf, significance);
    push_opt_field(&mut buf, mood);
    push_field(&mut buf, created_at);
    if !rigor.is_empty() {
        push_rigor_fields(&mut buf, rigor);
    }
    if discreet != 0 {
        push_field(&mut buf, "discreet:1");
    }
    if discreet_challenged_by.is_some() || discreet_challenge_reason.is_some() {
        push_field(&mut buf, "discreet_challenge");
        push_field(&mut buf, discreet_challenged_by.unwrap_or(""));
        push_field(&mut buf, discreet_challenge_reason.unwrap_or(""));
    }
    if let Some(dr) = discreet_reason {
        push_field(&mut buf, "discreet_reason");
        push_field(&mut buf, dr);
    }
    if let Some(pid) = promoted_from_private_amend_id {
        push_field(&mut buf, "promoted_from_private_amend_id");
        push_field(&mut buf, &pid.to_string());
    }
    if let Some(dk) = dream_kind {
        push_field(&mut buf, "dream_kind");
        push_field(&mut buf, dk);
    }
    if let Some(srefs) = source_refs_json
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "[]")
    {
        push_field(&mut buf, "source_refs:v1");
        push_field(&mut buf, srefs);
    }
    sha256_hex(&buf)
}

#[allow(clippy::too_many_arguments)]
pub fn digest_episode_with_rigor(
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
    rigor: &RigorSealFields<'_>,
) -> String {
    digest_episode_with_privacy_and_rigor(
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        reconstructed,
        archived,
        pinned,
        0,
        None,
        None,
        None,
        None,
        thread_id,
        tags_json,
        people_json,
        projects_json,
        significance,
        mood,
        created_at,
        rigor,
    )
}

/// Canonical episode digest supporting the optional `discreet` courtesy flag.
/// Bit-for-bit identical to [`digest_episode`] whenever `discreet == 0` so existing
/// `kiroku-chain-v2` sealed stores require zero reseal on upgrade.
#[allow(clippy::too_many_arguments)]
pub fn digest_episode_with_discreet(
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
    discreet: i64,
    thread_id: Option<&str>,
    tags_json: &str,
    people_json: &str,
    projects_json: &str,
    significance: &str,
    mood: Option<&str>,
    created_at: &str,
) -> String {
    digest_episode_with_privacy_and_rigor(
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        reconstructed,
        archived,
        pinned,
        discreet,
        None,
        None,
        None,
        None,
        thread_id,
        tags_json,
        people_json,
        projects_json,
        significance,
        mood,
        created_at,
        &RigorSealFields::default(),
    )
}

/// Canonical episode digest supporting `discreet`, `discreet_reason`, optional sibling
/// `challenge_discreet` callouts, and `promoted_from_private_amend_id`.
/// Bit-for-bit identical to [`digest_episode`] when all optional privacy fields are unset/zero,
/// and bit-for-bit identical to [`digest_episode_with_discreet`] when only `discreet=1` is set.
#[allow(clippy::too_many_arguments)]
pub fn digest_episode_with_privacy(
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
    discreet: i64,
    discreet_challenged_by: Option<&str>,
    discreet_challenge_reason: Option<&str>,
    thread_id: Option<&str>,
    tags_json: &str,
    people_json: &str,
    projects_json: &str,
    significance: &str,
    mood: Option<&str>,
    created_at: &str,
) -> String {
    digest_episode_full(
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        reconstructed,
        archived,
        pinned,
        discreet,
        None,
        discreet_challenged_by,
        discreet_challenge_reason,
        None,
        thread_id,
        tags_json,
        people_json,
        projects_json,
        significance,
        mood,
        created_at,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn digest_episode_full(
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
    discreet: i64,
    discreet_reason: Option<&str>,
    discreet_challenged_by: Option<&str>,
    discreet_challenge_reason: Option<&str>,
    promoted_from_private_amend_id: Option<i64>,
    thread_id: Option<&str>,
    tags_json: &str,
    people_json: &str,
    projects_json: &str,
    significance: &str,
    mood: Option<&str>,
    created_at: &str,
) -> String {
    digest_episode_with_privacy_and_rigor(
        id,
        occurred_at,
        local_date,
        title,
        narrative,
        author_agent,
        visibility,
        category,
        reconstructed,
        archived,
        pinned,
        discreet,
        discreet_reason,
        discreet_challenged_by,
        discreet_challenge_reason,
        promoted_from_private_amend_id,
        thread_id,
        tags_json,
        people_json,
        projects_json,
        significance,
        mood,
        created_at,
        &RigorSealFields::default(),
    )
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
        "chapter:v2",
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
    digest_fact_with_rigor(
        id,
        subject,
        predicate,
        object,
        scope,
        author_agent,
        confidence,
        valid_from,
        valid_to,
        recorded_at,
        superseded_by,
        source_episode_id,
        notes,
        &RigorSealFields::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn digest_fact_with_rigor(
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
    rigor: &RigorSealFields<'_>,
) -> String {
    let conf_bits = format!("{:016x}", confidence.to_bits());
    let mut buf = Vec::with_capacity(subject.len() + predicate.len() + object.len() + 320);
    push_field(
        &mut buf,
        if rigor.is_empty() {
            "fact:v2"
        } else {
            "fact:v2+rigor1"
        },
    );
    push_field(&mut buf, id);
    push_field(&mut buf, subject);
    push_field(&mut buf, predicate);
    push_field(&mut buf, object);
    push_field(&mut buf, scope);
    push_field(&mut buf, author_agent);
    push_field(&mut buf, &conf_bits);
    push_field(&mut buf, valid_from);
    push_opt_field(&mut buf, valid_to);
    push_field(&mut buf, recorded_at);
    push_opt_field(&mut buf, superseded_by);
    push_opt_field(&mut buf, source_episode_id);
    push_field(&mut buf, notes);
    if !rigor.is_empty() {
        push_rigor_fields(&mut buf, rigor);
    }
    sha256_hex(&buf)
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
        "agent:v2",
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
        "amendment:v2",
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

#[allow(clippy::too_many_arguments)]
pub fn digest_epistemic_transition(
    id: i64,
    scope: &str,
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
) -> String {
    let mut buf = Vec::with_capacity(256);
    push_field(&mut buf, "epistemic_transition:v1");
    push_field(&mut buf, &id.to_string());
    push_field(&mut buf, scope);
    push_field(&mut buf, item_type);
    push_field(&mut buf, item_id);
    push_field(&mut buf, actor_agent);
    push_opt_field(&mut buf, from_epistemic_status);
    push_opt_field(&mut buf, to_epistemic_status);
    push_opt_field(&mut buf, from_investigation_status);
    push_opt_field(&mut buf, to_investigation_status);
    push_opt_field(&mut buf, evidence_ref);
    push_opt_field(&mut buf, rival_refutation);
    push_opt_field(&mut buf, reconsider_if);
    push_field(&mut buf, reason);
    push_field(&mut buf, transitioned_at);
    sha256_hex(&buf)
}

/// Strictly type-checked canonical digest from a decompressed `snapshot_gz` JSON object.
/// Rejects wrong-typed or missing fields (never falls back via `unwrap_or`), preventing forged
/// display fields from passing snapshot verification.
fn digest_snapshot_json(v: &Value) -> Option<String> {
    let obj = v.as_object()?;
    let req_s = |k: &str| obj.get(k)?.as_str();
    let req_i = |k: &str| obj.get(k)?.as_i64();
    let req_opt_s = |k: &str| -> Option<Option<&str>> {
        match obj.get(k)? {
            Value::Null => Some(None),
            Value::String(s) => Some(Some(s.as_str())),
            _ => None,
        }
    };
    let it = req_s("item_type")?;
    match it {
        "core_memory" => Some(digest_core_memory(
            req_s("scope")?,
            req_s("section")?,
            req_s("content")?,
            req_i("version")?,
            req_s("updated_at")?,
        )),
        "episode" => {
            let opt_typed_i = |k: &str| -> Option<Option<i64>> {
                match obj.get(k) {
                    None | Some(Value::Null) => Some(None),
                    Some(v) => v.as_i64().map(Some),
                }
            };
            let opt_typed_s = |k: &str| -> Option<Option<&str>> {
                match obj.get(k) {
                    None | Some(Value::Null) => Some(None),
                    Some(v) => v.as_str().map(Some),
                }
            };
            let rigor = parse_snapshot_rigor(obj)?;
            Some(digest_episode_with_source_refs(
                req_s("id")?,
                req_s("occurred_at")?,
                req_s("local_date")?,
                req_s("title")?,
                req_s("narrative")?,
                req_s("author_agent")?,
                req_s("visibility")?,
                req_s("category")?,
                req_i("reconstructed")?,
                req_i("archived")?,
                req_i("pinned")?,
                opt_typed_i("discreet")?.unwrap_or(0),
                opt_typed_s("discreet_reason")?,
                opt_typed_s("discreet_challenged_by")?,
                opt_typed_s("discreet_challenge_reason")?,
                opt_typed_i("promoted_from_private_amend_id")?,
                req_opt_s("thread_id")?,
                req_s("tags_json")?,
                req_s("people_json")?,
                req_s("projects_json")?,
                req_s("significance")?,
                req_opt_s("mood")?,
                req_s("created_at")?,
                &rigor,
                opt_typed_s("dream_kind")?,
                opt_typed_s("source_refs_json")?,
            ))
        }
        "chapter" => Some(digest_chapter(
            req_s("id")?,
            req_s("level")?,
            req_s("start_date")?,
            req_s("end_date")?,
            req_s("title")?,
            req_s("summary")?,
            req_s("author_agent")?,
            req_s("written_by")?,
            req_i("archived")?,
            req_s("episode_ids_json")?,
            req_s("tags_json")?,
            req_s("created_at")?,
        )),
        "fact" => {
            let conf = match obj.get("confidence_bits").and_then(Value::as_u64) {
                Some(bits) => {
                    let exact = f64::from_bits(bits);
                    if let Some(disp) = obj.get("confidence").and_then(Value::as_f64)
                        && (exact - disp).abs() > 1e-9
                    {
                        return None;
                    }
                    exact
                }
                None => obj.get("confidence")?.as_f64()?,
            };
            let rigor = parse_snapshot_rigor(obj)?;
            Some(digest_fact_with_rigor(
                req_s("id")?,
                req_s("subject")?,
                req_s("predicate")?,
                req_s("object")?,
                req_s("scope")?,
                req_s("author_agent")?,
                conf,
                req_s("valid_from")?,
                req_opt_s("valid_to")?,
                req_s("recorded_at")?,
                req_opt_s("superseded_by")?,
                req_opt_s("source_episode_id")?,
                req_s("notes")?,
                &rigor,
            ))
        }
        "agent" => Some(digest_agent(
            req_s("agent_id")?,
            req_s("display_name")?,
            req_s("model_family")?,
            req_s("harness")?,
            req_s("voice_summary")?,
            req_s("created_at")?,
            req_s("updated_at")?,
        )),
        "amendment" => Some(digest_amendment(
            req_i("id")?,
            req_s("target_item_type")?,
            req_s("item_id")?,
            req_s("author_agent")?,
            req_s("previous_title")?,
            req_s("previous_body")?,
            req_s("previous_tags_json")?,
            req_i("previous_pinned")?,
            req_s("reason")?,
            req_s("amended_at")?,
        )),
        "epistemic_transition" => Some(digest_epistemic_transition(
            req_i("id")?,
            req_s("scope")?,
            req_s("target_item_type")?,
            req_s("item_id")?,
            req_s("actor_agent")?,
            req_opt_s("from_epistemic_status")?,
            req_opt_s("to_epistemic_status")?,
            req_opt_s("from_investigation_status")?,
            req_opt_s("to_investigation_status")?,
            req_opt_s("evidence_ref")?,
            req_opt_s("rival_refutation")?,
            req_opt_s("reconsider_if")?,
            req_s("reason")?,
            req_s("transitioned_at")?,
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
        format!("{cut}…[+{}c]", cnt - max_chars)
    }
}

/// Center bounded excerpts around BOTH the first AND last differing regions between `before`
/// and `after`, so a small decoy edit at char 0 can never hide a forged payload at char 5000!
fn diff_window_pair(before: &str, after: &str, window: usize) -> (String, String) {
    let bc: Vec<char> = before.chars().collect();
    let ac: Vec<char> = after.chars().collect();
    if bc.len() <= window && ac.len() <= window {
        return (before.to_string(), after.to_string());
    }
    let min_len = bc.len().min(ac.len());
    let mut first_diff = 0usize;
    while first_diff < min_len && bc[first_diff] == ac[first_diff] {
        first_diff += 1;
    }
    // Scan matching suffix from the end to locate the last differing character!
    let mut suffix = 0usize;
    while suffix < (min_len - first_diff) && bc[bc.len() - 1 - suffix] == ac[ac.len() - 1 - suffix]
    {
        suffix += 1;
    }
    let b_last = bc.len().saturating_sub(suffix);
    let a_last = ac.len().saturating_sub(suffix);

    let lead = (window / 4).min(32);
    let start1 = first_diff.saturating_sub(lead);
    let first_covers_both = b_last <= start1 + window && a_last <= start1 + window;

    let fmt_single = |chars: &[char]| -> String {
        let end = (start1 + window).min(chars.len());
        let mid: String = chars[start1..end].iter().collect();
        let pre = if start1 > 0 {
            format!("…[@{start1}]")
        } else {
            String::new()
        };
        let post = if end < chars.len() {
            format!("…[+{}c]", chars.len() - end)
        } else {
            String::new()
        };
        format!("{pre}{mid}{post}")
    };

    if first_covers_both || window < 40 {
        return (fmt_single(&bc), fmt_single(&ac));
    }

    let half = (window / 2).max(20);
    let fmt_dual = |chars: &[char], last_end: usize| -> String {
        let e1 = (start1 + half).min(chars.len());
        let s2 = last_end.saturating_sub(half).max(e1);
        let e2 = (s2 + half).min(chars.len());
        let seg1: String = chars[start1..e1].iter().collect();
        let seg2: String = chars[s2..e2].iter().collect();
        let pre = if start1 > 0 {
            format!("…[@{start1}]")
        } else {
            String::new()
        };
        let gap = s2.saturating_sub(e1);
        let post = if e2 < chars.len() {
            format!("…[+{}c]", chars.len() - e2)
        } else {
            String::new()
        };
        format!("{pre}{seg1} …[span ~{gap}c @ {s2}]… {seg2}{post}")
    };
    (fmt_dual(&bc, b_last), fmt_dual(&ac, a_last))
}

fn val_as_display(v: Option<&Value>) -> String {
    match v {
        None | Some(Value::Null) => "<NULL>".to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

/// Compute a crisp, bounded forensic diff between two canonical row snapshots.
fn compute_snapshot_diff(before: &Value, after: &Value, field_window: usize) -> Value {
    let it = before
        .get("item_type")
        .or_else(|| after.get("item_type"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let fields: &[&str] = match it {
        "core_memory" => &["scope", "section", "content", "version", "updated_at"],
        "episode" => &[
            "title",
            "narrative",
            "author_agent",
            "visibility",
            "category",
            "reconstructed",
            "archived",
            "pinned",
            "discreet",
            "discreet_reason",
            "discreet_challenged_by",
            "discreet_challenge_reason",
            "promoted_from_private_amend_id",
            "thread_id",
            "occurred_at",
            "local_date",
            "tags_json",
            "people_json",
            "projects_json",
            "significance",
            "mood",
            "created_at",
            "epistemic_status",
            "investigation_status",
            "evidence_basis",
            "evidence_ref",
            "rival_refutation",
            "reconsider_if",
            "evidence_links",
        ],
        "chapter" => &[
            "title",
            "summary",
            "author_agent",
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
            "scope",
            "author_agent",
            "confidence",
            "valid_from",
            "valid_to",
            "superseded_by",
            "source_episode_id",
            "notes",
            "recorded_at",
            "epistemic_status",
            "investigation_status",
            "evidence_basis",
            "evidence_ref",
            "rival_refutation",
            "reconsider_if",
            "evidence_links",
        ],
        "agent" => &[
            "display_name",
            "model_family",
            "harness",
            "voice_summary",
            "created_at",
            "updated_at",
        ],
        "amendment" => &[
            "target_item_type",
            "item_id",
            "author_agent",
            "previous_title",
            "previous_body",
            "previous_tags_json",
            "previous_pinned",
            "reason",
            "amended_at",
        ],
        "epistemic_transition" => &[
            "scope",
            "target_item_type",
            "item_id",
            "actor_agent",
            "from_epistemic_status",
            "to_epistemic_status",
            "from_investigation_status",
            "to_investigation_status",
            "evidence_ref",
            "rival_refutation",
            "reconsider_if",
            "reason",
            "transitioned_at",
        ],
        _ => &[],
    };
    let ts_fields = [
        "updated_at",
        "recorded_at",
        "created_at",
        "amended_at",
        "transitioned_at",
    ];

    let mut changed: Vec<Value> = Vec::new();
    let mut summary_parts: Vec<String> = Vec::new();
    let mut content_changed = false;
    let mut ts_changed = false;

    for &f in fields {
        let bv = before.get(f);
        let av = after.get(f);
        if bv != av {
            if ts_fields.contains(&f) {
                ts_changed = true;
            } else {
                content_changed = true;
            }
            let b_str = val_as_display(bv);
            let a_str = val_as_display(av);
            let b_len = b_str.chars().count();
            let a_len = a_str.chars().count();
            let delta = a_len as i64 - b_len as i64;
            let (b_win, a_win) = diff_window_pair(&b_str, &a_str, field_window);
            summary_parts.push(format!("{f} ({delta:+}c)"));
            changed.push(json!({
                "field": f,
                "before": b_win,
                "after": a_win,
                "delta_chars": delta,
            }));
        }
    }

    let timestamp_unchanged = content_changed && !ts_changed;
    let mut summary = if summary_parts.is_empty() {
        "canonical metadata changed".to_string()
    } else {
        summary_parts.join(", ")
    };
    if timestamp_unchanged {
        summary.push_str(" [timestamp unchanged]");
    }

    json!({
        "changed_fields": changed,
        "timestamp_unchanged": timestamp_unchanged,
        "summary": summary,
    })
}

fn extract_tombstone(snap: &Value, max_excerpt: usize) -> Value {
    let it = snap.get("item_type").and_then(Value::as_str).unwrap_or("");
    let s = |k: &str| snap.get(k).and_then(Value::as_str).unwrap_or("");
    match it {
        "core_memory" => json!({
            "section": s("section"),
            "version": snap.get("version").and_then(Value::as_i64).unwrap_or(0),
            "updated_at": s("updated_at"),
            "excerpt": clip_str(s("content"), max_excerpt),
        }),
        "episode" => json!({
            "title": s("title"),
            "occurred_at": s("occurred_at"),
            "category": s("category"),
            "visibility": s("visibility"),
            "excerpt": clip_str(s("narrative"), max_excerpt),
        }),
        "chapter" => json!({
            "level": s("level"),
            "title": s("title"),
            "span": format!("{}..{}", s("start_date"), s("end_date")),
            "excerpt": clip_str(s("summary"), max_excerpt),
        }),
        "fact" => json!({
            "subject": s("subject"),
            "predicate": s("predicate"),
            "object": clip_str(s("object"), max_excerpt),
            "valid_from": s("valid_from"),
            "valid_to": snap.get("valid_to"),
        }),
        "agent" => json!({
            "agent_id": s("agent_id"),
            "display_name": s("display_name"),
            "voice_summary": clip_str(s("voice_summary"), max_excerpt),
        }),
        "amendment" => json!({
            "target_item_type": s("target_item_type"),
            "item_id": s("item_id"),
            "reason": s("reason"),
            "previous_title": s("previous_title"),
            "excerpt": clip_str(s("previous_body"), max_excerpt),
        }),
        "epistemic_transition" => json!({
            "target_item_type": s("target_item_type"),
            "item_id": s("item_id"),
            "actor_agent": s("actor_agent"),
            "from_epistemic_status": snap.get("from_epistemic_status"),
            "to_epistemic_status": snap.get("to_epistemic_status"),
            "from_investigation_status": snap.get("from_investigation_status"),
            "to_investigation_status": snap.get("to_investigation_status"),
            "reason": clip_str(s("reason"), max_excerpt),
        }),
        _ => json!({}),
    }
}

/// Digest stored inline on `raw_index.content_sha256` (`hmac:<key_fp>:<hex>` when keyed, `<hex>` otherwise).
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
        "raw_index:v2",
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
        Some(k) if !k.is_empty() => {
            let fp = key_fingerprint(Some(k));
            format!("hmac:{fp}:{}", hmac_sha256_hex(k, &payload))
        }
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
        "raw_index:v2",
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
    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    if let Some(rest) = stored.strip_prefix("hmac:") {
        let Some(k) = key.filter(|b| !b.is_empty()) else {
            return Err("hmac_key_missing");
        };
        let (stored_fp, expected_hex) = match rest.split_once(':') {
            Some((fp, hex)) => (Some(fp), hex),
            None => (None, rest),
        };
        if let Some(fp) = stored_fp
            && fp != key_fingerprint(Some(k))
        {
            return Err("hmac_key_mismatch");
        }
        Ok(hmac_sha256_hex(k, &payload) == expected_hex)
    } else {
        // Strict anti-downgrade: when an HMAC key is configured, unprefixed sha256 raw_index digests are rejected!
        if has_key {
            return Err("algo_downgrade_detected");
        }
        Ok(sha256_hex(&payload) == stored)
    }
}

/// Zstd frame magic header (`28 B5 2F FD`) used to transparently detect compressed `raw_index.content` BLOBs (Issue #36).
pub const RAW_CONTENT_ZSTD_MAGIC: [u8; 4] = [0x28, 0xB5, 0x2F, 0xFD];
const RAW_CONTENT_COMPRESS_MIN_BYTES: usize = 128;
/// Hard output cap when decompressing a single `raw_index.content` Zstd frame (32 MiB) so a
/// crafted/corrupted Zstd bomb can never OOM-kill the daemon or CLI.
pub const MAX_RAW_CONTENT_DECODED_BYTES: usize = 32 * 1024 * 1024;

/// Compress `raw_index.content` with Zstd level 3 when it saves bytes (>= 128 B and <= 32 MiB);
/// otherwise store plaintext `TEXT` (so an oversized >32 MiB turn can never compress itself past
/// `MAX_RAW_CONTENT_DECODED_BYTES`). Existing integrity digests ALWAYS hash the decompressed
/// canonical UTF-8 so chains verify identically.
pub fn encode_raw_content(text: &str) -> rusqlite::types::Value {
    if text.len() < RAW_CONTENT_COMPRESS_MIN_BYTES || text.len() > MAX_RAW_CONTENT_DECODED_BYTES {
        return rusqlite::types::Value::Text(text.to_string());
    }
    if let Ok(compressed) = zstd::bulk::compress(text.as_bytes(), 3)
        && compressed.len() < text.len()
    {
        return rusqlite::types::Value::Blob(compressed);
    }
    rusqlite::types::Value::Text(text.to_string())
}

/// Decode a `raw_index.content` SQLite cell transparently whether stored as legacy plaintext `TEXT`
/// or Zstd-compressed `BLOB` (Issue #36), with a hard 32 MiB decompressed output cap.
pub fn decode_raw_content_ref(val: rusqlite::types::ValueRef<'_>) -> rusqlite::Result<String> {
    match val {
        rusqlite::types::ValueRef::Text(bytes) => Ok(String::from_utf8_lossy(bytes).into_owned()),
        rusqlite::types::ValueRef::Blob(bytes) => {
            if bytes.len() >= 4 && bytes[0..4] == RAW_CONTENT_ZSTD_MAGIC {
                let mut decoder = zstd::stream::Decoder::new(bytes).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Blob,
                        Box::new(e),
                    )
                })?;
                // Cap Zstd decoder window at 2^25 (32 MiB, matching MAX_RAW_CONTENT_DECODED_BYTES)
                // so a malicious/corrupt frame header cannot force a 128 MiB window allocation.
                decoder.window_log_max(25).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Blob,
                        Box::new(e),
                    )
                })?;
                let mut decoded = Vec::new();
                use std::io::Read;
                decoder
                    .take((MAX_RAW_CONTENT_DECODED_BYTES + 1) as u64)
                    .read_to_end(&mut decoded)
                    .map_err(|e| {
                        rusqlite::Error::FromSqlConversionFailure(
                            0,
                            rusqlite::types::Type::Blob,
                            Box::new(e),
                        )
                    })?;
                if decoded.len() > MAX_RAW_CONTENT_DECODED_BYTES {
                    return Err(rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Blob,
                        Box::new(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!(
                                "raw_index.content zstd frame exceeded {MAX_RAW_CONTENT_DECODED_BYTES} byte safety cap"
                            ),
                        )),
                    ));
                }
                String::from_utf8(decoded).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        0,
                        rusqlite::types::Type::Blob,
                        Box::new(e),
                    )
                })
            } else {
                Ok(String::from_utf8_lossy(bytes).into_owned())
            }
        }
        rusqlite::types::ValueRef::Null => Ok(String::new()),
        other => Err(rusqlite::Error::InvalidColumnType(
            0,
            "content".to_string(),
            other.data_type(),
        )),
    }
}

/// Read and transparently decompress a positional `raw_index.content` column.
pub fn get_raw_content_col(row: &rusqlite::Row<'_>, idx: usize) -> rusqlite::Result<String> {
    decode_raw_content_ref(row.get_ref(idx)?)
}

/// Read and transparently decompress a named `raw_index.content` column.
pub fn get_raw_content_named(row: &rusqlite::Row<'_>, name: &str) -> rusqlite::Result<String> {
    decode_raw_content_ref(row.get_ref(name)?)
}

/// Verify every `raw_index` row belonging to `conversation_id` passes its stored SHA-256 / HMAC digest.
/// Used before intentional deduplication purges so tampered/unsealed rows are NEVER silently deleted.
pub fn verify_raw_conversation_intact(
    conn: &Connection,
    key: Option<&[u8]>,
    conversation_id: &str,
) -> Result<bool> {
    let mut stmt = conn.prepare(
        "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                thread_title, workspace, content, content_sha256
         FROM raw_index WHERE conversation_id = ?1",
    )?;
    let rows = stmt.query_map(params![conversation_id], |r| {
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
            get_raw_content_col(r, 9)?,
            r.get::<_, String>(10)?,
        ))
    })?;
    let mut seen_any = false;
    for r in rows {
        seen_any = true;
        let (id, cid, step, role, occ, author, model, title, ws, content, stored) = r?;
        match verify_raw_turn_stored_digest(
            &stored, key, &id, &cid, step, &role, &occ, &author, &model, &title, &ws, &content,
        ) {
            Ok(true) => {}
            _ => return Ok(false),
        }
    }
    Ok(seen_any)
}

/// Key-independent canonical SHA-256 digest of a single `raw_index` turn's immutable
/// content fields (`raw_index_anchor:v1`: `id`, `conversation_id`, `step_index`, `role`,
/// `occurred_at`, `author_agent`, `content`). Excludes mutable re-ingest metadata
/// (`thread_title`, `model_name`, `workspace`) so legitimate thread renames or model
/// backfills never cause false anchor mismatches, while staying portable across HMAC
/// enablement and key rotation (Issue #56).
#[allow(clippy::too_many_arguments)]
pub fn digest_raw_turn_anchor_content(
    id: &str,
    conversation_id: &str,
    step_index: i64,
    role: &str,
    occurred_at: &str,
    author_agent: &str,
    content: &str,
) -> String {
    let step = step_index.to_string();
    let payload = canonical_bytes(&[
        "raw_index_anchor:v1",
        id,
        conversation_id,
        &step,
        role,
        occurred_at,
        author_agent,
        content,
    ]);
    sha256_hex(&payload)
}

/// Key-independent canonical SHA-256 digest of a single `raw_index` turn (`raw_index:v2`).
#[allow(clippy::too_many_arguments)]
pub fn digest_raw_turn_unkeyed(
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
    digest_raw_turn(
        None,
        id,
        conversation_id,
        step_index,
        role,
        occurred_at,
        author_agent,
        model_name,
        thread_title,
        workspace,
        content,
    )
}

/// Domain-separated, length-prefixed ordered SHA-256 digest over a `raw_index` turn span
/// (`kiroku-source-span-v1`). Binds `conversation_id`, `[start_step, end_step]`, `count`,
/// and every `(step_index, immutable_turn_digest)` pair in ascending step order.
pub fn digest_source_span(
    conversation_id: &str,
    start_step: i64,
    end_step: i64,
    step_digests: &[(i64, String)],
) -> String {
    let mut ordered: Vec<(i64, &str)> = step_digests
        .iter()
        .map(|(step, d)| (*step, d.as_str()))
        .collect();
    ordered.sort_by_key(|(step, _)| *step);

    let mut buf = Vec::with_capacity(128 + ordered.len() * 80);
    push_field(&mut buf, "kiroku-source-span-v1");
    push_field(&mut buf, conversation_id);
    push_field(&mut buf, &start_step.to_string());
    push_field(&mut buf, &end_step.to_string());
    push_field(&mut buf, &ordered.len().to_string());
    for (step, digest) in ordered {
        push_field(&mut buf, &step.to_string());
        push_field(&mut buf, digest);
    }
    sha256_hex(&buf)
}

/// Computed span summary over live `raw_index` rows in `(conversation_id, start_step..=end_step)`.
#[derive(Debug, Clone)]
pub struct ComputedSourceSpan {
    pub count: i64,
    pub actual_start_step: i64,
    pub actual_end_step: i64,
    pub span_digest: String,
    pub thread_title: Option<String>,
    /// False if any surviving row failed its own stored `raw_index.content_sha256` verification
    /// (catches partial-purge + surviving-turn-alteration attacks).
    pub surviving_rows_tampered: bool,
}

/// Live verification status of a single `SourceRef` anchor against `raw_index`.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SourceRefCheckResult {
    pub conversation_id: String,
    pub start_step: i64,
    pub end_step: i64,
    pub expected_count: i64,
    pub found_count: i64,
    pub span_digest: String,
    /// `"verified"` | `"partial_or_purged"` | `"mismatched"` | `"unsealed_source"`
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_title: Option<String>,
}

/// Compute span digest and actual `[min_step, max_step]` bounds over `raw_index` rows in
/// `(conversation_id, start_step..=end_step)` ordered by `step_index ASC`.
/// When `clamp_bounds_for_digest` is true (write-time resolution), clamps the span digest
/// preimage to `[actual_start_step, actual_end_step]` so anchoring a live conversation with a
/// wide requested `end_step` never breaks when future turns are appended.
pub fn compute_source_span_conn(
    conn: &Connection,
    key: Option<&[u8]>,
    conversation_id: &str,
    start_step: i64,
    end_step: i64,
    clamp_bounds_for_digest: bool,
) -> Result<ComputedSourceSpan> {
    let mut stmt = conn.prepare(
        "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                thread_title, workspace, content, content_sha256
         FROM raw_index
         WHERE conversation_id = ?1 AND step_index BETWEEN ?2 AND ?3
         ORDER BY step_index ASC",
    )?;
    let rows = stmt.query_map(params![conversation_id, start_step, end_step], |r| {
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
            get_raw_content_col(r, 9)?,
            r.get::<_, String>(10)?,
        ))
    })?;

    let mut step_digests: Vec<(i64, String)> = Vec::new();
    let mut title_out: Option<String> = None;
    let mut actual_start_step = start_step;
    let mut actual_end_step = end_step;
    let mut surviving_rows_tampered = false;
    for r in rows {
        let (id, cid, step, role, occ, author, model, title, ws, content, stored_sha) = r?;
        if step_digests.is_empty() {
            actual_start_step = step;
        }
        actual_end_step = step;
        if title_out.is_none() && !title.trim().is_empty() {
            title_out = Some(title.clone());
        }
        if !stored_sha.is_empty() {
            match verify_raw_turn_stored_digest(
                &stored_sha,
                key,
                &id,
                &cid,
                step,
                &role,
                &occ,
                &author,
                &model,
                &title,
                &ws,
                &content,
            ) {
                Ok(true) => {}
                Ok(false) => surviving_rows_tampered = true,
                Err("hmac_key_missing" | "hmac_key_mismatch") => {
                    // Key unavailable or rotated — stay portable for span verification.
                }
                Err(_) => surviving_rows_tampered = true,
            }
        }
        let d = digest_raw_turn_anchor_content(&id, &cid, step, &role, &occ, &author, &content);
        step_digests.push((step, d));
    }
    let count = step_digests.len() as i64;
    if count == 0 {
        return Ok(ComputedSourceSpan {
            count: 0,
            actual_start_step: start_step,
            actual_end_step: end_step,
            span_digest: String::new(),
            thread_title: None,
            surviving_rows_tampered: false,
        });
    }
    let (h_start, h_end) = if clamp_bounds_for_digest {
        (actual_start_step, actual_end_step)
    } else {
        (start_step, end_step)
    };
    let span_digest = digest_source_span(conversation_id, h_start, h_end, &step_digests);
    Ok(ComputedSourceSpan {
        count,
        actual_start_step,
        actual_end_step,
        span_digest,
        thread_title: title_out,
        surviving_rows_tampered,
    })
}

/// Verify a single digest-pinned `SourceRef` against live `raw_index` rows:
/// - `"verified"`: exact row count matches and recomputed `kiroku-source-span-v1` digest matches
/// - `"partial_or_purged"`: fewer rows present than at authoring time AND all surviving rows pass
///   their own stored `raw_index` digest checks (legitimate operator purge)
/// - `"mismatched"`: digest mismatch, unexpected extra rows, corrupt content blob, or a surviving
///   row in a partial span failed its stored digest check (partial-purge + alteration)
pub fn verify_source_ref_conn(
    conn: &Connection,
    key: Option<&[u8]>,
    sref: &crate::models::SourceRef,
) -> Result<SourceRefCheckResult> {
    match compute_source_span_conn(
        conn,
        key,
        &sref.conversation_id,
        sref.start_step,
        sref.end_step,
        false,
    ) {
        Ok(span) => {
            let status = if span.count == sref.count && span.span_digest == sref.span_digest {
                "verified"
            } else if span.count < sref.count && !span.surviving_rows_tampered {
                "partial_or_purged"
            } else {
                "mismatched"
            };
            Ok(SourceRefCheckResult {
                conversation_id: sref.conversation_id.clone(),
                start_step: sref.start_step,
                end_step: sref.end_step,
                expected_count: sref.count,
                found_count: span.count,
                span_digest: sref.span_digest.clone(),
                status: status.to_string(),
                thread_title: span.thread_title,
            })
        }
        Err(_) => Ok(SourceRefCheckResult {
            conversation_id: sref.conversation_id.clone(),
            start_step: sref.start_step,
            end_step: sref.end_step,
            expected_count: sref.count,
            found_count: 0,
            span_digest: sref.span_digest.clone(),
            status: "mismatched".to_string(),
            thread_title: None,
        }),
    }
}

/// Informational source-anchor coverage and health report for `kiroku doctor` (Issue #56).
/// Unanchored episodes never fail verification; mismatched or tampered-source anchors are surfaced.
pub fn audit_source_anchors_conn(conn: &Connection, key: Option<&[u8]>) -> Result<Value> {
    let has_col = table_has_column(conn, "episodes", "source_refs_json")?;
    let mut episodes_total: i64 = 0;
    let mut episodes_anchored: i64 = 0;
    let mut reconstructed_total: i64 = 0;
    let mut reconstructed_anchored: i64 = 0;
    let mut anchors_total: i64 = 0;
    let mut anchors_verified: i64 = 0;
    let mut anchors_partial_or_purged: i64 = 0;
    let mut anchors_mismatched: i64 = 0;
    let mut issues: Vec<Value> = Vec::new();
    const MAX_ISSUES: usize = 50;

    let sql = if has_col {
        "SELECT id, reconstructed, source_refs_json FROM episodes WHERE archived = 0 ORDER BY occurred_at DESC, id DESC"
    } else {
        "SELECT id, reconstructed, '[]' AS source_refs_json FROM episodes WHERE archived = 0 ORDER BY occurred_at DESC, id DESC"
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, i64>(1)?,
            r.get::<_, Option<String>>(2)?,
        ))
    })?;

    for row in rows {
        let (ep_id, reconstructed, raw_json) = row?;
        episodes_total += 1;
        if reconstructed != 0 {
            reconstructed_total += 1;
        }
        let refs = crate::models::parse_source_refs_json(raw_json.as_deref());
        if refs.is_empty() {
            continue;
        }
        episodes_anchored += 1;
        if reconstructed != 0 {
            reconstructed_anchored += 1;
        }
        let ep_tampered = verify_single_item(conn, key, "episode", &ep_id)
            .map(|(st, _)| st == "tampered")
            .unwrap_or(false);
        for sref in &refs {
            anchors_total += 1;
            let mut chk = verify_source_ref_conn(conn, key, sref)?;
            if ep_tampered {
                chk.status = "unsealed_source".to_string();
            }
            match chk.status.as_str() {
                "verified" => anchors_verified += 1,
                "partial_or_purged" => {
                    anchors_partial_or_purged += 1;
                    if issues.len() < MAX_ISSUES {
                        issues.push(json!({
                            "episode_id": ep_id,
                            "conversation_id": chk.conversation_id,
                            "start_step": chk.start_step,
                            "end_step": chk.end_step,
                            "status": chk.status,
                            "expected_count": chk.expected_count,
                            "found_count": chk.found_count,
                        }));
                    }
                }
                _ => {
                    anchors_mismatched += 1;
                    if issues.len() < MAX_ISSUES {
                        issues.push(json!({
                            "episode_id": ep_id,
                            "conversation_id": chk.conversation_id,
                            "start_step": chk.start_step,
                            "end_step": chk.end_step,
                            "status": chk.status,
                            "expected_count": chk.expected_count,
                            "found_count": chk.found_count,
                        }));
                    }
                }
            }
        }
    }

    let pct = |num: i64, den: i64| -> f64 {
        if den <= 0 {
            0.0
        } else {
            ((num as f64 / den as f64) * 1000.0).round() / 10.0
        }
    };

    Ok(json!({
        "episodes_total": episodes_total,
        "episodes_anchored": episodes_anchored,
        "episodes_anchored_pct": pct(episodes_anchored, episodes_total),
        "reconstructed_total": reconstructed_total,
        "reconstructed_anchored": reconstructed_anchored,
        "reconstructed_anchored_pct": pct(reconstructed_anchored, reconstructed_total),
        "anchors_total": anchors_total,
        "anchors_verified": anchors_verified,
        "anchors_partial_or_purged": anchors_partial_or_purged,
        "anchors_mismatched": anchors_mismatched,
        "issues": issues,
    }))
}

/// Read the latest sealed `(raw_count, raw_xor)` state from the `raw_index` ledger scope,
/// skipping any tombstone rows.
fn read_latest_raw_state(conn: &Connection) -> Result<Option<(i64, [u8; 32])>> {
    let dj: Option<String> = conn
        .query_row(
            "SELECT detail_json FROM integrity_ledger
             WHERE scope = ?1 AND item_type = 'raw_state' AND action != 'manual_reseal_deleted'
             ORDER BY seq DESC LIMIT 1",
            params![RAW_SCOPE],
            |r| r.get(0),
        )
        .optional()?;
    let Some(raw) = dj else {
        return Ok(None);
    };
    let v: Value = serde_json::from_str(&raw).unwrap_or_else(|_| json!({}));
    let cnt = v.get("raw_count").and_then(Value::as_i64).unwrap_or(0);
    let xor_hex = v.get("raw_xor").and_then(Value::as_str).unwrap_or("");
    let xor = hex_decode_32(xor_hex).unwrap_or([0u8; 32]);
    Ok(Some((cnt, xor)))
}

/// Authenticate the full `raw_index` ledger scope chain AND the tail `raw_state` entry's
/// `chain_hash` + `content_sha256` BEFORE extending it — blocks laundering raw deletions by
/// editing `detail_json` OR hiding the tail via `action`/`item_type` mutations!
fn read_latest_raw_state_verified(
    conn: &Connection,
    key: Option<&[u8]>,
) -> Result<Option<(i64, [u8; 32])>> {
    verify_scope_chain_intact(conn, key, RAW_SCOPE)?;
    let row: Option<(i64, String, String, String, String, String, String, String, String, String)> =
        conn.query_row(
            "SELECT seq, scope, action, content_sha256, algo, key_fp, prev_chain_hash, chain_hash, detail_json, recorded_at
             FROM integrity_ledger
             WHERE scope = ?1 AND item_type = 'raw_state' AND action != 'manual_reseal_deleted'
             ORDER BY seq DESC LIMIT 1",
            params![RAW_SCOPE],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get(6)?,
                    r.get(7)?,
                    r.get::<_, String>(8).unwrap_or_default(),
                    r.get(9)?,
                ))
            },
        )
        .optional()?;
    let Some((
        seq,
        scope,
        action,
        content_sha,
        algo,
        kfp,
        prev_hash,
        stored_chain,
        detail_json,
        rec_at,
    )) = row
    else {
        return Ok(None);
    };
    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    let active_kfp = key_fingerprint(key);
    if has_key && algo != ALGO_HMAC_SHA256 {
        return Err(anyhow!(
            "Refusing to extend unkeyed raw_state ledger entry while KIROKU_INTEGRITY_KEY is active"
        ));
    }
    if has_key && !kfp.is_empty() && kfp != active_kfp {
        return Err(anyhow!(
            "Refusing to extend raw_state ledger entry signed with a different KIROKU_INTEGRITY_KEY"
        ));
    }
    let expected_chain = compute_chain_hash(
        seq,
        &algo,
        &kfp,
        key,
        &prev_hash,
        &scope,
        "raw_state",
        "raw_index",
        &action,
        &content_sha,
        &detail_json,
        &rec_at,
    )?;
    if expected_chain != stored_chain {
        return Err(anyhow!(
            "Refusing to extend tampered raw_state ledger entry (chain_hash authentication failed — run `kiroku verify`)"
        ));
    }
    let v: Value = serde_json::from_str(&detail_json)
        .map_err(|e| anyhow!("corrupt raw_state detail_json: {e}"))?;
    let cnt = v
        .get("raw_count")
        .and_then(Value::as_i64)
        .ok_or_else(|| anyhow!("missing raw_count in raw_state detail_json"))?;
    let xor_hex = v
        .get("raw_xor")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("missing raw_xor in raw_state detail_json"))?;
    let expected_sha = sha256_hex(&canonical_bytes(&[
        "raw_state:v2",
        &cnt.to_string(),
        xor_hex,
    ]));
    if expected_sha != content_sha {
        return Err(anyhow!(
            "Refusing to extend tampered raw_state entry (content_sha256 disagrees with detail_json)"
        ));
    }
    let xor = hex_decode_32(xor_hex)
        .ok_or_else(|| anyhow!("invalid raw_xor hex in raw_state detail_json"))?;
    Ok(Some((cnt, xor)))
}

/// Atomically seal an incremental `(count_delta, xor_delta)` batch into the `raw_index` ledger
/// chain inside the caller's active SQLite transaction (ONE atomicity domain — zero SIGKILL or
/// cross-process race false alarms!).
pub fn seal_raw_index_delta(
    conn: &Connection,
    key: Option<&[u8]>,
    count_delta: i64,
    xor_delta: [u8; 32],
    op: &str,
    recorded_at: &str,
) -> Result<()> {
    seal_raw_index_delta_with_action(
        conn,
        key,
        count_delta,
        xor_delta,
        "raw_batch",
        op,
        None,
        recorded_at,
    )
}

fn seal_raw_index_delta_with_action(
    conn: &Connection,
    key: Option<&[u8]>,
    count_delta: i64,
    xor_delta: [u8; 32],
    action: &str,
    op: &str,
    reason: Option<&str>,
    recorded_at: &str,
) -> Result<()> {
    let (prev_count, mut acc) =
        read_latest_raw_state_verified(conn, key)?.unwrap_or((0, [0u8; 32]));
    let next_count = (prev_count + count_delta).max(0);
    xor_bytes_in_place(&mut acc, &xor_delta);
    let next_xor = hex_encode_32(&acc);
    let state_sha = sha256_hex(&canonical_bytes(&[
        "raw_state:v2",
        &next_count.to_string(),
        &next_xor,
    ]));
    let mut detail = json!({
        "raw_count": next_count,
        "raw_xor": next_xor,
        "delta": count_delta,
        "op": op,
    });
    if let Some(r) = reason {
        if let Some(obj) = detail.as_object_mut() {
            obj.insert("reason".into(), json!(r));
        }
    }
    append_ledger_entry_with_snapshot(
        conn,
        key,
        RAW_SCOPE,
        "raw_state",
        "raw_index",
        action,
        &state_sha,
        recorded_at,
        None,
        &serde_json::to_string(&detail)?,
    )?;
    Ok(())
}

/// Seal the full current `(count, xor)` of `raw_index` into the `raw_index` ledger scope
/// (used on v1->v2 genesis migration and explicit reseal / chain rebuild).
fn seal_raw_index_snapshot(
    conn: &Connection,
    key: Option<&[u8]>,
    action: &str,
    reason: &str,
    recorded_at: &str,
) -> Result<(i64, String)> {
    let cur_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM raw_index", [], |r| r.get(0))
        .unwrap_or(0);
    let cur_xor = compute_raw_index_set_xor(conn)?;
    let state_sha = sha256_hex(&canonical_bytes(&[
        "raw_state:v2",
        &cur_count.to_string(),
        &cur_xor,
    ]));
    let mut detail = json!({
        "raw_count": cur_count,
        "raw_xor": cur_xor,
        "op": action,
    });
    if !reason.is_empty() {
        detail["reason"] = json!(reason);
    }
    append_ledger_entry_with_snapshot(
        conn,
        key,
        RAW_SCOPE,
        "raw_state",
        "raw_index",
        action,
        &state_sha,
        recorded_at,
        None,
        &serde_json::to_string(&detail)?,
    )?;
    Ok((cur_count, cur_xor))
}

/// Record a permanent `manual_restore` checkpoint in `integrity_ledger` (scope `"group"`) so agents
/// always receive an `[INTEGRITY REVIEW DUE]` cue after a backup restore!
pub fn record_restore_checkpoint(
    conn: &mut Connection,
    key: Option<&[u8]>,
    source_label: &str,
    recorded_at: &str,
) -> Result<()> {
    let tx = conn.transaction()?;
    let reason = format!("restored from backup ({source_label})");
    let ck_sha = sha256_hex(&canonical_bytes(&[
        "manual_restore:v2",
        source_label,
        recorded_at,
    ]));
    let detail = json!({
        "reason": reason,
        "source": source_label,
    });
    append_ledger_entry_with_snapshot(
        &tx,
        key,
        "group",
        "ledger_checkpoint",
        "restore",
        "manual_restore",
        &ck_sha,
        recorded_at,
        None,
        &serde_json::to_string(&detail)?,
    )?;
    tx.commit()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Pre-write tamper guard (prevents amend/supersede/retire from laundering tampered rows!)
// ---------------------------------------------------------------------------

/// Verify an entire single scope's `integrity_ledger` chain (prev_chain_hash links, chain_hash
/// MACs, and `integrity_heads` agreement). Fast (<0.2 ms) — prevents tampering with a newer row's
/// `item_id` in order to roll back an older version and launder an amend!
fn verify_scope_chain_intact(conn: &Connection, key: Option<&[u8]>, scope: &str) -> Result<()> {
    let mut stmt = conn.prepare(
        "SELECT seq, item_type, item_id, action, content_sha256, algo, key_fp, prev_chain_hash, chain_hash, detail_json, recorded_at
         FROM integrity_ledger WHERE scope = ?1 ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map(params![scope], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6).unwrap_or_default(),
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9).unwrap_or_default(),
            r.get::<_, String>(10)?,
        ))
    })?;
    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    let active_kfp = key_fingerprint(key);
    let mut prev = GENESIS_PREV_HASH.to_string();
    let mut last: Option<(i64, String)> = None;
    for r in rows {
        let (seq, it, iid, act, csha, algo, kfp, p_hash, c_hash, dj, rec_at) = r?;
        if p_hash != prev {
            return Err(anyhow!(
                "Refusing write: scope `{scope}` ledger chain link broken at seq {seq}"
            ));
        }
        if has_key && (algo != ALGO_HMAC_SHA256 || (!kfp.is_empty() && kfp != active_kfp)) {
            return Err(anyhow!(
                "Refusing write: scope `{scope}` ledger entry at seq {seq} failed HMAC key policy"
            ));
        }
        let exp = compute_chain_hash(
            seq, &algo, &kfp, key, &p_hash, scope, &it, &iid, &act, &csha, &dj, &rec_at,
        )?;
        if exp != c_hash {
            return Err(anyhow!(
                "Refusing write: scope `{scope}` ledger chain_hash authentication failed at seq {seq}"
            ));
        }
        prev = c_hash.clone();
        last = Some((seq, c_hash));
    }
    let head: Option<(i64, String)> = conn
        .query_row(
            "SELECT head_seq, head_hash FROM integrity_heads WHERE scope = ?1",
            params![scope],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    match (last, head) {
        (Some((lseq, lhash)), Some((hseq, hhash))) if lseq == hseq && lhash == hhash => Ok(()),
        (None, None) => Ok(()),
        _ => Err(anyhow!(
            "Refusing write: scope `{scope}` integrity_heads disagrees with ledger tail"
        )),
    }
}

pub fn assert_item_unmodified_before_write(
    conn: &Connection,
    key: Option<&[u8]>,
    item_type: &str,
    item_id: &str,
) -> Result<()> {
    // Also authenticate the item's scope chain so mutating `item_id` on a newer ledger row
    // cannot roll back an item and launder an amend!
    let item_scope: Option<String> = conn
        .query_row(
            "SELECT scope FROM integrity_ledger WHERE item_type = ?1 AND item_id = ?2 ORDER BY seq DESC LIMIT 1",
            params![item_type, item_id],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(ref sc) = item_scope {
        verify_scope_chain_intact(conn, key, sc)?;
    }
    let (status, warn) = verify_single_item(conn, key, item_type, item_id)?;
    if status == "verified" || status == "missing" {
        return Ok(());
    }
    let msg = warn
        .unwrap_or_else(|| format!("{item_type} `{item_id}` failed integrity check ({status})"));
    Err(anyhow!(
        "Refusing to overwrite tampered/unsealed {item_type} `{item_id}` ({status}): {msg}. Inspect via `kiroku_pending(action=\"integrity\")` or `kiroku verify`, then restore or reseal explicitly."
    ))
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
    let tail: Option<(i64, String, String, String)> = conn
        .query_row(
            "SELECT seq, chain_hash, algo, key_fp FROM integrity_ledger WHERE scope = ?1 ORDER BY seq DESC LIMIT 1",
            params![scope],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get::<_, String>(3).unwrap_or_default(),
                ))
            },
        )
        .optional()?;
    let recorded_head: Option<(i64, String)> = conn
        .query_row(
            "SELECT head_seq, head_hash FROM integrity_heads WHERE scope = ?1",
            params![scope],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let algo = active_algo(key);
    let kfp = key_fingerprint(key);

    // Verify ledger tail agrees with integrity_heads AND active key mode BEFORE appending so a normal
    // write never silently launders a truncated ledger or downgrades an HMAC chain!
    match (&tail, &recorded_head) {
        (Some((tseq, thash, talgo, tkfp)), Some((hseq, hhash))) => {
            if tseq != hseq || thash != hhash {
                return Err(anyhow!(
                    "Integrity head mismatch for scope `{scope}` (ledger tail {tseq}/{} vs integrity_heads {hseq}/{}). Refusing to append over damaged ledger — run `kiroku verify`.",
                    short_hash(thash),
                    short_hash(hhash),
                ));
            }
            if talgo == ALGO_HMAC_SHA256
                && (algo != ALGO_HMAC_SHA256 || (!tkfp.is_empty() && tkfp != &kfp))
            {
                return Err(anyhow!(
                    "Refusing to append `{algo}` entry onto existing `hmac-sha256` chain for scope `{scope}` (missing or mismatched KIROKU_INTEGRITY_KEY)."
                ));
            }
            if algo == ALGO_HMAC_SHA256
                && talgo != ALGO_HMAC_SHA256
                && action != "manual_chain_rebuild"
            {
                return Err(anyhow!(
                    "Refusing to append `hmac-sha256` entry onto unkeyed `{talgo}` chain for scope `{scope}` — run `kiroku verify --reseal --force-rebuild-chain` to upgrade cleanly."
                ));
            }
        }
        (None, Some((hseq, _))) => {
            return Err(anyhow!(
                "Integrity ledger wiped for scope `{scope}` (integrity_heads expects seq {hseq}). Refusing to append — run `kiroku verify`."
            ));
        }
        (None, None) if algo != ALGO_HMAC_SHA256 && action != "manual_chain_rebuild" => {
            // Even on a brand-new scope (or raw-only HMAC store), refuse unkeyed writes if the store is HMAC-protected!
            let store_has_hmac: bool = conn
                .query_row(
                    "SELECT 1 FROM integrity_ledger WHERE algo = 'hmac-sha256' LIMIT 1",
                    [],
                    |_| Ok(true),
                )
                .optional()
                .unwrap_or(None)
                .unwrap_or(false)
                || conn
                    .query_row(
                        "SELECT 1 FROM raw_index WHERE content_sha256 LIKE 'hmac:%' LIMIT 1",
                        [],
                        |_| Ok(true),
                    )
                    .optional()
                    .unwrap_or(None)
                    .unwrap_or(false);
            if store_has_hmac {
                return Err(anyhow!(
                    "Refusing to append unkeyed `{algo}` entry to new scope `{scope}` on an HMAC-protected store (missing KIROKU_INTEGRITY_KEY)."
                ));
            }
        }
        _ => {}
    }

    let prev_hash = tail
        .map(|(_, h, _, _)| h)
        .unwrap_or_else(|| GENESIS_PREV_HASH.to_string());
    // Allocate explicit `seq` inside the active transaction so `seq` itself is cryptographically
    // bound into `kiroku-chain-v2` (defeating ledger row renumbering attacks!).
    let seq: i64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) + 1 FROM integrity_ledger",
        [],
        |r| r.get(0),
    )?;
    let chain_hash = compute_chain_hash(
        seq,
        algo,
        &kfp,
        key,
        &prev_hash,
        scope,
        item_type,
        item_id,
        action,
        content_sha256,
        detail_json,
        recorded_at,
    )?;

    let snap_gz: Option<Vec<u8>> = match snapshot {
        Some(v) => Some(compress_snapshot(v)?),
        None => None,
    };

    conn.execute(
        "INSERT INTO integrity_ledger(seq, scope, item_type, item_id, action, content_sha256, algo, key_fp, prev_chain_hash, chain_hash, recorded_at, snapshot_gz, detail_json)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            seq,
            scope,
            item_type,
            item_id,
            action,
            content_sha256,
            algo,
            kfp,
            prev_hash,
            chain_hash,
            recorded_at,
            snap_gz,
            detail_json,
        ],
    )?;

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
    seal_core_section_with_provenance(
        conn,
        key,
        scope,
        section,
        action,
        recorded_at,
        None,
        None,
        "",
    )
}

#[allow(clippy::too_many_arguments)]
pub fn seal_core_section_with_provenance(
    conn: &Connection,
    key: Option<&[u8]>,
    scope: &str,
    section: &str,
    action: &str,
    recorded_at: &str,
    author_agent: Option<&str>,
    source_episode_id: Option<&str>,
    reason: &str,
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
        let detail_json =
            if author_agent.is_some() || source_episode_id.is_some() || !reason.trim().is_empty() {
                serde_json::to_string(&json!({
                    "author_agent": author_agent,
                    "source_episode_id": source_episode_id,
                    "reason": reason.trim(),
                }))?
            } else {
                String::new()
            };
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
            &detail_json,
        )?;
    }
    Ok(())
}

/// Returns true when a legacy v1.1.1 lineage literally named `"user"` exists in `agents` or `episodes`.
pub fn has_legacy_user_lineage(conn: &Connection) -> bool {
    let in_agents: bool = conn
        .query_row(
            "SELECT 1 FROM agents WHERE lower(agent_id) = 'user' LIMIT 1",
            [],
            |_| Ok(true),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or(false);
    if in_agents {
        return true;
    }
    conn.query_row(
        "SELECT 1 FROM episodes WHERE lower(author_agent) = 'user' LIMIT 1",
        [],
        |_| Ok(true),
    )
    .optional()
    .unwrap_or(None)
    .unwrap_or(false)
}

/// Fail-closed check for whether a `core_memory` item (`"user:<section>"`) is a v1.2.0
/// crew-maintained shared User Memory section.
/// - On normal stores with no legacy `"user"` lineage: always `true`.
/// - On upgraded stores containing a legacy `"user"` lineage: `true` ONLY when the latest
///   non-deleted `integrity_ledger` entry for that item has a valid `chain_hash` AND a sealed
///   non-empty `author_agent` other than `"user"` / `"group"`.
pub fn is_shared_user_core_section(conn: &Connection, key: Option<&[u8]>, item_id: &str) -> bool {
    if !has_legacy_user_lineage(conn) {
        return true;
    }
    let row = conn
        .query_row(
            "SELECT seq, algo, key_fp, prev_chain_hash, scope, item_type, item_id, action, \
                    content_sha256, detail_json, recorded_at, chain_hash \
             FROM integrity_ledger \
             WHERE scope = 'user' AND item_type = 'core_memory' AND item_id = ?1 \
               AND action != 'manual_reseal_deleted' \
             ORDER BY seq DESC LIMIT 1",
            params![item_id],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2).unwrap_or_default(),
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                    r.get::<_, String>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, String>(8)?,
                    r.get::<_, String>(9).unwrap_or_default(),
                    r.get::<_, String>(10)?,
                    r.get::<_, String>(11)?,
                ))
            },
        )
        .optional()
        .unwrap_or(None);
    let Some((
        seq,
        algo,
        row_kfp,
        prev_hash,
        scope,
        item_type,
        iid,
        action,
        content_sha,
        detail_json,
        rec_at,
        stored_chain,
    )) = row
    else {
        return false;
    };
    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    if has_key && algo != ALGO_HMAC_SHA256 {
        return false;
    }
    if has_key && !row_kfp.is_empty() && row_kfp != key_fingerprint(key) {
        return false;
    }
    let Ok(expected_chain) = compute_chain_hash(
        seq,
        &algo,
        &row_kfp,
        key,
        &prev_hash,
        &scope,
        &item_type,
        &iid,
        &action,
        &content_sha,
        &detail_json,
        &rec_at,
    ) else {
        return false;
    };
    if expected_chain != stored_chain {
        return false;
    }
    let Ok(det) = serde_json::from_str::<Value>(&detail_json) else {
        return false;
    };
    let Some(ag) = det.get("author_agent").and_then(Value::as_str) else {
        return false;
    };
    let ag_t = ag.trim();
    !ag_t.is_empty()
        && !ag_t.eq_ignore_ascii_case(crate::config::USER_SCOPE)
        && !ag_t.eq_ignore_ascii_case(crate::config::GROUP_SCOPE)
}

/// Walk `scope`'s `integrity_ledger` hash chain in `seq ASC`, cryptographically verifying every
/// chain link, HMAC/anti-downgrade rule, and hash-bound `snapshot_gz` for `core_memory` item
/// `"{scope}:{section}"`. Returns `(all_verified, revisions_newest_first)` where each revision's
/// `content`, `version`, `updated_at`, `author_agent`, `source_episode_id`, and `reason` come
/// strictly from chain-sealed ledger records (never from unsealed `core_memory_history`).
pub fn verified_core_section_history(
    conn: &Connection,
    key: Option<&[u8]>,
    scope: &str,
    section: &str,
) -> Result<(bool, Option<String>, Vec<Value>)> {
    let target_item_id = format!("{scope}:{section}");
    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    let active_kfp = key_fingerprint(key);
    let mut stmt = conn.prepare(
        "SELECT seq, item_type, item_id, action, content_sha256, algo, key_fp, prev_chain_hash, \
                chain_hash, recorded_at, snapshot_gz, detail_json \
         FROM integrity_ledger WHERE scope = ?1 ORDER BY seq ASC",
    )?;
    let rows = stmt.query_map(params![scope], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6).unwrap_or_default(),
            r.get::<_, String>(7)?,
            r.get::<_, String>(8)?,
            r.get::<_, String>(9)?,
            r.get::<_, Option<Vec<u8>>>(10)?,
            r.get::<_, String>(11).unwrap_or_default(),
        ))
    })?;

    let mut running_prev = GENESIS_PREV_HASH.to_string();
    let mut seen_hmac = false;
    let mut ok = true;
    let mut first_err: Option<String> = None;
    let mut revisions: Vec<Value> = Vec::new();

    for row in rows {
        let (
            seq,
            item_type,
            item_id,
            action,
            content_sha,
            algo,
            row_kfp,
            prev_hash,
            stored_chain,
            rec_at,
            snap_gz,
            detail_json,
        ) = row?;

        if algo == ALGO_HMAC_SHA256 {
            seen_hmac = true;
            if has_key && !row_kfp.is_empty() && row_kfp != active_kfp {
                ok = false;
                first_err.get_or_insert_with(|| "hmac_key_mismatch".to_string());
            }
        } else if has_key || seen_hmac {
            ok = false;
            first_err.get_or_insert_with(|| "algo_downgrade_detected".to_string());
        }

        if prev_hash != running_prev {
            ok = false;
            first_err.get_or_insert_with(|| "chain_link_broken".to_string());
        }
        let expected_chain = compute_chain_hash(
            seq,
            &algo,
            &row_kfp,
            key,
            &prev_hash,
            scope,
            &item_type,
            &item_id,
            &action,
            &content_sha,
            &detail_json,
            &rec_at,
        )?;
        if stored_chain != expected_chain {
            ok = false;
            first_err.get_or_insert_with(|| "chain_hash_mismatch".to_string());
        }
        running_prev = stored_chain;

        if item_type == "core_memory"
            && item_id == target_item_id
            && action != "manual_reseal_deleted"
        {
            match verify_snapshot_blob(snap_gz.as_deref(), &content_sha) {
                SnapshotCheck::Verified(snap) => {
                    let det: Value = if detail_json.trim().is_empty() {
                        Value::Null
                    } else {
                        serde_json::from_str(&detail_json).unwrap_or(Value::Null)
                    };
                    let author_agent = det
                        .get("author_agent")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let source_episode_id = det
                        .get("source_episode_id")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let reason = det
                        .get("reason")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    revisions.push(json!({
                        "version": snap["version"].as_i64().unwrap_or(1),
                        "content": snap["content"].as_str().unwrap_or(""),
                        "reason": reason,
                        "updated_at": snap["updated_at"].as_str().unwrap_or(&rec_at),
                        "author_agent": author_agent,
                        "source_episode_id": source_episode_id,
                        "ledger_seq": seq,
                        "action": action,
                    }));
                }
                SnapshotCheck::TamperedOrErased(why) => {
                    ok = false;
                    first_err.get_or_insert_with(|| why.to_string());
                }
            }
        }
    }

    revisions.reverse();
    Ok((ok, first_err, revisions))
}

struct EpisodePrivacyCols {
    has_discreet: bool,
    has_discreet_reason: bool,
    has_challenged_by: bool,
    has_challenge_reason: bool,
    has_promoted_amend_id: bool,
    has_dream_kind: bool,
    has_source_refs_json: bool,
}

fn inspect_episode_privacy_columns(conn: &Connection) -> EpisodePrivacyCols {
    let mut cols = EpisodePrivacyCols {
        has_discreet: false,
        has_discreet_reason: false,
        has_challenged_by: false,
        has_challenge_reason: false,
        has_promoted_amend_id: false,
        has_dream_kind: false,
        has_source_refs_json: false,
    };
    let Ok(mut stmt) = conn.prepare("PRAGMA table_info(episodes)") else {
        return cols;
    };
    let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(1)) else {
        return cols;
    };
    for name in rows.flatten() {
        match name.as_str() {
            "discreet" => cols.has_discreet = true,
            "discreet_reason" => cols.has_discreet_reason = true,
            "discreet_challenged_by" => cols.has_challenged_by = true,
            "discreet_challenge_reason" => cols.has_challenge_reason = true,
            "promoted_from_private_amend_id" => cols.has_promoted_amend_id = true,
            "dream_kind" => cols.has_dream_kind = true,
            "source_refs_json" => cols.has_source_refs_json = true,
            _ => {}
        }
    }
    cols
}

fn episode_select_sql(conn: &Connection, has_rigor: bool, tail: &str) -> String {
    let c = inspect_episode_privacy_columns(conn);
    let e_discreet = if c.has_discreet {
        "COALESCE(discreet, 0) AS discreet"
    } else {
        "0 AS discreet"
    };
    let e_cb = if c.has_challenged_by {
        "discreet_challenged_by"
    } else {
        "NULL AS discreet_challenged_by"
    };
    let e_cr = if c.has_challenge_reason {
        "discreet_challenge_reason"
    } else {
        "NULL AS discreet_challenge_reason"
    };
    let e_dr = if c.has_discreet_reason {
        "discreet_reason"
    } else {
        "NULL AS discreet_reason"
    };
    let e_promo = if c.has_promoted_amend_id {
        "promoted_from_private_amend_id"
    } else {
        "NULL AS promoted_from_private_amend_id"
    };
    let e_dream = if c.has_dream_kind {
        "dream_kind"
    } else {
        "NULL AS dream_kind"
    };
    let e_source_refs = if c.has_source_refs_json {
        "source_refs_json"
    } else {
        "NULL AS source_refs_json"
    };
    let rigor_cols = if has_rigor {
        "epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if"
    } else {
        "NULL AS epistemic_status, NULL AS investigation_status, NULL AS evidence_basis, NULL AS evidence_ref, NULL AS rival_refutation, NULL AS reconsider_if"
    };
    format!(
        "SELECT id, occurred_at, local_date, title, narrative, author_agent, visibility, category,
                reconstructed, archived, pinned, thread_id, tags_json, people_json, projects_json,
                significance, mood, created_at,
                {e_discreet}, {e_cb}, {e_cr}, {e_dr}, {e_promo}, {e_dream}, {e_source_refs},
                {rigor_cols}
         FROM episodes {tail}"
    )
}

#[allow(clippy::too_many_arguments)]
fn attach_privacy_snapshot(
    snap: &mut Value,
    discreet: i64,
    discreet_reason: Option<&str>,
    discreet_challenged_by: Option<&str>,
    discreet_challenge_reason: Option<&str>,
    promoted_from_private_amend_id: Option<i64>,
    dream_kind: Option<&str>,
    source_refs_json: Option<&str>,
) {
    if let Some(obj) = snap.as_object_mut() {
        if discreet != 0 {
            obj.insert("discreet".into(), json!(discreet));
        }
        if let Some(dr) = discreet_reason {
            obj.insert("discreet_reason".into(), json!(dr));
        }
        if let Some(cb) = discreet_challenged_by {
            obj.insert("discreet_challenged_by".into(), json!(cb));
        }
        if let Some(cr) = discreet_challenge_reason {
            obj.insert("discreet_challenge_reason".into(), json!(cr));
        }
        if let Some(pid) = promoted_from_private_amend_id {
            obj.insert("promoted_from_private_amend_id".into(), json!(pid));
        }
        if let Some(dk) = dream_kind {
            obj.insert("dream_kind".into(), json!(dk));
        }
        if let Some(srefs) = source_refs_json
            .map(str::trim)
            .filter(|s| !s.is_empty() && *s != "[]")
        {
            obj.insert("source_refs_json".into(), json!(srefs));
        }
    }
}

pub fn seal_episode_by_id(
    conn: &Connection,
    key: Option<&[u8]>,
    episode_id: &str,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let has_rigor = table_has_column(conn, "episodes", "epistemic_status")?;
    let ev_links = load_item_evidence_links(conn, "episode", episode_id)?;
    let sql = episode_select_sql(conn, has_rigor, "WHERE id = ?1");
    let row = conn
        .query_row(&sql, params![episode_id], |r| {
            let id: String = r.get("id")?;
            let occurred_at: String = r.get("occurred_at")?;
            let local_date: String = r.get("local_date")?;
            let title: String = r.get("title")?;
            let narrative: String = r.get("narrative")?;
            let author: String = r.get("author_agent")?;
            let visibility: String = r.get("visibility")?;
            let category: String = r.get("category")?;
            let reconstructed: i64 = r.get("reconstructed")?;
            let archived: i64 = r.get("archived")?;
            let pinned: i64 = r.get("pinned")?;
            let thread_id: Option<String> = r.get("thread_id")?;
            let tags_json: String = r.get("tags_json")?;
            let people_json: String = r.get("people_json")?;
            let projects_json: String = r.get("projects_json")?;
            let significance: String = r.get("significance")?;
            let mood: Option<String> = r.get("mood")?;
            let created_at: String = r.get("created_at")?;
            let discreet: i64 = r.get("discreet")?;
            let discreet_reason: Option<String> = r.get("discreet_reason")?;
            let discreet_challenged_by: Option<String> = r.get("discreet_challenged_by")?;
            let discreet_challenge_reason: Option<String> = r.get("discreet_challenge_reason")?;
            let promoted_from_private_amend_id: Option<i64> =
                r.get("promoted_from_private_amend_id")?;
            let dream_kind: Option<String> = r.get("dream_kind")?;
            let source_refs_json: Option<String> = r.get("source_refs_json")?;
            let epistemic_status: Option<String> = r.get("epistemic_status")?;
            let investigation_status: Option<String> = r.get("investigation_status")?;
            let evidence_basis: Option<String> = r.get("evidence_basis")?;
            let evidence_ref: Option<String> = r.get("evidence_ref")?;
            let rival_refutation: Option<String> = r.get("rival_refutation")?;
            let reconsider_if: Option<String> = r.get("reconsider_if")?;
            let rigor = RigorSealFields {
                epistemic_status: epistemic_status.as_deref(),
                investigation_status: investigation_status.as_deref(),
                evidence_basis: evidence_basis.as_deref(),
                evidence_ref: evidence_ref.as_deref(),
                rival_refutation: rival_refutation.as_deref(),
                reconsider_if: reconsider_if.as_deref(),
                evidence_links: ev_links.clone(),
            };
            let digest = digest_episode_with_source_refs(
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
                discreet,
                discreet_reason.as_deref(),
                discreet_challenged_by.as_deref(),
                discreet_challenge_reason.as_deref(),
                promoted_from_private_amend_id,
                thread_id.as_deref(),
                &tags_json,
                &people_json,
                &projects_json,
                &significance,
                mood.as_deref(),
                &created_at,
                &rigor,
                dream_kind.as_deref(),
                source_refs_json.as_deref(),
            );
            let mut snap = json!({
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
            attach_privacy_snapshot(
                &mut snap,
                discreet,
                discreet_reason.as_deref(),
                discreet_challenged_by.as_deref(),
                discreet_challenge_reason.as_deref(),
                promoted_from_private_amend_id,
                dream_kind.as_deref(),
                source_refs_json.as_deref(),
            );
            attach_rigor_snapshot(&mut snap, &rigor);
            Ok((author, digest, snap))
        })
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
    let ev_links = load_item_evidence_links(conn, "fact", fact_id)?;
    let row = conn
        .query_row(
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, recorded_at, superseded_by, source_episode_id, notes,
                    epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if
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
                let epistemic_status: Option<String> = r.get(13)?;
                let investigation_status: Option<String> = r.get(14)?;
                let evidence_basis: Option<String> = r.get(15)?;
                let evidence_ref: Option<String> = r.get(16)?;
                let rival_refutation: Option<String> = r.get(17)?;
                let reconsider_if: Option<String> = r.get(18)?;
                let rigor = RigorSealFields {
                    epistemic_status: epistemic_status.as_deref(),
                    investigation_status: investigation_status.as_deref(),
                    evidence_basis: evidence_basis.as_deref(),
                    evidence_ref: evidence_ref.as_deref(),
                    rival_refutation: rival_refutation.as_deref(),
                    reconsider_if: reconsider_if.as_deref(),
                    evidence_links: ev_links.clone(),
                };
                let digest = digest_fact_with_rigor(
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
                    &rigor,
                );
                let mut snap = json!({
                    "item_type": "fact",
                    "id": id,
                    "subject": subject,
                    "predicate": predicate,
                    "object": object,
                    "scope": scope,
                    "author_agent": author,
                    "confidence": confidence,
                    "confidence_bits": confidence.to_bits(),
                    "valid_from": valid_from,
                    "valid_to": valid_to,
                    "recorded_at": rec_at,
                    "superseded_by": superseded_by,
                    "source_episode_id": source_episode_id,
                    "notes": notes,
                });
                attach_rigor_snapshot(&mut snap, &rigor);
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

pub fn seal_epistemic_transition_by_id(
    conn: &Connection,
    key: Option<&[u8]>,
    transition_id: i64,
    action: &str,
    recorded_at: &str,
) -> Result<()> {
    let row = conn
        .query_row(
            "SELECT id, scope, item_type, item_id, actor_agent,
                    from_epistemic_status, to_epistemic_status,
                    from_investigation_status, to_investigation_status,
                    evidence_ref, rival_refutation, reconsider_if, reason, transitioned_at
             FROM epistemic_transitions WHERE id = ?1",
            params![transition_id],
            |r| {
                let id: i64 = r.get(0)?;
                let scope: String = r.get(1)?;
                let target_type: String = r.get(2)?;
                let item_id: String = r.get(3)?;
                let actor: String = r.get(4)?;
                let from_ep: Option<String> = r.get(5)?;
                let to_ep: Option<String> = r.get(6)?;
                let from_inv: Option<String> = r.get(7)?;
                let to_inv: Option<String> = r.get(8)?;
                let ev_ref: Option<String> = r.get(9)?;
                let rival: Option<String> = r.get(10)?;
                let recon: Option<String> = r.get(11)?;
                let reason: String = r.get(12)?;
                let ts: String = r.get(13)?;
                let digest = digest_epistemic_transition(
                    id,
                    &scope,
                    &target_type,
                    &item_id,
                    &actor,
                    from_ep.as_deref(),
                    to_ep.as_deref(),
                    from_inv.as_deref(),
                    to_inv.as_deref(),
                    ev_ref.as_deref(),
                    rival.as_deref(),
                    recon.as_deref(),
                    &reason,
                    &ts,
                );
                let snap = json!({
                    "item_type": "epistemic_transition",
                    "id": id,
                    "scope": scope,
                    "target_item_type": target_type,
                    "item_id": item_id,
                    "actor_agent": actor,
                    "from_epistemic_status": from_ep,
                    "to_epistemic_status": to_ep,
                    "from_investigation_status": from_inv,
                    "to_investigation_status": to_inv,
                    "evidence_ref": ev_ref,
                    "rival_refutation": rival,
                    "reconsider_if": recon,
                    "reason": reason,
                    "transitioned_at": ts,
                });
                Ok((scope, digest, snap))
            },
        )
        .optional()?;
    if let Some((scope, digest, snap)) = row {
        let tid = transition_id.to_string();
        append_ledger_entry_with_snapshot(
            conn,
            key,
            &scope,
            "epistemic_transition",
            &tid,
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
// Monotonic, MAC-authenticated external anchor (<data_dir>/.integrity_heads.json)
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

/// Write `.integrity_heads.json` under an exclusive advisory lock (`.integrity_heads.lock`) to
/// prevent concurrent-writer TOCTOU regressions.
/// The external anchor holds ONLY lagging, monotonic `(scope -> seq, hash)` checkpoints — every
/// semantic and `raw_index` state transition happens atomically inside SQLite transactions!
pub fn sync_anchor_file(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    reset: AnchorReset<'_>,
) -> Result<()> {
    let _anchor_lock =
        crate::daemon::FileLock::acquire_exclusive(&data_dir.join(".integrity_heads.lock"))?;
    let db_heads = read_db_heads(conn)?;
    let kfp = key_fingerprint(key);
    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);

    let merged = match reset {
        AnchorReset::All => db_heads,
        AnchorReset::Scopes(target_scopes) => match load_anchor_file(data_dir) {
            AnchorLoad::Missing => {
                return Err(anyhow!(
                    "Refusing scoped reseal while .integrity_heads.json is missing — run a global `kiroku verify --reseal` instead."
                ));
            }
            AnchorLoad::Corrupt(why) => {
                return Err(anyhow!(
                    "Refusing scoped reseal while .integrity_heads.json is corrupt ({why}) — run a global `kiroku verify --reseal` instead."
                ));
            }
            AnchorLoad::Loaded(anc) => {
                if has_key {
                    let expected_mac = compute_anchor_mac(key.unwrap(), &anc.heads, &kfp);
                    if anc.anchor_mac.is_empty() || anc.anchor_mac != expected_mac {
                        return Err(anyhow!(
                            "Refusing scoped reseal while .integrity_heads.json fails HMAC authentication — run a global `kiroku verify --reseal` instead."
                        ));
                    }
                } else if !anc.anchor_mac.is_empty() {
                    return Err(anyhow!(
                        "Refusing unkeyed scoped reseal on an HMAC-authenticated anchor — supply KIROKU_INTEGRITY_KEY."
                    ));
                }
                if anc.heads.is_empty() {
                    let ledger_rows: i64 = conn
                        .query_row("SELECT COUNT(*) FROM integrity_ledger", [], |r| r.get(0))
                        .unwrap_or(0);
                    if ledger_rows > 0 {
                        return Err(anyhow!(
                            "Refusing scoped reseal while .integrity_heads.json is blank on a populated store — run a global `kiroku verify --reseal` instead."
                        ));
                    }
                }
                let mut out = anc.heads;
                for sc in target_scopes {
                    match db_heads.get(sc) {
                        Some(rec) => {
                            out.insert(sc.clone(), rec.clone());
                        }
                        None => {
                            out.remove(sc);
                        }
                    }
                }
                out
            }
        },
        AnchorReset::None => match load_anchor_file(data_dir) {
            AnchorLoad::Missing | AnchorLoad::Corrupt(_) => {
                // Never silently recreate a deleted or corrupt anchor on a normal write!
                return Ok(());
            }
            AnchorLoad::Loaded(anc) => {
                if has_key {
                    let expected_mac = compute_anchor_mac(key.unwrap(), &anc.heads, &kfp);
                    if anc.anchor_mac.is_empty() || anc.anchor_mac != expected_mac {
                        // Existing anchor failed HMAC auth — refuse to overwrite/re-sign on normal write!
                        return Ok(());
                    }
                } else if !anc.anchor_mac.is_empty() {
                    // Never strip an existing anchor MAC when running without a key!
                    return Ok(());
                }
                if anc.heads.is_empty() {
                    let ledger_rows: i64 = conn
                        .query_row("SELECT COUNT(*) FROM integrity_ledger", [], |r| r.get(0))
                        .unwrap_or(0);
                    if !anc.initialized || ledger_rows > 4 {
                        // Existing anchor was blanked (`heads: {}`) on an already-populated DB — refuse to overwrite!
                        return Ok(());
                    }
                }
                let mut out = anc.heads;
                for (scope, db_rec) in db_heads {
                    match out.get(&scope) {
                        Some(existing) if db_rec.head_seq < existing.head_seq => {
                            // Never regress anchor backwards — preserves rollback alert!
                        }
                        Some(existing)
                            if db_rec.head_seq == existing.head_seq
                                && db_rec.head_hash != existing.head_hash =>
                        {
                            // Never overwrite a hash conflict at the same seq!
                        }
                        Some(existing) => {
                            let chain_contains_anchor: bool = conn
                                .query_row(
                                    "SELECT 1 FROM integrity_ledger WHERE scope = ?1 AND seq = ?2 AND chain_hash = ?3",
                                    params![scope, existing.head_seq, existing.head_hash],
                                    |_| Ok(true),
                                )
                                .optional()
                                .unwrap_or(None)
                                .unwrap_or(false);
                            if chain_contains_anchor {
                                out.insert(scope, db_rec);
                            }
                        }
                        None => {
                            out.insert(scope, db_rec);
                        }
                    }
                }
                out
            }
        },
    };

    let mac = match key {
        Some(k) if !k.is_empty() => compute_anchor_mac(k, &merged, &kfp),
        _ => String::new(),
    };
    let doc = AnchorFile {
        version: 2,
        initialized: true,
        heads: merged,
        anchor_mac: mac,
        key_fp: kfp,
    };
    let path = anchor_path(data_dir);
    let tmp = data_dir.join(format!(
        ".integrity_heads.tmp.{}.{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let body = serde_json::to_string_pretty(&doc)?;
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(&tmp)
        .with_context(|| format!("create {}", tmp.display()))?;
    f.write_all(body.as_bytes())
        .with_context(|| format!("write {}", tmp.display()))?;
    f.sync_all()
        .with_context(|| format!("fsync {}", tmp.display()))?;
    drop(f);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, &path).with_context(|| format!("rename anchor to {}", path.display()))?;
    Ok(())
}

fn load_anchor_file(data_dir: &Path) -> AnchorLoad {
    let path = anchor_path(data_dir);
    if !path.exists() {
        return AnchorLoad::Missing;
    }
    let raw = match fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) => return AnchorLoad::Corrupt(format!("unreadable anchor file: {e}")),
    };
    match serde_json::from_str::<AnchorFile>(&raw) {
        Ok(doc) => AnchorLoad::Loaded(doc),
        Err(e) => AnchorLoad::Corrupt(format!("invalid anchor JSON: {e}")),
    }
}

// ---------------------------------------------------------------------------
// Live semantic snapshot loader, genesis seal & explicit reseal
// ---------------------------------------------------------------------------

fn snapshot_live_semantic_items(
    conn: &Connection,
    scopes_filter: Option<&BTreeSet<String>>,
) -> Result<Vec<LiveSemanticRow>> {
    let mut items: Vec<LiveSemanticRow> = Vec::new();
    let allow = |s: &str| scopes_filter.map(|set| set.contains(s)).unwrap_or(true);
    let episodes_has_rigor = table_has_column(conn, "episodes", "epistemic_status")?;
    let facts_has_rigor = table_has_column(conn, "facts", "epistemic_status")?;
    let all_ev_links = if episodes_has_rigor || facts_has_rigor {
        load_all_evidence_links(conn)?
    } else {
        HashMap::new()
    };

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
        let ep_sql = episode_select_sql(conn, episodes_has_rigor, "ORDER BY occurred_at, id");
        let mut stmt = conn.prepare(&ep_sql)?;
        let rows = stmt.query_map([], |r| {
            let id: String = r.get("id")?;
            let occurred_at: String = r.get("occurred_at")?;
            let local_date: String = r.get("local_date")?;
            let title: String = r.get("title")?;
            let narrative: String = r.get("narrative")?;
            let author: String = r.get("author_agent")?;
            let visibility: String = r.get("visibility")?;
            let category: String = r.get("category")?;
            let reconstructed: i64 = r.get("reconstructed")?;
            let archived: i64 = r.get("archived")?;
            let pinned: i64 = r.get("pinned")?;
            let thread_id: Option<String> = r.get("thread_id")?;
            let tags_json: String = r.get("tags_json")?;
            let people_json: String = r.get("people_json")?;
            let projects_json: String = r.get("projects_json")?;
            let significance: String = r.get("significance")?;
            let mood: Option<String> = r.get("mood")?;
            let created_at: String = r.get("created_at")?;
            let discreet: i64 = r.get("discreet")?;
            let discreet_reason: Option<String> = r.get("discreet_reason")?;
            let discreet_challenged_by: Option<String> = r.get("discreet_challenged_by")?;
            let discreet_challenge_reason: Option<String> = r.get("discreet_challenge_reason")?;
            let promoted_from_private_amend_id: Option<i64> =
                r.get("promoted_from_private_amend_id")?;
            let dream_kind: Option<String> = r.get("dream_kind")?;
            let source_refs_json: Option<String> = r.get("source_refs_json")?;
            let epistemic_status: Option<String> = r.get("epistemic_status")?;
            let investigation_status: Option<String> = r.get("investigation_status")?;
            let evidence_basis: Option<String> = r.get("evidence_basis")?;
            let evidence_ref: Option<String> = r.get("evidence_ref")?;
            let rival_refutation: Option<String> = r.get("rival_refutation")?;
            let reconsider_if: Option<String> = r.get("reconsider_if")?;
            let ev_links = all_ev_links
                .get(&("episode".to_string(), id.clone()))
                .cloned()
                .unwrap_or_default();
            let rigor = RigorSealFields {
                epistemic_status: epistemic_status.as_deref(),
                investigation_status: investigation_status.as_deref(),
                evidence_basis: evidence_basis.as_deref(),
                evidence_ref: evidence_ref.as_deref(),
                rival_refutation: rival_refutation.as_deref(),
                reconsider_if: reconsider_if.as_deref(),
                evidence_links: ev_links,
            };
            let d = digest_episode_with_source_refs(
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
                discreet,
                discreet_reason.as_deref(),
                discreet_challenged_by.as_deref(),
                discreet_challenge_reason.as_deref(),
                promoted_from_private_amend_id,
                thread_id.as_deref(),
                &tags_json,
                &people_json,
                &projects_json,
                &significance,
                mood.as_deref(),
                &created_at,
                &rigor,
                dream_kind.as_deref(),
                source_refs_json.as_deref(),
            );
            let mut snap = json!({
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
            attach_privacy_snapshot(
                &mut snap,
                discreet,
                discreet_reason.as_deref(),
                discreet_challenged_by.as_deref(),
                discreet_challenge_reason.as_deref(),
                promoted_from_private_amend_id,
                dream_kind.as_deref(),
                source_refs_json.as_deref(),
            );
            attach_rigor_snapshot(&mut snap, &rigor);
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
        let fact_sql = if facts_has_rigor {
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, recorded_at, superseded_by, source_episode_id, notes,
                    epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if
             FROM facts ORDER BY recorded_at, id"
        } else {
            "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                    valid_from, valid_to, recorded_at, superseded_by, source_episode_id, notes,
                    NULL, NULL, NULL, NULL, NULL, NULL
             FROM facts ORDER BY recorded_at, id"
        };
        let mut stmt = conn.prepare(fact_sql)?;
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
            let epistemic_status: Option<String> = r.get(13)?;
            let investigation_status: Option<String> = r.get(14)?;
            let evidence_basis: Option<String> = r.get(15)?;
            let evidence_ref: Option<String> = r.get(16)?;
            let rival_refutation: Option<String> = r.get(17)?;
            let reconsider_if: Option<String> = r.get(18)?;
            let ev_links = all_ev_links
                .get(&("fact".to_string(), id.clone()))
                .cloned()
                .unwrap_or_default();
            let rigor = RigorSealFields {
                epistemic_status: epistemic_status.as_deref(),
                investigation_status: investigation_status.as_deref(),
                evidence_basis: evidence_basis.as_deref(),
                evidence_ref: evidence_ref.as_deref(),
                rival_refutation: rival_refutation.as_deref(),
                reconsider_if: reconsider_if.as_deref(),
                evidence_links: ev_links,
            };
            let d = digest_fact_with_rigor(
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
                &rigor,
            );
            let mut snap = json!({
                "item_type": "fact",
                "id": id,
                "subject": subject,
                "predicate": predicate,
                "object": object,
                "scope": scope,
                "author_agent": author,
                "confidence": confidence,
                "confidence_bits": confidence.to_bits(),
                "valid_from": valid_from,
                "valid_to": valid_to,
                "recorded_at": rec_at,
                "superseded_by": superseded_by,
                "source_episode_id": source_episode_id,
                "notes": notes,
            });
            attach_rigor_snapshot(&mut snap, &rigor);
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

    // 7. epistemic_transitions (Schema v4)
    let has_trans_table: bool = conn
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name='epistemic_transitions'",
            [],
            |_| Ok(true),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or(false);
    if has_trans_table {
        let mut stmt = conn.prepare(
            "SELECT id, scope, item_type, item_id, actor_agent,
                    from_epistemic_status, to_epistemic_status,
                    from_investigation_status, to_investigation_status,
                    evidence_ref, rival_refutation, reconsider_if, reason, transitioned_at
             FROM epistemic_transitions ORDER BY id",
        )?;
        let rows = stmt.query_map([], |r| {
            let id: i64 = r.get(0)?;
            let scope: String = r.get(1)?;
            let target_type: String = r.get(2)?;
            let item_id: String = r.get(3)?;
            let actor: String = r.get(4)?;
            let from_ep: Option<String> = r.get(5)?;
            let to_ep: Option<String> = r.get(6)?;
            let from_inv: Option<String> = r.get(7)?;
            let to_inv: Option<String> = r.get(8)?;
            let ev_ref: Option<String> = r.get(9)?;
            let rival: Option<String> = r.get(10)?;
            let recon: Option<String> = r.get(11)?;
            let reason: String = r.get(12)?;
            let ts: String = r.get(13)?;
            let d = digest_epistemic_transition(
                id,
                &scope,
                &target_type,
                &item_id,
                &actor,
                from_ep.as_deref(),
                to_ep.as_deref(),
                from_inv.as_deref(),
                to_inv.as_deref(),
                ev_ref.as_deref(),
                rival.as_deref(),
                recon.as_deref(),
                &reason,
                &ts,
            );
            let snap = json!({
                "item_type": "epistemic_transition",
                "id": id,
                "scope": scope,
                "target_item_type": target_type,
                "item_id": item_id,
                "actor_agent": actor,
                "from_epistemic_status": from_ep,
                "to_epistemic_status": to_ep,
                "from_investigation_status": from_inv,
                "to_investigation_status": to_inv,
                "evidence_ref": ev_ref,
                "rival_refutation": rival,
                "reconsider_if": recon,
                "reason": reason,
                "transitioned_at": ts,
            });
            Ok((scope, id.to_string(), d, snap))
        })?;
        for r in rows {
            let (scope, id, d, snap) = r?;
            if allow(&scope) {
                items.push(LiveSemanticRow {
                    scope,
                    item_type: "epistemic_transition".into(),
                    item_id: id,
                    digest: d,
                    snapshot: snap,
                });
            }
        }
    }

    Ok(items)
}

/// Fast pre-flight check called BEFORE writing pre-migration rollback backups so repeated
/// failed keyed-genesis opens or replay attempts never spam duplicate backup directories!
pub fn check_genesis_seal_preconditions(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    allow_keyed_genesis: bool,
) -> Result<()> {
    let table_exists = |name: &str| -> bool {
        conn.query_row(
            "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1",
            params![name],
            |_| Ok(true),
        )
        .optional()
        .unwrap_or(None)
        .unwrap_or(false)
    };
    let existing_ledger: i64 = if table_exists("integrity_ledger") {
        conn.query_row("SELECT COUNT(*) FROM integrity_ledger", [], |r| r.get(0))
            .unwrap_or(0)
    } else {
        0
    };
    let existing_heads: i64 = if table_exists("integrity_heads") {
        conn.query_row("SELECT COUNT(*) FROM integrity_heads", [], |r| r.get(0))
            .unwrap_or(0)
    } else {
        0
    };
    let existing_v2_mig: i64 = if table_exists("schema_migrations") {
        conn.query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE version >= 2",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0)
    } else {
        0
    };
    let anchor_exists = anchor_path(data_dir).exists();

    if existing_ledger > 0 || existing_heads > 0 || existing_v2_mig > 0 || anchor_exists {
        return Err(anyhow!(
            "Refusing to run genesis_seal migration: integrity metadata already exists (ledger={existing_ledger}, heads={existing_heads}, v2_mig={existing_v2_mig}, anchor={anchor_exists}). Possible PRAGMA user_version downgrade or stale anchor after DB wipe! Inspect with `kiroku verify`, remove stale `.integrity_heads.json` if starting fresh intentionally, or restore from backups/pre-migration/."
        ));
    }

    if !allow_keyed_genesis && key.map(|k| !k.is_empty()).unwrap_or(false) {
        let mut has_data = false;
        for tbl in [
            "core_memory",
            "episodes",
            "chapters",
            "facts",
            "agents",
            "amendment_history",
            "raw_index",
        ] {
            if table_exists(tbl) {
                let cnt: i64 = conn
                    .query_row(&format!("SELECT COUNT(*) FROM {tbl}"), [], |r| r.get(0))
                    .unwrap_or(0);
                if cnt > 0 {
                    has_data = true;
                    break;
                }
            }
        }
        if has_data {
            return Err(anyhow!(
                "Refusing automatic keyed genesis_seal on non-empty pre-v2 store (protects against PRAGMA user_version=1 downgrade replay). Run `kiroku verify --reseal --force-rebuild-chain --reason \"initial keyed seal\"` explicitly to authorize the initial keyed seal."
            ));
        }
    }
    Ok(())
}

/// First-time v1 -> v2 genesis seal. Refuses to launder forged rows if `integrity_ledger`,
/// `integrity_heads`, `.integrity_heads.json`, or a v2+ `schema_migrations` record already exists
/// (blocking the `PRAGMA user_version = 1` replay attack!).
pub fn genesis_seal_v1_upgrade(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    recorded_at: &str,
    allow_keyed_genesis: bool,
) -> Result<(usize, usize)> {
    check_genesis_seal_preconditions(conn, data_dir, key, allow_keyed_genesis)?;

    let live = snapshot_live_semantic_items(conn, None)?;
    let existing_raw: i64 = conn.query_row("SELECT COUNT(*) FROM raw_index", [], |r| r.get(0))?;
    let mut semantic_sealed = 0usize;
    for row in live {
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
            let content = get_raw_content_col(r, 9)?;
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
                &content,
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
    if existing_raw > 0 {
        seal_raw_index_snapshot(conn, key, "genesis_seal", "", recorded_at)?;
    }

    Ok((semantic_sealed, raw_sealed))
}

// ---------------------------------------------------------------------------
// Chain-sealed agent acknowledgment (`integrity_ack`)
// ---------------------------------------------------------------------------

pub fn acknowledge_integrity(
    conn: &mut Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    agent_id: &str,
    up_to_seq: Option<i64>,
    note: &str,
    ack_at: &str,
) -> Result<Value> {
    let tx = conn.transaction()?;
    let max_reseal_seq: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(seq), 0) FROM integrity_ledger
             WHERE action IN (
                'manual_reseal', 'manual_reseal_deleted', 'manual_reseal_raw_deleted',
                'manual_reseal_rollback', 'manual_restore', 'manual_chain_rebuild'
             )",
            [],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let existing_ack_seq: i64 = tx
        .query_row(
            "SELECT ack_seq FROM integrity_acks WHERE agent_id = ?1",
            params![agent_id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(0);
    let max_ledger_seq: i64 = tx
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

    // Avoid appending a no-op `integrity_ack` ledger row when there is nothing new to acknowledge!
    if up_to_seq.is_none() && target_seq <= existing_ack_seq {
        return Ok(json!({
            "acknowledged": true,
            "unchanged": true,
            "agent_id": agent_id,
            "ack_seq": existing_ack_seq,
            "latest_reseal_seq": max_reseal_seq,
            "ack_at": ack_at,
            "note": note.trim(),
        }));
    }

    let detail = json!({
        "ack_seq": target_seq,
        "note": note.trim(),
    });
    let detail_str = serde_json::to_string(&detail)?;
    let ack_sha = sha256_hex(&canonical_bytes(&[
        "integrity_ack:v2",
        agent_id,
        &target_seq.to_string(),
        note.trim(),
        ack_at,
    ]));
    append_ledger_entry_with_snapshot(
        &tx,
        key,
        agent_id,
        "ledger_checkpoint",
        "integrity_ack",
        "integrity_ack",
        &ack_sha,
        ack_at,
        None,
        &detail_str,
    )?;

    tx.execute(
        "INSERT INTO integrity_acks(agent_id, ack_seq, ack_at, note)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(agent_id) DO UPDATE SET
           ack_seq = CASE WHEN excluded.ack_seq > integrity_acks.ack_seq THEN excluded.ack_seq ELSE integrity_acks.ack_seq END,
           ack_at = excluded.ack_at,
           note = CASE WHEN excluded.note != '' THEN excluded.note ELSE integrity_acks.note END",
        params![agent_id, target_seq, ack_at, note.trim()],
    )?;
    let stored: i64 = tx
        .query_row(
            "SELECT ack_seq FROM integrity_acks WHERE agent_id = ?1",
            params![agent_id],
            |r| r.get(0),
        )
        .unwrap_or(target_seq);
    tx.commit()?;
    let _ = sync_anchor_file(conn, data_dir, key, AnchorReset::None);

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
// Verification inside atomic WAL MVCC read snapshot (`SAVEPOINT`)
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
    // Hold a single SQLite WAL read snapshot across ALL SELECTs so concurrent writers
    // never produce mid-commit false positives!
    // If a concurrent process committed the very first write on a fresh DB in the microsecond
    // window before `.integrity_heads.json` was renamed from its initial `heads: {}` state,
    // retry ONCE cleanly outside the savepoint so the fresh anchor & WAL snapshot stay linearizable.
    for attempt in 0..5 {
        conn.execute_batch("SAVEPOINT kiroku_verify_snap")?;
        let res =
            verify_integrity_inner(conn, data_dir, key, scopes_filter, include_raw, ack_agent);
        let _ = conn.execute_batch("RELEASE SAVEPOINT kiroku_verify_snap");
        match res {
            Ok(v)
                if attempt < 4
                    && v["anomalies"]
                        .as_array()
                        .map(|a| {
                            a.len() == 1
                                && a[0]["kind"] == "anchor_wiped"
                                && a[0]["detail"]
                                    .as_str()
                                    .map(|s| s.contains("initialized"))
                                    .unwrap_or(false)
                        })
                        .unwrap_or(false) =>
            {
                std::thread::sleep(std::time::Duration::from_millis(15));
                continue;
            }
            other => return other,
        }
    }
    unreachable!()
}

fn verify_integrity_inner(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    scopes_filter: Option<&BTreeSet<String>>,
    include_raw: bool,
    ack_agent: Option<&str>,
) -> Result<Value> {
    // Load `.integrity_heads.json` BEFORE our first SQLite SELECT acquires the WAL read mark.
    // Since writers commit SQLite *before* renaming the anchor file, `db_seq >= anchor_seq` is
    // guaranteed linearizably under arbitrary concurrent writers (zero false `anchor_head_rollback`!).
    let initial_anchor_load = load_anchor_file(data_dir);

    let mut anomalies: Vec<Value> = Vec::new();
    let mut reseal_count = 0usize;
    let mut unreviewed_reseal_count = 0usize;
    let mut latest_reseal_seq = 0i64;
    let mut latest_reseal_reason = String::new();
    let mut ledger_entries_checked = 0usize;
    let mut live_items_checked = 0usize;
    let mut raw_turns_checked = 0usize;
    let mut snapshots_checked = 0usize;

    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    let active_kfp = key_fingerprint(key);

    // 1. Walk ledger chains grouped by scope
    //    Also track chain-verified `ack_seq` per agent and latest `snapshot_gz` per live item!
    let mut expected_live: HashMap<(String, String, String), (String, Option<Vec<u8>>)> =
        HashMap::new();
    let mut expected_raw_state: Option<(i64, String)> = None;
    let mut computed_heads: BTreeMap<String, (i64, String, String, String)> = BTreeMap::new();
    let mut scope_prev: HashMap<String, String> = HashMap::new();
    let mut scope_seen_hmac: HashMap<String, bool> = HashMap::new();
    let mut chain_ack_seq: HashMap<String, i64> = HashMap::new();
    let mut reseal_events_for_ack: Vec<(i64, String)> = Vec::new();

    {
        let mut stmt = conn.prepare(
            "SELECT seq, scope, item_type, item_id, action, content_sha256, algo, key_fp, prev_chain_hash, chain_hash, recorded_at, snapshot_gz, detail_json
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
                r.get::<_, String>(7).unwrap_or_default(),
                r.get::<_, String>(8)?,
                r.get::<_, String>(9)?,
                r.get::<_, String>(10)?,
                r.get::<_, Option<Vec<u8>>>(11)?,
                r.get::<_, String>(12).unwrap_or_default(),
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
                row_kfp,
                prev_hash,
                stored_chain,
                rec_at,
                snap_gz,
                detail_json,
            ) = r?;
            if let Some(filter) = scopes_filter
                && !filter.contains(&scope)
            {
                continue;
            }
            ledger_entries_checked += 1;

            // Strict anti-downgrade: once HMAC appears in a scope, plain sha256 is forbidden;
            // Strict anti-downgrade:
            // - Within any scope, once hmac-sha256 has appeared, plain sha256 is NEVER allowed.
            // - Whenever a key is configured (`has_key`), EVERY ledger row MUST be hmac-sha256 with matching `key_fp`!
            if algo == ALGO_HMAC_SHA256 {
                scope_seen_hmac.insert(scope.clone(), true);
                if has_key && !row_kfp.is_empty() && row_kfp != active_kfp {
                    anomalies.push(json!({
                        "kind": "hmac_key_mismatch",
                        "scope": scope,
                        "seq": seq,
                        "item_type": item_type,
                        "item_id": item_id,
                        "detail": "integrity_ledger entry was signed with a different KIROKU_INTEGRITY_KEY",
                    }));
                }
            } else if has_key || *scope_seen_hmac.get(&scope).unwrap_or(&false) {
                anomalies.push(json!({
                    "kind": "algo_downgrade_detected",
                    "scope": scope,
                    "seq": seq,
                    "item_type": item_type,
                    "item_id": item_id,
                    "detail": "integrity_ledger entry uses unkeyed sha256 under an HMAC-protected store (possible HMAC downgrade — or run `kiroku verify --reseal --force-rebuild-chain` to upgrade cleanly)",
                }));
            }

            if action == "manual_reseal"
                || action == "manual_reseal_deleted"
                || action == "manual_reseal_raw_deleted"
                || action == "manual_reseal_rollback"
                || action == "manual_restore"
                || action == "manual_chain_rebuild"
            {
                reseal_count += 1;
                if seq > latest_reseal_seq {
                    latest_reseal_seq = seq;
                    if let Ok(dv) = serde_json::from_str::<Value>(&detail_json)
                        && let Some(rsn) = dv.get("reason").and_then(Value::as_str)
                    {
                        latest_reseal_reason = rsn.to_string();
                    }
                }
                reseal_events_for_ack.push((seq, scope.clone()));
            } else if action == "integrity_ack"
                && let Ok(dv) = serde_json::from_str::<Value>(&detail_json)
                && let Some(aseq) = dv.get("ack_seq").and_then(Value::as_i64)
            {
                let cur = chain_ack_seq.entry(scope.clone()).or_insert(0);
                if aseq > *cur {
                    *cur = aseq;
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
                seq,
                &algo,
                &row_kfp,
                key,
                &prev_hash,
                &scope,
                &item_type,
                &item_id,
                &action,
                &content_sha,
                &detail_json,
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
            computed_heads.insert(scope.clone(), (seq, stored_chain, algo, row_kfp));

            if action == "manual_reseal_deleted" {
                expected_live.remove(&(scope, item_type, item_id));
            } else if scope == RAW_SCOPE && item_type == "raw_state" {
                if let Ok(dv) = serde_json::from_str::<Value>(&detail_json)
                    && let (Some(rc), Some(rx)) = (
                        dv.get("raw_count").and_then(Value::as_i64),
                        dv.get("raw_xor").and_then(Value::as_str),
                    )
                {
                    expected_raw_state = Some((rc, rx.to_string()));
                }
            } else if item_type != "ledger_checkpoint" {
                let prev_entry = expected_live.insert(
                    (scope.clone(), item_type.clone(), item_id.clone()),
                    (content_sha, snap_gz),
                );
                // R4: For `scope="user"` `core_memory` sections (whose historical snapshots are
                // served as chain-verified history by `kiroku_read("user", ...)`), also verify
                // superseded historical snapshots during boot/`verify` so boot, verify, and read
                // never disagree on a tampered or erased historical snapshot.
                if scope == crate::config::USER_SCOPE
                    && item_type == "core_memory"
                    && let Some((prev_sha, prev_snap)) = prev_entry
                {
                    snapshots_checked += 1;
                    if let SnapshotCheck::TamperedOrErased(why) =
                        verify_snapshot_blob(prev_snap.as_deref(), &prev_sha)
                    {
                        anomalies.push(json!({
                            "kind": "snapshot_tampered_or_erased",
                            "scope": scope,
                            "item_type": item_type,
                            "item_id": item_id,
                            "reason": why,
                            "detail": format!(
                                "Historical forensic snapshot for {item_type} `{item_id}` was altered or erased ({why})"
                            ),
                        }));
                    }
                }
            }
        }
    }

    // Strict anti-downgrade: when a key IS configured, every non-empty scope head must be hmac-sha256!
    if has_key {
        for (scope, (seq, _, algo, row_kfp)) in &computed_heads {
            if algo != ALGO_HMAC_SHA256 {
                anomalies.push(json!({
                    "kind": "algo_downgrade_detected",
                    "scope": scope,
                    "seq": seq,
                    "detail": format!("KIROKU_INTEGRITY_KEY is configured, but scope `{scope}` ledger head uses unkeyed `{algo}` (possible HMAC downgrade attack — or run `kiroku verify --reseal --force-rebuild-chain` if upgrading an existing unkeyed DB)"),
                }));
            } else if row_kfp != &active_kfp {
                anomalies.push(json!({
                    "kind": "hmac_key_mismatch",
                    "scope": scope,
                    "seq": seq,
                    "detail": format!("scope `{scope}` ledger head fingerprint `{row_kfp}` does not match configured key `{active_kfp}`"),
                }));
            }
        }
    }

    // Verify `integrity_acks` table against chain-sealed `integrity_ack` entries (blocks `UPDATE integrity_acks SET ack_seq=999999`!)
    {
        let mut stmt = conn.prepare("SELECT agent_id, ack_seq FROM integrity_acks")?;
        let ack_rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
        for r in ack_rows {
            let (ag, table_ack) = r?;
            if let Some(filter) = scopes_filter
                && !filter.contains(&ag)
            {
                continue;
            }
            let verified_ack = *chain_ack_seq.get(&ag).unwrap_or(&0);
            if table_ack != verified_ack {
                anomalies.push(json!({
                    "kind": "ack_tampered",
                    "scope": ag,
                    "detail": format!("integrity_acks table ({table_ack}) disagrees with chain-sealed integrity_ack ({verified_ack}) — possible direct SQLite edit to silence review cues"),
                }));
            }
        }
    }

    let ack_seq = ack_agent
        .map(|a| *chain_ack_seq.get(a).unwrap_or(&0))
        .unwrap_or(0);
    if ack_agent.is_some() {
        for (rseq, _) in &reseal_events_for_ack {
            if *rseq > ack_seq {
                unreviewed_reseal_count += 1;
            }
        }
    }

    // 2. Compare computed ledger heads against `integrity_heads` table and external `.integrity_heads.json`,
    //    and verify in-DB transactional `raw_index` state accumulator inside the SAME WAL snapshot!
    let db_heads = read_db_heads(conn)?;
    let cur_raw_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM raw_index", [], |r| r.get(0))
        .unwrap_or(0);
    let check_raw_scope = scopes_filter.map(|f| f.contains(RAW_SCOPE)).unwrap_or(true);
    if check_raw_scope && (expected_raw_state.is_some() || cur_raw_count > 0) {
        let (exp_cnt, exp_xor) = expected_raw_state
            .clone()
            .unwrap_or_else(|| (0, GENESIS_PREV_HASH.to_string()));
        if cur_raw_count < exp_cnt {
            anomalies.push(json!({
                "kind": "raw_index_rows_deleted",
                "scope": RAW_SCOPE,
                "item_type": "raw_index",
                "detail": format!(
                    "raw_index row count dropped from {} (sealed raw_state) to {} — {} raw turn(s) deleted out-of-band",
                    exp_cnt,
                    cur_raw_count,
                    exp_cnt - cur_raw_count
                ),
            }));
        }
        let cur_raw_xor = compute_raw_index_set_xor(conn)?;
        if cur_raw_xor != exp_xor {
            anomalies.push(json!({
                "kind": "raw_index_set_mismatch",
                "scope": RAW_SCOPE,
                "item_type": "raw_index",
                "detail": "raw_index set accumulator disagrees with sealed raw_state ledger entry (raw turns deleted, inserted, or altered out-of-band)",
            }));
        }
    }
    let anchor = match initial_anchor_load {
        AnchorLoad::Loaded(anc) => {
            if has_key {
                let k = key.unwrap();
                let expected_mac = compute_anchor_mac(k, &anc.heads, &active_kfp);
                if anc.anchor_mac.is_empty() || anc.anchor_mac != expected_mac {
                    anomalies.push(json!({
                        "kind": "anchor_mac_mismatch",
                        "scope": "anchor",
                        "detail": ".integrity_heads.json HMAC authentication failed (anchor edited out-of-band or wrong KIROKU_INTEGRITY_KEY)",
                    }));
                }
            }
            if !computed_heads.is_empty() && anc.heads.is_empty() {
                let tag = if anc.initialized {
                    "initialized empty anchor"
                } else {
                    "anchor blanked out-of-band"
                };
                anomalies.push(json!({
                    "kind": "anchor_wiped",
                    "scope": "anchor",
                    "detail": format!(".integrity_heads.json has empty heads while integrity_ledger is non-empty ({tag})"),
                }));
            }
            Some(anc)
        }
        AnchorLoad::Corrupt(why) => {
            anomalies.push(json!({
                "kind": "anchor_corrupt",
                "scope": "anchor",
                "detail": format!(".integrity_heads.json is corrupt or unreadable ({why})"),
            }));
            None
        }
        AnchorLoad::Missing => {
            if !computed_heads.is_empty() || cur_raw_count > 0 {
                anomalies.push(json!({
                    "kind": "anchor_missing",
                    "scope": "anchor",
                    "detail": ".integrity_heads.json is missing while store has sealed entries (deleted out-of-band)",
                }));
            }
            None
        }
    };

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
            (Some((cseq, chash, _, _)), Some(d)) => {
                if d.head_seq != *cseq || d.head_hash != *chash {
                    anomalies.push(json!({
                        "kind": "head_table_mismatch",
                        "scope": scope,
                        "detail": format!("integrity_heads ({}/{}) disagrees with ledger tail ({}/{})", d.head_seq, short_hash(&d.head_hash), cseq, short_hash(chash)),
                    }));
                }
            }
            (Some((cseq, _, _, _)), None) => {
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
                Some((cseq, chash, _, _)) => {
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
                            "detail": format!("DB ledger head hash #{} disagrees with external anchor #{} at seq {cseq}", short_hash(chash), short_hash(&ah.head_hash)),
                        }));
                    } else if *cseq > ah.head_seq {
                        // Verify the anchor's seq/hash is actually an ancestor in our ledger (catches forked/rebuilt chains!)
                        let ancestor_ok: bool = conn
                            .query_row(
                                "SELECT 1 FROM integrity_ledger WHERE scope = ?1 AND seq = ?2 AND chain_hash = ?3",
                                params![scope, ah.head_seq, ah.head_hash],
                                |_| Ok(true),
                            )
                            .optional()
                            .unwrap_or(None)
                            .unwrap_or(false);
                        if !ancestor_ok {
                            anomalies.push(json!({
                                "kind": "anchor_chain_forked",
                                "scope": scope,
                                "detail": format!("DB ledger advanced to seq {cseq} but does not contain external anchor seq {}/#{} (possible ledger rewrite)", ah.head_seq, short_hash(&ah.head_hash)),
                            }));
                        }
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

    // 3. Cross-check live semantic rows AND verify every live row's hash-bound `snapshot_gz`!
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
            Some((exp_sha, snap_gz)) => {
                if exp_sha != &row.digest {
                    anomalies.push(json!({
                        "kind": "content_tampered",
                        "scope": row.scope,
                        "item_type": row.item_type,
                        "item_id": row.item_id,
                        "detail": format!("{} `{}` was modified directly in SQLite (digest mismatch)", row.item_type, row.item_id),
                    }));
                }
                snapshots_checked += 1;
                if let SnapshotCheck::TamperedOrErased(why) =
                    verify_snapshot_blob(snap_gz.as_deref(), exp_sha)
                {
                    anomalies.push(json!({
                        "kind": "snapshot_tampered_or_erased",
                        "scope": row.scope,
                        "item_type": row.item_type,
                        "item_id": row.item_id,
                        "reason": why,
                        "detail": format!("Forensic pre-image snapshot for {} `{}` was altered or erased ({why})", row.item_type, row.item_id),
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

    // 3b. Option C orphan sweep: detect any evidence edge in `causal_links` not owned by a live
    // sealed episode or fact (e.g. direct SQLite INSERT with wrong-case `src_type='Episode'` or ghost `src_id`).
    let check_orphan_edges = scopes_filter
        .map(|set| set.contains("group"))
        .unwrap_or(true);
    if check_orphan_edges && table_exists(conn, "causal_links") {
        let mut stmt = conn.prepare(
            "SELECT src_type, src_id, rel_type, target_id
             FROM causal_links
             WHERE rel_type IN ('derived_from', 'independently_reproduced', 'contradicts', 'supersedes')
               AND NOT (
                   (src_type = 'episode' AND EXISTS (SELECT 1 FROM episodes e WHERE e.id = causal_links.src_id))
                   OR (src_type = 'fact' AND EXISTS (SELECT 1 FROM facts f WHERE f.id = causal_links.src_id))
               )
             ORDER BY src_type ASC, src_id ASC, rel_type ASC, target_id ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        for r in rows {
            let (src_type, src_id, rel_type, target_id) = r?;
            anomalies.push(json!({
                "kind": "unsealed_row_inserted",
                "scope": "group",
                "item_type": "evidence_link",
                "item_id": format!("{src_type}:{src_id}->{rel_type}:{target_id}"),
                "detail": format!(
                    "Unowned evidence edge `{src_type}:{src_id} -[{rel_type}]-> {target_id}` in causal_links is not covered by any sealed episode or fact digest (possible direct SQLite INSERT or orphan edge)"
                ),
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
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let author: String = r.get(5)?;
            // Filter by lineage BEFORE decompressing Zstd content so a corrupted blob in another
            // lineage never breaks or slows a single-lineage verify!
            if let Some(filter) = scopes_filter
                && !filter.contains(&author)
            {
                continue;
            }
            let id: String = r.get(0)?;
            let cid: String = r.get(1)?;
            let step: i64 = r.get(2)?;
            let role: String = r.get(3)?;
            let occ: String = r.get(4)?;
            let model: String = r.get(6)?;
            let title: String = r.get(7)?;
            let ws: String = r.get(8)?;
            let stored: String = r.get(10)?;
            raw_turns_checked += 1;
            let content = match get_raw_content_col(r, 9) {
                Ok(c) => c,
                Err(e) => {
                    anomalies.push(json!({
                        "kind": "raw_index_tampered",
                        "scope": author,
                        "item_type": "raw_index",
                        "item_id": id,
                        "detail": format!("raw_index turn `{id}` corrupt_zstd_or_utf8 content blob ({e})"),
                    }));
                    continue;
                }
            };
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
    for (scope, (seq, hash, algo, _)) in &computed_heads {
        heads_json.insert(
            scope.clone(),
            json!({
                "seq": seq,
                "head_short": short_hash(hash),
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
        "key_fingerprint": active_kfp,
        "ledger_entries_checked": ledger_entries_checked,
        "live_items_checked": live_items_checked,
        "snapshots_checked": snapshots_checked,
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

/// Redact cross-lineage private items (`core_memory`, lineage-scoped `fact`, `amendment`, and
/// private/deleted/unproven `episode`s) inside a `verify_integrity_for_agent` JSON report before
/// returning it from `kiroku_boot` to `caller`. Fail-closed: if an episode in another lineage's
/// scope cannot be proven `visibility == "group"` across both live & latest sealed snapshot, redact it.
pub fn redact_cross_lineage_anomalies(
    conn: &Connection,
    key: Option<&[u8]>,
    caller: &str,
    report: &mut Value,
) {
    let Some(arr) = report.get_mut("anomalies").and_then(Value::as_array_mut) else {
        return;
    };
    for anom in arr.iter_mut() {
        let it = anom
            .get("item_type")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let scope = anom
            .get("scope")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let iid = anom
            .get("item_id")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let is_shared_user_core = scope == crate::config::USER_SCOPE
            && it == "core_memory"
            && is_shared_user_core_section(conn, key, &iid);
        if scope.is_empty()
            || scope == caller
            || scope == "group"
            || is_shared_user_core
            || scope == RAW_SCOPE
            || iid.is_empty()
        {
            continue;
        }
        let should_redact = match it.as_str() {
            "chapter" | "ledger_checkpoint" | "raw_state" | "agent" => false,
            "episode" => {
                let live_vis: Option<String> = conn
                    .query_row(
                        "SELECT visibility FROM episodes WHERE id = ?1",
                        params![&iid],
                        |r| r.get(0),
                    )
                    .optional()
                    .unwrap_or(None);
                let sealed_snap: Option<(String, Option<Vec<u8>>)> = conn
                    .query_row(
                        "SELECT content_sha256, snapshot_gz FROM integrity_ledger
                         WHERE item_type = 'episode' AND item_id = ?1 AND action != 'manual_reseal_deleted'
                         ORDER BY seq DESC LIMIT 1",
                        params![&iid],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()
                    .unwrap_or(None);
                let sealed_vis = sealed_snap.and_then(|(sha, gz)| {
                    match verify_snapshot_blob(gz.as_deref(), &sha) {
                        SnapshotCheck::Verified(v) => v
                            .get("visibility")
                            .and_then(Value::as_str)
                            .map(String::from),
                        SnapshotCheck::TamperedOrErased(_) => None,
                    }
                });
                // Fail-closed: must have at least one verified visibility AND every present visibility must be "group"
                let mut saw_any = false;
                let mut all_group = true;
                if let Some(v) = live_vis {
                    saw_any = true;
                    if v != "group" {
                        all_group = false;
                    }
                }
                if let Some(v) = sealed_vis {
                    saw_any = true;
                    if v != "group" {
                        all_group = false;
                    }
                }
                !(saw_any && all_group)
            }
            _ => true,
        };
        if should_redact && let Some(obj) = anom.as_object_mut() {
            let label = redacted_item_label(&it);
            obj.insert("item_id".into(), json!(label));
            obj.insert(
                "detail".into(),
                json!(format!(
                    "private {it} in another lineage failed integrity check (redacted)"
                )),
            );
        }
    }
}

fn redacted_item_label(item_type: &str) -> &'static str {
    match item_type {
        "episode" => "<private-episode-redacted>",
        "core_memory" => "<private-core-redacted>",
        "fact" => "<private-fact-redacted>",
        "amendment" => "<private-amendment-redacted>",
        "epistemic_transition" => "<private-transition-redacted>",
        "evidence_link" => "<private-evidence-link-redacted>",
        _ => "<private-item-redacted>",
    }
}

/// Budget-bounded forensic report for `kiroku_pending(action="integrity")` & `kiroku verify --forensic`.
/// Verifies ALL scopes (matching `kiroku_boot` so boot and forensic reports never disagree), while
/// redacting private episodes belonging to OTHER lineages when `agent_id = Some(caller)`.
/// Caps detailed items to `limit` (default 5 in MCP) so inline responses stay strictly under 10 KiB.
pub fn forensic_integrity_report(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    agent_id: Option<&str>,
    limit: usize,
    max_bytes: Option<usize>,
) -> Result<Value> {
    conn.execute_batch("SAVEPOINT kiroku_forensic_snap")?;
    let res = forensic_integrity_inner(conn, data_dir, key, agent_id, limit, max_bytes);
    let _ = conn.execute_batch("RELEASE SAVEPOINT kiroku_forensic_snap");
    res
}

fn forensic_integrity_inner(
    conn: &Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    agent_id: Option<&str>,
    limit: usize,
    max_bytes: Option<usize>,
) -> Result<Value> {
    let cap = if max_bytes.is_some() {
        limit.clamp(1, 10)
    } else {
        limit.clamp(1, 50)
    };
    let field_win = if max_bytes.is_some() {
        110
    } else if cap <= 6 {
        160
    } else {
        280
    };

    // Match `boot` scope coverage (ALL scopes!) so `boot` and `kiroku_pending(action="integrity")`
    // NEVER disagree about sibling edits, raw deletions, or scoped reseals!
    // Private episodes belonging to OTHER lineages have their diff/tombstone & ID redacted below.
    let base = verify_integrity_inner(conn, data_dir, key, None, false, agent_id)?;
    let ack_seq = base["ack_seq"].as_i64().unwrap_or(0);

    let live_map: HashMap<(String, String), LiveSemanticRow> =
        snapshot_live_semantic_items(conn, None)?
            .into_iter()
            .map(|r| ((r.item_type.clone(), r.item_id.clone()), r))
            .collect();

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
             ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |r| {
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

    // Fail-closed cross-lineage redaction:
    // For any item owned by ANOTHER lineage's scope (`scope != caller && scope != "group" && scope != RAW_SCOPE`),
    // redact EVERYTHING (`core_memory`, lineage-scoped `fact`, `amendment`, private/unknown `episode`)
    // UNLESS it is a `chapter`/`ledger_checkpoint`/`raw_state`/`agent`, OR an `episode` explicitly
    // proven `visibility == "group"` in the provided snapshot (if `snap_opt` is `None`, fail closed -> true).
    let is_private_other =
        |item_type: &str, scope: &str, item_id: &str, snap_opt: Option<&Value>| -> bool {
            let Some(caller) = agent_id else {
                return false;
            };
            let is_shared_user_core = scope == crate::config::USER_SCOPE
                && item_type == "core_memory"
                && is_shared_user_core_section(conn, key, item_id);
            if scope.is_empty()
                || scope == caller
                || scope == "group"
                || is_shared_user_core
                || scope == RAW_SCOPE
            {
                return false;
            }
            match item_type {
                "chapter" | "ledger_checkpoint" | "raw_state" | "agent" => false,
                "episode" => {
                    snap_opt.and_then(|sv| sv.get("visibility").and_then(Value::as_str))
                        != Some("group")
                }
                _ => true,
            }
        };

    let mut forensic_anomalies: Vec<Value> = Vec::new();
    let mut snapshot_suppression_alerts: Vec<Value> = Vec::new();
    let total_anomalies = base["anomaly_count"].as_u64().unwrap_or(0) as usize;
    let mut anomalies_truncated = base["anomalies_truncated"].as_bool().unwrap_or(false);

    if let Some(arr) = base["anomalies"].as_array() {
        for anom in arr {
            let kind = anom["kind"].as_str().unwrap_or("");
            let it = anom["item_type"].as_str().unwrap_or("");
            let iid = anom["item_id"].as_str().unwrap_or("");
            let anom_scope = anom["scope"].as_str().unwrap_or("");

            if kind == "snapshot_tampered_or_erased" {
                let live_row = live_map.get(&(it.to_string(), iid.to_string()));
                let eff_scope = live_row.map(|l| l.scope.as_str()).unwrap_or(anom_scope);
                let live_priv = is_private_other(it, eff_scope, iid, live_row.map(|l| &l.snapshot));
                let display_id = if live_priv {
                    redacted_item_label(it).to_string()
                } else {
                    clip_str(iid, 96)
                };
                let alert = json!({
                    "kind": "snapshot_tampered_or_erased",
                    "item_type": it,
                    "item_id": display_id,
                    "reason": anom["reason"],
                });
                if snapshot_suppression_alerts.len() < cap {
                    snapshot_suppression_alerts.push(alert.clone());
                }
                if forensic_anomalies.len() < cap {
                    forensic_anomalies.push(alert);
                } else {
                    anomalies_truncated = true;
                }
                continue;
            }

            if forensic_anomalies.len() >= cap {
                anomalies_truncated = true;
                continue;
            }

            let mut enriched = anom.clone();
            let key_pair = (it.to_string(), iid.to_string());

            if kind == "content_tampered" {
                if let (Some(hist), Some(live)) =
                    (item_history.get(&key_pair), live_map.get(&key_pair))
                    && let Some(last) = hist.last()
                {
                    let live_priv = is_private_other(it, &live.scope, iid, Some(&live.snapshot));
                    match verify_snapshot_blob(last.snapshot_gz.as_deref(), &last.content_sha256) {
                        SnapshotCheck::Verified(before_val) => {
                            if live_priv
                                || is_private_other(it, &last.scope, iid, Some(&before_val))
                            {
                                if let Some(obj) = enriched.as_object_mut() {
                                    obj.insert("item_id".into(), json!(redacted_item_label(it)));
                                    obj.insert(
                                        "detail".into(),
                                        json!(format!(
                                            "private {it} in another lineage failed integrity check (redacted)"
                                        )),
                                    );
                                }
                            } else {
                                let diff =
                                    compute_snapshot_diff(&before_val, &live.snapshot, field_win);
                                if let Some(obj) = enriched.as_object_mut() {
                                    obj.insert("snapshot_verified".into(), json!(true));
                                    obj.insert("diff".into(), diff);
                                }
                            }
                        }
                        SnapshotCheck::TamperedOrErased(why) => {
                            if live_priv || is_private_other(it, &last.scope, iid, None) {
                                if let Some(obj) = enriched.as_object_mut() {
                                    obj.insert("item_id".into(), json!(redacted_item_label(it)));
                                    obj.insert(
                                        "detail".into(),
                                        json!(format!(
                                            "private {it} in another lineage failed integrity check (redacted)"
                                        )),
                                    );
                                }
                            }
                            if let Some(obj) = enriched.as_object_mut() {
                                obj.insert("snapshot_verified".into(), json!(false));
                                obj.insert(
                                    "snapshot_alert".into(),
                                    json!("snapshot_tampered_or_erased"),
                                );
                                obj.insert("snapshot_reason".into(), json!(why));
                            }
                        }
                    }
                } else if is_private_other(it, anom_scope, iid, None)
                    && let Some(obj) = enriched.as_object_mut()
                {
                    obj.insert("item_id".into(), json!(redacted_item_label(it)));
                    obj.insert(
                        "detail".into(),
                        json!(format!(
                            "private {it} in another lineage failed integrity check (redacted)"
                        )),
                    );
                }
            } else if kind == "sealed_row_deleted" {
                if let Some(hist) = item_history.get(&key_pair)
                    && let Some(last) = hist.last()
                {
                    match verify_snapshot_blob(last.snapshot_gz.as_deref(), &last.content_sha256) {
                        SnapshotCheck::Verified(before_val) => {
                            if is_private_other(it, &last.scope, iid, Some(&before_val)) {
                                if let Some(obj) = enriched.as_object_mut() {
                                    obj.insert("item_id".into(), json!(redacted_item_label(it)));
                                    obj.insert(
                                        "detail".into(),
                                        json!(format!(
                                            "private {it} in another lineage deleted (redacted)"
                                        )),
                                    );
                                }
                            } else if let Some(obj) = enriched.as_object_mut() {
                                obj.insert("snapshot_verified".into(), json!(true));
                                obj.insert(
                                    "tombstone".into(),
                                    extract_tombstone(&before_val, field_win),
                                );
                            }
                        }
                        SnapshotCheck::TamperedOrErased(why) => {
                            if is_private_other(it, &last.scope, iid, None)
                                && let Some(obj) = enriched.as_object_mut()
                            {
                                obj.insert("item_id".into(), json!(redacted_item_label(it)));
                                obj.insert(
                                    "detail".into(),
                                    json!(format!(
                                        "private {it} in another lineage deleted (redacted)"
                                    )),
                                );
                            }
                            if let Some(obj) = enriched.as_object_mut() {
                                obj.insert("snapshot_verified".into(), json!(false));
                                obj.insert(
                                    "snapshot_alert".into(),
                                    json!("snapshot_tampered_or_erased"),
                                );
                                obj.insert("snapshot_reason".into(), json!(why));
                            }
                        }
                    }
                } else if is_private_other(it, anom_scope, iid, None)
                    && let Some(obj) = enriched.as_object_mut()
                {
                    obj.insert("item_id".into(), json!(redacted_item_label(it)));
                    obj.insert(
                        "detail".into(),
                        json!(format!(
                            "private {it} in another lineage deleted (redacted)"
                        )),
                    );
                }
            } else if kind == "unsealed_row_inserted"
                && let Some(live) = live_map.get(&key_pair)
                && let Some(obj) = enriched.as_object_mut()
            {
                if is_private_other(it, &live.scope, iid, Some(&live.snapshot)) {
                    obj.insert("item_id".into(), json!(redacted_item_label(it)));
                    obj.insert(
                        "detail".into(),
                        json!(format!(
                            "private {it} in another lineage failed integrity check (redacted)"
                        )),
                    );
                } else {
                    obj.insert(
                        "inserted_preview".into(),
                        extract_tombstone(&live.snapshot, field_win),
                    );
                }
            } else if !iid.is_empty()
                && is_private_other(
                    it,
                    anom_scope,
                    iid,
                    live_map.get(&key_pair).map(|l| &l.snapshot),
                )
                && let Some(obj) = enriched.as_object_mut()
            {
                obj.insert("item_id".into(), json!(redacted_item_label(it)));
                obj.insert(
                    "detail".into(),
                    json!(format!(
                        "private {it} in another lineage failed integrity check (redacted)"
                    )),
                );
            }
            forensic_anomalies.push(enriched);
        }
    }

    let mut unreviewed_reseals: Vec<Value> = Vec::new();
    let mut total_unreviewed_reseals = 0usize;
    let mut reseals_truncated = false;

    for entry in &all_entries {
        if agent_id.is_some() && entry.seq <= ack_seq {
            continue;
        }
        if entry.action != "manual_reseal"
            && entry.action != "manual_reseal_deleted"
            && entry.action != "manual_reseal_raw_deleted"
            && entry.action != "manual_reseal_rollback"
            && entry.action != "manual_restore"
            && entry.action != "manual_chain_rebuild"
        {
            continue;
        }
        total_unreviewed_reseals += 1;
        if unreviewed_reseals.len() >= cap {
            reseals_truncated = true;
            continue;
        }

        let detail_v: Value =
            serde_json::from_str(&entry.detail_json).unwrap_or_else(|_| json!({}));
        let raw_reason = detail_v.get("reason").and_then(Value::as_str).unwrap_or("");
        let stated_reason = if max_bytes.is_some() {
            clip_str(raw_reason, 160)
        } else {
            raw_reason.to_string()
        };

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

        // For non-episode private-by-scope types (`core_memory`, lineage `fact`, `amendment`),
        // `is_private_other` immediately returns true; for `episode`, fail closed unless EVERY
        // available snapshot (live + sealed) proves `visibility == "group"`.
        let mut is_priv_entry = if let Some(live) = live_map.get(&key_pair) {
            is_private_other(
                &entry.item_type,
                &entry.scope,
                &entry.item_id,
                Some(&live.snapshot),
            )
        } else if entry.item_type == "episode" {
            // Live row may have been deleted; wait for sealed snapshot check below (defaults fail-closed if missing!)
            false
        } else {
            is_private_other(&entry.item_type, &entry.scope, &entry.item_id, None)
        };
        let mut saw_verified_episode_snap = live_map
            .get(&key_pair)
            .map(|_| entry.item_type == "episode")
            .unwrap_or(false);

        if entry.action == "manual_reseal_deleted" && entry.item_type != "raw_state" {
            if let Some(prev) = prior {
                match verify_snapshot_blob(prev.snapshot_gz.as_deref(), &prev.content_sha256) {
                    SnapshotCheck::Verified(before_val) => {
                        saw_verified_episode_snap = true;
                        if is_private_other(
                            &entry.item_type,
                            &entry.scope,
                            &entry.item_id,
                            Some(&before_val),
                        ) {
                            is_priv_entry = true;
                        }
                        rec["snapshot_verified"] = json!(true);
                        if !is_priv_entry {
                            rec["deleted_tombstone"] = extract_tombstone(&before_val, field_win);
                        }
                    }
                    SnapshotCheck::TamperedOrErased(why) => {
                        if is_private_other(&entry.item_type, &entry.scope, &entry.item_id, None) {
                            is_priv_entry = true;
                        }
                        rec["snapshot_verified"] = json!(false);
                        rec["snapshot_alert"] = json!("snapshot_tampered_or_erased");
                        rec["snapshot_reason"] = json!(why);
                        if snapshot_suppression_alerts.len() < cap {
                            snapshot_suppression_alerts.push(json!({
                                "kind": "snapshot_tampered_or_erased",
                                "seq": prev.seq,
                                "item_type": entry.item_type,
                                "item_id": if is_priv_entry { redacted_item_label(&entry.item_type) } else { &entry.item_id },
                                "reason": why,
                            }));
                        }
                    }
                }
            } else if is_private_other(&entry.item_type, &entry.scope, &entry.item_id, None) {
                is_priv_entry = true;
            }
        } else if entry.item_type != "ledger_checkpoint" && entry.item_type != "raw_state" {
            let after_chk =
                verify_snapshot_blob(entry.snapshot_gz.as_deref(), &entry.content_sha256);
            match (prior, after_chk) {
                (Some(prev), SnapshotCheck::Verified(after_val)) => {
                    saw_verified_episode_snap = true;
                    if is_private_other(
                        &entry.item_type,
                        &entry.scope,
                        &entry.item_id,
                        Some(&after_val),
                    ) {
                        is_priv_entry = true;
                    }
                    match verify_snapshot_blob(prev.snapshot_gz.as_deref(), &prev.content_sha256) {
                        SnapshotCheck::Verified(before_val) => {
                            if is_private_other(
                                &entry.item_type,
                                &entry.scope,
                                &entry.item_id,
                                Some(&before_val),
                            ) {
                                is_priv_entry = true;
                            }
                            rec["snapshot_verified"] = json!(true);
                            if !is_priv_entry {
                                rec["verified_diff"] =
                                    compute_snapshot_diff(&before_val, &after_val, field_win);
                            }
                        }
                        SnapshotCheck::TamperedOrErased(why) => {
                            if is_private_other(
                                &entry.item_type,
                                &entry.scope,
                                &entry.item_id,
                                None,
                            ) {
                                is_priv_entry = true;
                            }
                            rec["snapshot_verified"] = json!(false);
                            rec["snapshot_alert"] = json!("snapshot_tampered_or_erased");
                            rec["snapshot_reason"] = json!(why);
                            if snapshot_suppression_alerts.len() < cap {
                                snapshot_suppression_alerts.push(json!({
                                    "kind": "snapshot_tampered_or_erased",
                                    "seq": prev.seq,
                                    "item_type": entry.item_type,
                                    "item_id": if is_priv_entry { redacted_item_label(&entry.item_type) } else { &entry.item_id },
                                    "reason": why,
                                }));
                            }
                        }
                    }
                }
                (None, SnapshotCheck::Verified(after_val)) => {
                    saw_verified_episode_snap = true;
                    if is_private_other(
                        &entry.item_type,
                        &entry.scope,
                        &entry.item_id,
                        Some(&after_val),
                    ) {
                        is_priv_entry = true;
                    }
                    rec["snapshot_verified"] = json!(true);
                    if !is_priv_entry {
                        rec["verified_diff"] = json!({
                            "summary": "unsealed row resealed (inserted directly in SQLite before reseal)",
                            "inserted_preview": extract_tombstone(&after_val, field_win),
                        });
                    }
                }
                (_, SnapshotCheck::TamperedOrErased(why)) => {
                    if is_private_other(&entry.item_type, &entry.scope, &entry.item_id, None) {
                        is_priv_entry = true;
                    }
                    rec["snapshot_verified"] = json!(false);
                    rec["snapshot_alert"] = json!("snapshot_tampered_or_erased");
                    rec["snapshot_reason"] = json!(why);
                    if snapshot_suppression_alerts.len() < cap {
                        snapshot_suppression_alerts.push(json!({
                            "kind": "snapshot_tampered_or_erased",
                            "seq": entry.seq,
                            "item_type": entry.item_type,
                            "item_id": if is_priv_entry { redacted_item_label(&entry.item_type) } else { &entry.item_id },
                            "reason": why,
                        }));
                    }
                }
            }
        } else if entry.item_type == "raw_state" {
            if let Some(rc) = detail_v.get("raw_count") {
                rec["raw_count"] = rc.clone();
            }
        } else if let Some(raw_cnt) = detail_v.get("raw_turns_resealed") {
            rec["raw_turns_resealed"] = raw_cnt.clone();
        } else if entry.action == "manual_reseal_raw_deleted" {
            rec["anchored_raw_count"] = detail_v["anchored_raw_count"].clone();
            rec["current_raw_count"] = detail_v["current_raw_count"].clone();
            rec["deleted_raw_turns"] = detail_v["deleted_raw_turns"].clone();
        } else if entry.action == "manual_reseal_rollback" {
            rec["anchored_seq"] = detail_v["anchored_seq"].clone();
            rec["db_seq"] = detail_v["db_seq"].clone();
        } else if entry.action == "manual_restore" {
            rec["source"] = detail_v["source"].clone();
        }
        if entry.item_type == "episode"
            && !saw_verified_episode_snap
            && is_private_other(&entry.item_type, &entry.scope, &entry.item_id, None)
        {
            is_priv_entry = true;
        }
        if is_priv_entry {
            rec["item_id"] = json!(redacted_item_label(&entry.item_type));
            rec["redacted"] = json!(true);
        }
        unreviewed_reseals.push(rec);
    }

    let ok_overall =
        base["ok"].as_bool().unwrap_or(false) && snapshot_suppression_alerts.is_empty();
    let stage = if !ok_overall {
        "alert"
    } else if total_unreviewed_reseals > 0 {
        "review_due"
    } else {
        "ok"
    };
    let ag_label = agent_id.unwrap_or("all");

    let build_report = |anoms: &[Value],
                        snaps: &[Value],
                        reseals: &[Value],
                        at: bool,
                        rt: bool|
     -> Value {
        json!({
            "agent_id": ag_label,
            "stage": stage,
            "ok": ok_overall,
            "mode": base["mode"],
            "key_fingerprint": base["key_fingerprint"],
            "ack_seq": ack_seq,
            "latest_reseal_seq": base["latest_reseal_seq"],
            "reseal_count": base["reseal_count"],
            "total_anomalies": total_anomalies,
            "anomalies_truncated": at,
            "active_anomalies": anoms,
            "snapshot_suppression_alerts": snaps,
            "total_unreviewed_reseals": total_unreviewed_reseals,
            "reseals_truncated": rt,
            "unreviewed_reseal_count": total_unreviewed_reseals,
            "unreviewed_reseals": reseals,
            "heads": base["heads"],
            "next_step": match stage {
                "alert" => "Active tampering detected. Inspect diffs/tombstones with user; restore via `kiroku restore` or reseal via `kiroku verify --reseal --reason \"...\"`.".to_string(),
                "review_due" => format!("Compare `stated_reason` against `verified_diff`/`deleted_tombstone`. Once resolved, call kiroku_pending(action=\"acknowledge_integrity\", agent_id=\"{ag_label}\", up_to_seq={}).", base["latest_reseal_seq"].as_i64().unwrap_or(0)),
                _ => "All memories and hash-bound snapshots verified intact.".to_string(),
            },
        })
    };

    let mut out = build_report(
        &forensic_anomalies,
        &snapshot_suppression_alerts,
        &unreviewed_reseals,
        anomalies_truncated,
        reseals_truncated,
    );

    // Enforce hard inline byte ceiling when requested (e.g. MCP < 10 KiB cliff!)
    if let Some(budget) = max_bytes {
        while serde_json::to_string(&out).map(|s| s.len()).unwrap_or(0) > budget {
            if forensic_anomalies.len() > 1 {
                forensic_anomalies.pop();
                anomalies_truncated = true;
            } else if unreviewed_reseals.len() > 1 {
                unreviewed_reseals.pop();
                reseals_truncated = true;
            } else if snapshot_suppression_alerts.len() > 1 {
                snapshot_suppression_alerts.pop();
                anomalies_truncated = true;
            } else if !forensic_anomalies.is_empty() {
                forensic_anomalies.pop();
                anomalies_truncated = true;
            } else if !unreviewed_reseals.is_empty() {
                unreviewed_reseals.pop();
                reseals_truncated = true;
            } else {
                break;
            }
            out = build_report(
                &forensic_anomalies,
                &snapshot_suppression_alerts,
                &unreviewed_reseals,
                anomalies_truncated,
                reseals_truncated,
            );
        }
    }

    Ok(out)
}

/// Fast (<0.1ms) single-item tamper check attached to `kiroku_read` and pre-write tamper guards.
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
                        get_raw_content_col(r, 9).map_err(|e| e.to_string()),
                        r.get::<_, String>(10)?,
                    ))
                },
            )
            .optional()?;
        let Some((id, cid, step, role, occ, author, model, title, ws, content_res, stored)) = row
        else {
            return Ok(("missing".into(), None));
        };
        let content = match content_res {
            Ok(c) => c,
            Err(e) => {
                return Ok((
                    "tampered".into(),
                    Some(format!(
                        "raw_index turn `{item_id}` corrupt_zstd_or_utf8 content blob ({e})"
                    )),
                ));
            }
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

    // Authenticate the latest ledger row's full `chain_hash` (including MAC when keyed!) so
    // editing both the data row AND its ledger `content_sha256` can NEVER return `"verified"`!
    let expected: Option<(i64, String, String, String, String, String, String, String, String, String)> = conn
        .query_row(
            "SELECT seq, scope, action, content_sha256, algo, key_fp, prev_chain_hash, chain_hash, detail_json, recorded_at
             FROM integrity_ledger WHERE item_type = ?1 AND item_id = ?2 ORDER BY seq DESC LIMIT 1",
            params![item_type, item_id],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get::<_, String>(5).unwrap_or_default(),
                    r.get(6)?,
                    r.get(7)?,
                    r.get::<_, String>(8).unwrap_or_default(),
                    r.get(9)?,
                ))
            },
        )
        .optional()?;

    let actual: Option<String> = match item_type {
        "core_memory" => {
            if let Some((sc, sec)) = item_id.split_once(':') {
                conn.query_row(
                    "SELECT content, version, updated_at FROM core_memory WHERE scope = ?1 AND section = ?2",
                    params![sc, sec],
                    |r| {
                        Ok(digest_core_memory(
                            sc,
                            sec,
                            &r.get::<_, String>(0)?,
                            r.get::<_, i64>(1)?,
                            &r.get::<_, String>(2)?,
                        ))
                    },
                )
                .optional()?
            } else {
                None
            }
        }
        "episode" => {
            let has_rigor = table_has_column(conn, "episodes", "epistemic_status")?;
            let ev_links = load_item_evidence_links(conn, "episode", item_id)?;
            let ep_sql = episode_select_sql(conn, has_rigor, "WHERE id = ?1");
            conn.query_row(&ep_sql, params![item_id], |r| {
                let dr: Option<String> = r.get("discreet_reason")?;
                let cb: Option<String> = r.get("discreet_challenged_by")?;
                let cr: Option<String> = r.get("discreet_challenge_reason")?;
                let promo: Option<i64> = r.get("promoted_from_private_amend_id")?;
                let dream_k: Option<String> = r.get("dream_kind")?;
                let source_refs_j: Option<String> = r.get("source_refs_json")?;
                let ep_st: Option<String> = r.get("epistemic_status")?;
                let inv_st: Option<String> = r.get("investigation_status")?;
                let ev_bas: Option<String> = r.get("evidence_basis")?;
                let ev_ref: Option<String> = r.get("evidence_ref")?;
                let rival: Option<String> = r.get("rival_refutation")?;
                let recon: Option<String> = r.get("reconsider_if")?;
                let rigor = RigorSealFields {
                    epistemic_status: ep_st.as_deref(),
                    investigation_status: inv_st.as_deref(),
                    evidence_basis: ev_bas.as_deref(),
                    evidence_ref: ev_ref.as_deref(),
                    rival_refutation: rival.as_deref(),
                    reconsider_if: recon.as_deref(),
                    evidence_links: ev_links.clone(),
                };
                Ok(digest_episode_with_source_refs(
                    &r.get::<_, String>("id")?,
                    &r.get::<_, String>("occurred_at")?,
                    &r.get::<_, String>("local_date")?,
                    &r.get::<_, String>("title")?,
                    &r.get::<_, String>("narrative")?,
                    &r.get::<_, String>("author_agent")?,
                    &r.get::<_, String>("visibility")?,
                    &r.get::<_, String>("category")?,
                    r.get::<_, i64>("reconstructed")?,
                    r.get::<_, i64>("archived")?,
                    r.get::<_, i64>("pinned")?,
                    r.get::<_, i64>("discreet")?,
                    dr.as_deref(),
                    cb.as_deref(),
                    cr.as_deref(),
                    promo,
                    r.get::<_, Option<String>>("thread_id")?.as_deref(),
                    &r.get::<_, String>("tags_json")?,
                    &r.get::<_, String>("people_json")?,
                    &r.get::<_, String>("projects_json")?,
                    &r.get::<_, String>("significance")?,
                    r.get::<_, Option<String>>("mood")?.as_deref(),
                    &r.get::<_, String>("created_at")?,
                    &rigor,
                    dream_k.as_deref(),
                    source_refs_j.as_deref(),
                ))
            })
            .optional()?
        }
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
        "fact" => {
            let ev_links = load_item_evidence_links(conn, "fact", item_id)?;
            conn.query_row(
                "SELECT id, subject, predicate, object, scope, author_agent, confidence,
                        valid_from, valid_to, recorded_at, superseded_by, source_episode_id, notes,
                        epistemic_status, investigation_status, evidence_basis, evidence_ref, rival_refutation, reconsider_if
                 FROM facts WHERE id = ?1",
                params![item_id],
                |r| {
                    let ep_st: Option<String> = r.get(13)?;
                    let inv_st: Option<String> = r.get(14)?;
                    let ev_bas: Option<String> = r.get(15)?;
                    let ev_ref: Option<String> = r.get(16)?;
                    let rival: Option<String> = r.get(17)?;
                    let recon: Option<String> = r.get(18)?;
                    let rigor = RigorSealFields {
                        epistemic_status: ep_st.as_deref(),
                        investigation_status: inv_st.as_deref(),
                        evidence_basis: ev_bas.as_deref(),
                        evidence_ref: ev_ref.as_deref(),
                        rival_refutation: rival.as_deref(),
                        reconsider_if: recon.as_deref(),
                        evidence_links: ev_links.clone(),
                    };
                    Ok(digest_fact_with_rigor(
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
                        &rigor,
                    ))
                },
            )
            .optional()?
        }
        "agent" => conn
            .query_row(
                "SELECT agent_id, display_name, model_family, harness, voice_summary, created_at, updated_at
                 FROM agents WHERE agent_id = ?1",
                params![item_id],
                |r| {
                    Ok(digest_agent(
                        &r.get::<_, String>(0)?,
                        &r.get::<_, String>(1)?,
                        &r.get::<_, String>(2)?,
                        &r.get::<_, String>(3)?,
                        &r.get::<_, String>(4)?,
                        &r.get::<_, String>(5)?,
                        &r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?,
        "amendment" => {
            if let Ok(aid) = item_id.parse::<i64>() {
                conn.query_row(
                    "SELECT id, item_type, item_id, author_agent, previous_title, previous_body,
                            previous_tags_json, previous_pinned, reason, amended_at
                     FROM amendment_history WHERE id = ?1",
                    params![aid],
                    |r| {
                        Ok(digest_amendment(
                            r.get::<_, i64>(0)?,
                            &r.get::<_, String>(1)?,
                            &r.get::<_, String>(2)?,
                            &r.get::<_, String>(3)?,
                            &r.get::<_, String>(4)?,
                            &r.get::<_, String>(5)?,
                            &r.get::<_, String>(6)?,
                            r.get::<_, i64>(7)?,
                            &r.get::<_, String>(8)?,
                            &r.get::<_, String>(9)?,
                        ))
                    },
                )
                .optional()?
            } else {
                None
            }
        }
        "epistemic_transition" => {
            if let Ok(tid) = item_id.parse::<i64>() {
                conn.query_row(
                    "SELECT id, scope, item_type, item_id, actor_agent,
                            from_epistemic_status, to_epistemic_status,
                            from_investigation_status, to_investigation_status,
                            evidence_ref, rival_refutation, reconsider_if, reason, transitioned_at
                     FROM epistemic_transitions WHERE id = ?1",
                    params![tid],
                    |r| {
                        Ok(digest_epistemic_transition(
                            r.get::<_, i64>(0)?,
                            &r.get::<_, String>(1)?,
                            &r.get::<_, String>(2)?,
                            &r.get::<_, String>(3)?,
                            &r.get::<_, String>(4)?,
                            r.get::<_, Option<String>>(5)?.as_deref(),
                            r.get::<_, Option<String>>(6)?.as_deref(),
                            r.get::<_, Option<String>>(7)?.as_deref(),
                            r.get::<_, Option<String>>(8)?.as_deref(),
                            r.get::<_, Option<String>>(9)?.as_deref(),
                            r.get::<_, Option<String>>(10)?.as_deref(),
                            r.get::<_, Option<String>>(11)?.as_deref(),
                            &r.get::<_, String>(12)?,
                            &r.get::<_, String>(13)?,
                        ))
                    },
                )
                .optional()?
            } else {
                None
            }
        }
        _ => None,
    };

    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    let active_kfp = key_fingerprint(key);

    match (expected, actual) {
        (
            Some((
                seq,
                scope,
                action,
                exp,
                algo,
                kfp,
                prev_hash,
                stored_chain,
                detail_json,
                rec_at,
            )),
            Some(act),
        ) => {
            if has_key && algo != ALGO_HMAC_SHA256 {
                return Ok((
                    "algo_downgrade_detected".into(),
                    Some(format!(
                        "{item_type} `{item_id}` ledger entry uses unkeyed `{algo}` while KIROKU_INTEGRITY_KEY is active"
                    )),
                ));
            }
            if has_key && !kfp.is_empty() && kfp != active_kfp {
                return Ok((
                    "hmac_key_mismatch".into(),
                    Some(format!(
                        "{item_type} `{item_id}` was sealed under a different KIROKU_INTEGRITY_KEY"
                    )),
                ));
            }
            match compute_chain_hash(
                seq,
                &algo,
                &kfp,
                key,
                &prev_hash,
                &scope,
                item_type,
                item_id,
                &action,
                &exp,
                &detail_json,
                &rec_at,
            ) {
                Ok(expected_chain) if expected_chain != stored_chain => {
                    let kind = if algo == ALGO_HMAC_SHA256 {
                        "hmac_chain_mismatch"
                    } else {
                        "chain_hash_mismatch"
                    };
                    return Ok((
                        kind.into(),
                        Some(format!(
                            "{item_type} `{item_id}` ledger chain_hash failed authentication (possible ledger tamper or wrong KIROKU_INTEGRITY_KEY)"
                        )),
                    ));
                }
                Err(e) => {
                    return Ok((
                        "hmac_key_missing".into(),
                        Some(format!(
                            "{item_type} `{item_id}` requires KIROKU_INTEGRITY_KEY: {e}"
                        )),
                    ));
                }
                Ok(_) => {}
            }
            if exp == act {
                Ok(("verified".into(), None))
            } else {
                Ok((
                    "tampered".into(),
                    Some(format!(
                        "{item_type} `{item_id}` content digest disagrees with integrity_ledger — possible direct database edit"
                    )),
                ))
            }
        }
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
/// When `force_rebuild_chain` is `true`, rebuilds a damaged/wrong-key chain cleanly while recording
/// permanent `"manual_chain_rebuild"` entries so agents still see the intervention in `[INTEGRITY REVIEW DUE]`.
pub fn reseal_integrity(
    conn: &mut Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    scopes_filter: Option<&BTreeSet<String>>,
    reason: &str,
    recorded_at: &str,
    force_rebuild_chain: bool,
) -> Result<Value> {
    let tx = conn.transaction()?;

    // Pre-mutation guard: never let an unkeyed `--reseal` (without `--force-rebuild-chain`) silently
    // downgrade HMAC-signed ledger or raw_index digests before failing post_verify!
    if !force_rebuild_chain && key.map(|k| k.is_empty()).unwrap_or(true) {
        let has_hmac_ledger: bool = match scopes_filter {
            Some(filter) => filter.iter().any(|sc| {
                tx.query_row(
                    "SELECT 1 FROM integrity_ledger WHERE scope = ?1 AND algo = 'hmac-sha256' LIMIT 1",
                    params![sc],
                    |_| Ok(true),
                )
                .optional()
                .unwrap_or(None)
                .unwrap_or(false)
            }),
            None => tx
                .query_row(
                    "SELECT 1 FROM integrity_ledger WHERE algo = 'hmac-sha256' LIMIT 1",
                    [],
                    |_| Ok(true),
                )
                .optional()
                .unwrap_or(None)
                .unwrap_or(false),
        };
        let has_hmac_raw: bool = match scopes_filter {
            Some(filter) => filter.iter().any(|sc| {
                tx.query_row(
                    "SELECT 1 FROM raw_index WHERE author_agent = ?1 AND content_sha256 LIKE 'hmac:%' LIMIT 1",
                    params![sc],
                    |_| Ok(true),
                )
                .optional()
                .unwrap_or(None)
                .unwrap_or(false)
            }),
            None => tx
                .query_row(
                    "SELECT 1 FROM raw_index WHERE content_sha256 LIKE 'hmac:%' LIMIT 1",
                    [],
                    |_| Ok(true),
                )
                .optional()
                .unwrap_or(None)
                .unwrap_or(false),
        };
        if has_hmac_ledger || has_hmac_raw {
            return Err(anyhow!(
                "Refusing unkeyed `--reseal` on an HMAC-signed store without KIROKU_INTEGRITY_KEY (would downgrade digests). Supply the matching key, or pass `--force-rebuild-chain` intentionally."
            ));
        }
    }

    let anchor_before = load_anchor_file(data_dir);
    let has_key = key.map(|k| !k.is_empty()).unwrap_or(false);
    let kfp_check = key_fingerprint(key);
    // Pre-mutation guard for scoped reseals: NEVER allow a scoped `--reseal --agent X` to proceed
    // when the anchor trust root itself is missing, corrupt, blanked, or fails HMAC auth!
    if scopes_filter.is_some() {
        match &anchor_before {
            AnchorLoad::Missing => {
                return Err(anyhow!(
                    "Refusing scoped reseal while .integrity_heads.json is missing — run a global `kiroku verify --reseal` instead."
                ));
            }
            AnchorLoad::Corrupt(why) => {
                return Err(anyhow!(
                    "Refusing scoped reseal while .integrity_heads.json is corrupt ({why}) — run a global `kiroku verify --reseal` instead."
                ));
            }
            AnchorLoad::Loaded(anc) => {
                if has_key {
                    let expected_mac = compute_anchor_mac(key.unwrap(), &anc.heads, &kfp_check);
                    if anc.anchor_mac.is_empty() || anc.anchor_mac != expected_mac {
                        return Err(anyhow!(
                            "Refusing scoped reseal while .integrity_heads.json fails HMAC authentication — run a global `kiroku verify --reseal` instead."
                        ));
                    }
                } else if !anc.anchor_mac.is_empty() {
                    return Err(anyhow!(
                        "Refusing unkeyed scoped reseal on an HMAC-authenticated anchor — supply KIROKU_INTEGRITY_KEY."
                    ));
                }
                if anc.heads.is_empty() {
                    let ledger_rows: i64 = tx
                        .query_row("SELECT COUNT(*) FROM integrity_ledger", [], |r| r.get(0))
                        .unwrap_or(0);
                    if ledger_rows > 0 {
                        return Err(anyhow!(
                            "Refusing scoped reseal while .integrity_heads.json is blank on a populated store — run a global `kiroku verify --reseal` instead."
                        ));
                    }
                }
            }
        }
    }
    let prev_raw_state = read_latest_raw_state(&tx)?;
    let sealed_raw_count_before = prev_raw_state.map(|(c, _)| c).unwrap_or(0);
    let sealed_raw_xor_before = prev_raw_state
        .map(|(_, x)| hex_encode_32(&x))
        .unwrap_or_else(|| GENESIS_PREV_HASH.to_string());

    if force_rebuild_chain {
        persist_legacy_promotion_cutoffs(&tx, scopes_filter)?;
        if let Some(filter) = scopes_filter {
            for sc in filter {
                tx.execute("DELETE FROM integrity_ledger WHERE scope = ?1", params![sc])?;
                tx.execute("DELETE FROM integrity_heads WHERE scope = ?1", params![sc])?;
                tx.execute(
                    "DELETE FROM integrity_acks WHERE agent_id = ?1",
                    params![sc],
                )?;
            }
        } else {
            tx.execute("DELETE FROM integrity_ledger", [])?;
            tx.execute("DELETE FROM integrity_heads", [])?;
            tx.execute("DELETE FROM integrity_acks", [])?;
        }
        let live = snapshot_live_semantic_items(&tx, scopes_filter)?;
        let mut rebuilt_items = 0usize;
        let detail = serde_json::to_string(&json!({ "reason": reason, "rebuilt_chain": true }))?;
        for row in live {
            append_ledger_entry_with_snapshot(
                &tx,
                key,
                &row.scope,
                &row.item_type,
                &row.item_id,
                "manual_chain_rebuild",
                &row.digest,
                recorded_at,
                Some(&row.snapshot),
                &detail,
            )?;
            rebuilt_items += 1;
        }
        // Also re-seal all raw_index rows under the active key
        let mut raw_updates: Vec<(String, String, String)> = Vec::new();
        {
            let mut stmt = tx.prepare(
                "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                        thread_title, workspace, content, content_sha256
                 FROM raw_index",
            )?;
            let mut rows = stmt.query([])?;
            while let Some(r) = rows.next()? {
                let author: String = r.get(5)?;
                if !scopes_filter.map(|f| f.contains(&author)).unwrap_or(true) {
                    continue;
                }
                let id: String = r.get(0)?;
                let stored: String = r.get(10)?;
                let content = get_raw_content_col(r, 9)?;
                let d = digest_raw_turn(
                    key,
                    &id,
                    &r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    &r.get::<_, String>(3)?,
                    &r.get::<_, String>(4)?,
                    &author,
                    &r.get::<_, String>(6)?,
                    &r.get::<_, String>(7)?,
                    &r.get::<_, String>(8)?,
                    &content,
                );
                raw_updates.push((id, stored, d));
            }
        }
        let raw_resealed = raw_updates.len();
        let mut touched_raw_scope = false;
        if !raw_updates.is_empty() {
            let mut upd = tx.prepare("UPDATE raw_index SET content_sha256 = ?1 WHERE id = ?2")?;
            let mut raw_xor_delta = [0u8; 32];
            for (id, old_sha, new_sha) in &raw_updates {
                upd.execute(params![new_sha, id])?;
                let old_e = raw_index_set_element_hash(id, old_sha);
                let new_e = raw_index_set_element_hash(id, new_sha);
                xor_bytes_in_place(&mut raw_xor_delta, &old_e);
                xor_bytes_in_place(&mut raw_xor_delta, &new_e);
            }
            if scopes_filter.is_some() && raw_xor_delta != [0u8; 32] {
                seal_raw_index_delta_with_action(
                    &tx,
                    key,
                    0,
                    raw_xor_delta,
                    "manual_chain_rebuild",
                    "scoped_rebuild",
                    Some(reason),
                    recorded_at,
                )?;
                touched_raw_scope = true;
            }
        }
        if scopes_filter.is_none() {
            let cur_raw: i64 = tx
                .query_row("SELECT COUNT(*) FROM raw_index", [], |r| r.get(0))
                .unwrap_or(0);
            if cur_raw > 0 {
                seal_raw_index_snapshot(&tx, key, "manual_chain_rebuild", reason, recorded_at)?;
            } else if rebuilt_items == 0 {
                let ck_sha =
                    sha256_hex(&canonical_bytes(&["empty_rebuild:v2", reason, recorded_at]));
                append_ledger_entry_with_snapshot(
                    &tx,
                    key,
                    "group",
                    "ledger_checkpoint",
                    "chain_rebuild",
                    "manual_chain_rebuild",
                    &ck_sha,
                    recorded_at,
                    None,
                    &detail,
                )?;
            }
        }
        tx.commit()?;
        let mut expanded_scopes: BTreeSet<String> = scopes_filter.cloned().unwrap_or_default();
        if touched_raw_scope {
            expanded_scopes.insert(RAW_SCOPE.to_string());
        }
        let anchor_reset = if scopes_filter.is_some() {
            AnchorReset::Scopes(&expanded_scopes)
        } else {
            AnchorReset::All
        };
        sync_anchor_file(conn, data_dir, key, anchor_reset)?;
        let post = verify_integrity(
            conn,
            data_dir,
            key,
            if scopes_filter.is_some() {
                Some(&expanded_scopes)
            } else {
                None
            },
            true,
        )?;
        return Ok(json!({
            "resealed": true,
            "rebuilt_chain": true,
            "reason": reason,
            "resealed_semantic_items": rebuilt_items,
            "acknowledged_deletions": 0,
            "resealed_raw_turns": raw_resealed,
            "post_verify": post,
        }));
    }

    // Re-sync integrity_heads from ledger tail before appending so missing integrity_heads rows don't block reseal
    let kfp = key_fingerprint(key);
    {
        let mut stmt = tx.prepare(
            "SELECT l.scope, l.seq, l.chain_hash, l.algo, l.key_fp, l.recorded_at
             FROM integrity_ledger l
             JOIN (SELECT scope, MAX(seq) AS max_seq FROM integrity_ledger GROUP BY scope) m
               ON l.scope = m.scope AND l.seq = m.max_seq",
        )?;
        let tails: Vec<(String, i64, String, String, String, String)> = stmt
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get::<_, String>(4).unwrap_or_default(),
                    r.get(5)?,
                ))
            })?
            .collect::<std::result::Result<Vec<_>, _>>()?;
        for (sc, seq, hash, algo, rkfp, upd) in tails {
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
                    params![sc, seq, hash, algo, if rkfp.is_empty() { &kfp } else { &rkfp }, upd],
                )?;
            }
        }
    }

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
                } else if it != "ledger_checkpoint" && it != "raw_state" {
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
            Some((exp_sha, snap_gz)) => {
                exp_sha != &row.digest
                    || !matches!(
                        verify_snapshot_blob(snap_gz.as_deref(), exp_sha),
                        SnapshotCheck::Verified(_)
                    )
            }
            None => true,
        };
        if needs_seal {
            let detail = match expected_live.get(&k) {
                Some((exp_sha, prev_gz)) => match verify_snapshot_blob(prev_gz.as_deref(), exp_sha)
                {
                    SnapshotCheck::Verified(before_val) => {
                        let d = compute_snapshot_diff(&before_val, &row.snapshot, 240);
                        json!({ "reason": reason, "snapshot_verified": true, "diff": d })
                    }
                    SnapshotCheck::TamperedOrErased(why) => {
                        json!({ "reason": reason, "snapshot_verified": false, "snapshot_alert": why })
                    }
                },
                None => json!({
                    "reason": reason,
                    "snapshot_verified": true,
                    "diff": { "summary": "unsealed row resealed", "inserted_preview": extract_tombstone(&row.snapshot, 240) }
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
                    json!({ "reason": reason, "snapshot_verified": true, "tombstone": extract_tombstone(&before_val, 240) })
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

    // Re-sync integrity_acks table to chain-verified ack values so tampered integrity_acks rows are healed cleanly
    {
        let mut chain_acks: HashMap<String, i64> = HashMap::new();
        let mut stmt = tx.prepare(
            "SELECT scope, detail_json FROM integrity_ledger WHERE action = 'integrity_ack' ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for r in rows {
            let (sc, dj) = r?;
            if let Ok(v) = serde_json::from_str::<Value>(&dj)
                && let Some(aseq) = v.get("ack_seq").and_then(Value::as_i64)
            {
                let cur = chain_acks.entry(sc).or_insert(0);
                if aseq > *cur {
                    *cur = aseq;
                }
            }
        }
        let mut del = tx.prepare("DELETE FROM integrity_acks WHERE agent_id = ?1")?;
        let mut existing_ags: Vec<String> = Vec::new();
        {
            let mut s2 = tx.prepare("SELECT agent_id FROM integrity_acks")?;
            let r2 = s2.query_map([], |r| r.get::<_, String>(0))?;
            for ag in r2 {
                existing_ags.push(ag?);
            }
        }
        for ag in existing_ags {
            if scopes_filter.map(|f| f.contains(&ag)).unwrap_or(true) {
                match chain_acks.get(&ag) {
                    Some(&aseq) => {
                        tx.execute(
                            "UPDATE integrity_acks SET ack_seq = ?1 WHERE agent_id = ?2",
                            params![aseq, ag],
                        )?;
                    }
                    None => {
                        del.execute(params![ag])?;
                    }
                }
            }
        }
    }

    // Also reseal any tampered/unsealed raw_index rows and update in-DB `raw_state` atomically!
    let mut raw_updates: Vec<(String, String, String)> = Vec::new();
    {
        let mut stmt = tx.prepare(
            "SELECT id, conversation_id, step_index, role, occurred_at, author_agent, model_name,
                    thread_title, workspace, content, content_sha256
             FROM raw_index",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(r) = rows.next()? {
            let author: String = r.get(5)?;
            if !scopes_filter.map(|f| f.contains(&author)).unwrap_or(true) {
                continue;
            }
            let id: String = r.get(0)?;
            let cid: String = r.get(1)?;
            let step: i64 = r.get(2)?;
            let role: String = r.get(3)?;
            let occ: String = r.get(4)?;
            let model: String = r.get(6)?;
            let title: String = r.get(7)?;
            let ws: String = r.get(8)?;
            let content = get_raw_content_col(r, 9)?;
            let stored: String = r.get(10)?;
            let desired = digest_raw_turn(
                key, &id, &cid, step, &role, &occ, &author, &model, &title, &ws, &content,
            );
            if stored != desired {
                raw_updates.push((id, stored, desired));
            }
        }
    }
    let raw_resealed = raw_updates.len();
    let mut touched_raw_scope = false;
    if !raw_updates.is_empty() {
        let mut upd = tx.prepare("UPDATE raw_index SET content_sha256 = ?1 WHERE id = ?2")?;
        let mut raw_xor_delta = [0u8; 32];
        for (id, old_sha, new_sha) in &raw_updates {
            upd.execute(params![new_sha, id])?;
            let old_e = raw_index_set_element_hash(id, old_sha);
            let new_e = raw_index_set_element_hash(id, new_sha);
            xor_bytes_in_place(&mut raw_xor_delta, &old_e);
            xor_bytes_in_place(&mut raw_xor_delta, &new_e);
        }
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
        // Update `raw_index` scope by exact XOR delta on scoped reseals so editing/resealing one
        // agent's raw turn clears the raw mismatch cleanly without hiding other raw deletions!
        if scopes_filter.is_some() {
            seal_raw_index_delta(&tx, key, 0, raw_xor_delta, "scoped_reseal", recorded_at)?;
            touched_raw_scope = true;
        }
    }

    // Record a permanent audit entry if global reseal is acknowledging out-of-band raw_index deletions or divergence!
    let cur_raw_count: i64 = tx
        .query_row("SELECT COUNT(*) FROM raw_index", [], |r| r.get(0))
        .unwrap_or(0);
    let cur_raw_xor_now = compute_raw_index_set_xor(&tx)?;
    let raw_set_diverged = (cur_raw_count > 0 || prev_raw_state.is_some())
        && (cur_raw_count != sealed_raw_count_before || cur_raw_xor_now != sealed_raw_xor_before);
    if scopes_filter.is_none() && (raw_set_diverged || raw_resealed > 0) {
        if sealed_raw_count_before > 0 && cur_raw_count < sealed_raw_count_before {
            let deleted_raw = sealed_raw_count_before - cur_raw_count;
            let ck_sha = sha256_hex(&canonical_bytes(&[
                "raw_deleted_reseal",
                &sealed_raw_count_before.to_string(),
                &cur_raw_count.to_string(),
                reason,
            ]));
            let detail = json!({
                "reason": reason,
                "anchored_raw_count": sealed_raw_count_before,
                "current_raw_count": cur_raw_count,
                "deleted_raw_turns": deleted_raw,
            });
            append_ledger_entry_with_snapshot(
                &tx,
                key,
                "group",
                "ledger_checkpoint",
                "raw_index",
                "manual_reseal_raw_deleted",
                &ck_sha,
                recorded_at,
                None,
                &serde_json::to_string(&detail)?,
            )?;
            acknowledged_deletions += deleted_raw as usize;
        }
        seal_raw_index_snapshot(&tx, key, "manual_reseal", reason, recorded_at)?;
    }

    // Record a permanent `manual_reseal_rollback` checkpoint for any scope where reseal is
    // accepting an anchor rollback, fork, invalid/blanked anchor, or missing/corrupt anchor!
    {
        let db_heads_now = read_db_heads(&tx)?;
        match &anchor_before {
            AnchorLoad::Loaded(anc) => {
                let mut recorded_rollback = false;
                let anchor_mac_invalid = has_key && {
                    let expected = compute_anchor_mac(key.unwrap(), &anc.heads, &kfp_check);
                    anc.anchor_mac.is_empty() || anc.anchor_mac != expected
                };
                let anchor_blanked = anc.heads.is_empty() && !db_heads_now.is_empty();

                for (sc, anc_rec) in &anc.heads {
                    if let Some(f) = scopes_filter
                        && !f.contains(sc)
                    {
                        continue;
                    }
                    let db_seq = db_heads_now.get(sc).map(|r| r.head_seq).unwrap_or(0);
                    let contains_anc: bool = tx
                        .query_row(
                            "SELECT 1 FROM integrity_ledger WHERE scope = ?1 AND seq = ?2 AND chain_hash = ?3",
                            params![sc, anc_rec.head_seq, anc_rec.head_hash],
                            |_| Ok(true),
                        )
                        .optional()
                        .unwrap_or(None)
                        .unwrap_or(false);
                    if db_seq < anc_rec.head_seq || !contains_anc {
                        let ck_sha = sha256_hex(&canonical_bytes(&[
                            "rollback_reseal:v2",
                            sc,
                            &anc_rec.head_seq.to_string(),
                            &db_seq.to_string(),
                            reason,
                        ]));
                        let detail = json!({
                            "reason": reason,
                            "anchored_seq": anc_rec.head_seq,
                            "db_seq": db_seq,
                        });
                        append_ledger_entry_with_snapshot(
                            &tx,
                            key,
                            sc,
                            "ledger_checkpoint",
                            "rollback",
                            "manual_reseal_rollback",
                            &ck_sha,
                            recorded_at,
                            None,
                            &serde_json::to_string(&detail)?,
                        )?;
                        recorded_rollback = true;
                    }
                }
                if scopes_filter.is_none()
                    && !recorded_rollback
                    && (anchor_mac_invalid || anchor_blanked)
                {
                    let ck_sha = sha256_hex(&canonical_bytes(&[
                        "anchor_recovery_reseal:v2",
                        reason,
                        recorded_at,
                    ]));
                    let detail = json!({
                        "reason": reason,
                        "anchored_seq": 0,
                        "db_seq": 0,
                        "anchor_mac_invalid": anchor_mac_invalid,
                        "anchor_blanked": anchor_blanked,
                    });
                    append_ledger_entry_with_snapshot(
                        &tx,
                        key,
                        "group",
                        "ledger_checkpoint",
                        "anchor_recovery",
                        "manual_reseal_rollback",
                        &ck_sha,
                        recorded_at,
                        None,
                        &serde_json::to_string(&detail)?,
                    )?;
                }
            }
            AnchorLoad::Missing | AnchorLoad::Corrupt(_) if scopes_filter.is_none() => {
                let ck_sha = sha256_hex(&canonical_bytes(&[
                    "anchor_recovery_reseal:v2",
                    reason,
                    recorded_at,
                ]));
                let detail = json!({
                    "reason": reason,
                    "anchored_seq": 0,
                    "db_seq": 0,
                });
                append_ledger_entry_with_snapshot(
                    &tx,
                    key,
                    "group",
                    "ledger_checkpoint",
                    "anchor_recovery",
                    "manual_reseal_rollback",
                    &ck_sha,
                    recorded_at,
                    None,
                    &serde_json::to_string(&detail)?,
                )?;
            }
            _ => {}
        }
    }

    tx.commit()?;
    let mut expanded_scopes: BTreeSet<String> = scopes_filter.cloned().unwrap_or_default();
    if touched_raw_scope {
        expanded_scopes.insert(RAW_SCOPE.to_string());
    }
    let anchor_reset = if scopes_filter.is_some() {
        AnchorReset::Scopes(&expanded_scopes)
    } else {
        AnchorReset::All
    };
    sync_anchor_file(conn, data_dir, key, anchor_reset)?;

    let post_scopes: Option<BTreeSet<String>> = if scopes_filter.is_some() {
        let mut ps = expanded_scopes.clone();
        ps.insert(RAW_SCOPE.to_string());
        Some(ps)
    } else {
        None
    };
    let post = verify_integrity(conn, data_dir, key, post_scopes.as_ref(), true)?;
    Ok(json!({
        "resealed": true,
        "rebuilt_chain": false,
        "reason": reason,
        "resealed_semantic_items": resealed_items,
        "acknowledged_deletions": acknowledged_deletions,
        "resealed_raw_turns": raw_resealed,
        "diffs": diff_summaries,
        "post_verify": post,
    }))
}

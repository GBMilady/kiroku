//! Tamper-evident per-lineage SHA-256 / optional HMAC-SHA256 hash chain and epistemic integrity verification.
//!
//! Design:
//! - Every semantic memory write through Kiroku (`core_memory`, `episodes`, `chapters`, `facts`,
//!   `agents`, `amendment_history`) computes a length-prefixed canonical SHA-256 content digest and
//!   appends a chained record to `integrity_ledger` under that item's lineage scope (or `"group"`),
//!   updating `integrity_heads` in SQLite and mirroring the head map to `<data_dir>/.integrity_heads.json`.
//! - `raw_index` rows carry an inline `content_sha256` digest (prefixed `"hmac:"` when keyed) so
//!   out-of-band edits to verbatim transcript history are caught without bloating the semantic ledger.
//! - Default mode (`sha256`) requires zero setup and immediately detects direct `sqlite3` `UPDATE`,
//!   `DELETE`, `INSERT`, silent DB rollback, and bitrot.
//! - Optional keyed mode (`KIROKU_INTEGRITY_KEY`, `KIROKU_INTEGRITY_KEY_FILE`, or `[integrity] key_file`)
//!   upgrades chain & raw-turn digests to RFC 2104 `HMAC-SHA256` so an attacker with write access to
//!   `chronicle.db` cannot forge a valid chain without the external key.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, anyhow};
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
    recorded_at TEXT NOT NULL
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
// Canonical row digest calculators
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

pub fn append_ledger_entry(
    conn: &Connection,
    key: Option<&[u8]>,
    scope: &str,
    item_type: &str,
    item_id: &str,
    action: &str,
    content_sha256: &str,
    recorded_at: &str,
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

    conn.execute(
        "INSERT INTO integrity_ledger(scope, item_type, item_id, action, content_sha256, algo, prev_chain_hash, chain_hash, recorded_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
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
        let item_id = format!("{scope}:{section}");
        append_ledger_entry(
            conn,
            key,
            scope,
            "core_memory",
            &item_id,
            action,
            &digest,
            recorded_at,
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
                let author: String = r.get(5)?;
                let digest = digest_episode(
                    &r.get::<_, String>(0)?,
                    &r.get::<_, String>(1)?,
                    &r.get::<_, String>(2)?,
                    &r.get::<_, String>(3)?,
                    &r.get::<_, String>(4)?,
                    &author,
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
                );
                Ok((author, digest))
            },
        )
        .optional()?;
    if let Some((author, digest)) = row {
        append_ledger_entry(
            conn,
            key,
            &author,
            "episode",
            episode_id,
            action,
            &digest,
            recorded_at,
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
                let author: String = r.get(6)?;
                let digest = digest_chapter(
                    &r.get::<_, String>(0)?,
                    &r.get::<_, String>(1)?,
                    &r.get::<_, String>(2)?,
                    &r.get::<_, String>(3)?,
                    &r.get::<_, String>(4)?,
                    &r.get::<_, String>(5)?,
                    &author,
                    &r.get::<_, String>(7)?,
                    r.get::<_, i64>(8)?,
                    &r.get::<_, String>(9)?,
                    &r.get::<_, String>(10)?,
                    &r.get::<_, String>(11)?,
                );
                Ok((author, digest))
            },
        )
        .optional()?;
    if let Some((author, digest)) = row {
        append_ledger_entry(
            conn,
            key,
            &author,
            "chapter",
            chapter_id,
            action,
            &digest,
            recorded_at,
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
                let scope: String = r.get(4)?;
                let digest = digest_fact(
                    &r.get::<_, String>(0)?,
                    &r.get::<_, String>(1)?,
                    &r.get::<_, String>(2)?,
                    &r.get::<_, String>(3)?,
                    &scope,
                    &r.get::<_, String>(5)?,
                    r.get::<_, f64>(6)?,
                    &r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?.as_deref(),
                    &r.get::<_, String>(9)?,
                    r.get::<_, Option<String>>(10)?.as_deref(),
                    r.get::<_, Option<String>>(11)?.as_deref(),
                    &r.get::<_, String>(12)?,
                );
                Ok((scope, digest))
            },
        )
        .optional()?;
    if let Some((scope, digest)) = row {
        append_ledger_entry(
            conn,
            key,
            &scope,
            "fact",
            fact_id,
            action,
            &digest,
            recorded_at,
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
        .optional()?;
    if let Some(digest) = row {
        append_ledger_entry(
            conn,
            key,
            agent_id,
            "agent",
            agent_id,
            action,
            &digest,
            recorded_at,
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
                let author: String = r.get(3)?;
                let digest = digest_amendment(
                    r.get::<_, i64>(0)?,
                    &r.get::<_, String>(1)?,
                    &r.get::<_, String>(2)?,
                    &author,
                    &r.get::<_, String>(4)?,
                    &r.get::<_, String>(5)?,
                    &r.get::<_, String>(6)?,
                    r.get::<_, i64>(7)?,
                    &r.get::<_, String>(8)?,
                    &r.get::<_, String>(9)?,
                );
                Ok((author, digest))
            },
        )
        .optional()?;
    if let Some((author, digest)) = row {
        let aid = amendment_id.to_string();
        append_ledger_entry(
            conn,
            key,
            &author,
            "amendment",
            &aid,
            action,
            &digest,
            recorded_at,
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
// Idempotent genesis seal (used during v1 -> v2 migration) & explicit reseal
// ---------------------------------------------------------------------------

/// Collect all `(scope, item_type, item_id, content_sha256)` rows currently in the semantic tables.
fn snapshot_live_semantic_items(
    conn: &Connection,
    scopes_filter: Option<&BTreeSet<String>>,
) -> Result<Vec<(String, String, String, String)>> {
    let mut items: Vec<(String, String, String, String)> = Vec::new();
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
                items.push((
                    scope.clone(),
                    "core_memory".into(),
                    format!("{scope}:{section}"),
                    d,
                ));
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
            let author: String = r.get(5)?;
            let d = digest_episode(
                &id,
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &r.get::<_, String>(3)?,
                &r.get::<_, String>(4)?,
                &author,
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
            );
            Ok((author, id, d))
        })?;
        for r in rows {
            let (author, id, d) = r?;
            if allow(&author) {
                items.push((author, "episode".into(), id, d));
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
            let author: String = r.get(6)?;
            let d = digest_chapter(
                &id,
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &r.get::<_, String>(3)?,
                &r.get::<_, String>(4)?,
                &r.get::<_, String>(5)?,
                &author,
                &r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
                &r.get::<_, String>(9)?,
                &r.get::<_, String>(10)?,
                &r.get::<_, String>(11)?,
            );
            Ok((author, id, d))
        })?;
        for r in rows {
            let (author, id, d) = r?;
            if allow(&author) {
                items.push((author, "chapter".into(), id, d));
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
            let scope: String = r.get(4)?;
            let d = digest_fact(
                &id,
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &r.get::<_, String>(3)?,
                &scope,
                &r.get::<_, String>(5)?,
                r.get::<_, f64>(6)?,
                &r.get::<_, String>(7)?,
                r.get::<_, Option<String>>(8)?.as_deref(),
                &r.get::<_, String>(9)?,
                r.get::<_, Option<String>>(10)?.as_deref(),
                r.get::<_, Option<String>>(11)?.as_deref(),
                &r.get::<_, String>(12)?,
            );
            Ok((scope, id, d))
        })?;
        for r in rows {
            let (scope, id, d) = r?;
            if allow(&scope) {
                items.push((scope, "fact".into(), id, d));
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
            let d = digest_agent(
                &id,
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &r.get::<_, String>(3)?,
                &r.get::<_, String>(4)?,
                &r.get::<_, String>(5)?,
                &r.get::<_, String>(6)?,
            );
            Ok((id, d))
        })?;
        for r in rows {
            let (id, d) = r?;
            if allow(&id) {
                items.push((id.clone(), "agent".into(), id, d));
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
            let author: String = r.get(3)?;
            let d = digest_amendment(
                id,
                &r.get::<_, String>(1)?,
                &r.get::<_, String>(2)?,
                &author,
                &r.get::<_, String>(4)?,
                &r.get::<_, String>(5)?,
                &r.get::<_, String>(6)?,
                r.get::<_, i64>(7)?,
                &r.get::<_, String>(8)?,
                &r.get::<_, String>(9)?,
            );
            Ok((author, id.to_string(), d))
        })?;
        for r in rows {
            let (author, id, d) = r?;
            if allow(&author) {
                items.push((author, "amendment".into(), id, d));
            }
        }
    }

    Ok(items)
}

/// Idempotently seal all currently unsealed semantic rows and `raw_index` rows during v1 -> v2 migration.
pub fn genesis_seal_unsealed(
    conn: &Connection,
    key: Option<&[u8]>,
    recorded_at: &str,
) -> Result<(usize, usize)> {
    // Load existing latest ledger entries so re-running migration is 100% idempotent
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
    for (scope, item_type, item_id, digest) in live {
        if existing.contains_key(&(item_type.clone(), item_id.clone())) {
            continue;
        }
        append_ledger_entry(
            conn,
            key,
            &scope,
            &item_type,
            &item_id,
            "genesis_seal",
            &digest,
            recorded_at,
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
    let mut anomalies: Vec<Value> = Vec::new();
    let mut reseal_count = 0usize;
    let mut ledger_entries_checked = 0usize;
    let mut live_items_checked = 0usize;
    let mut raw_turns_checked = 0usize;

    // 1. Walk ledger chains grouped by scope
    let mut expected_live: HashMap<(String, String, String), String> = HashMap::new(); // (scope, item_type, item_id) -> sha256
    let mut deleted_markers: HashMap<(String, String, String), bool> = HashMap::new();
    let mut computed_heads: BTreeMap<String, (i64, String, String)> = BTreeMap::new();
    let mut scope_prev: HashMap<String, String> = HashMap::new();

    {
        let mut stmt = conn.prepare(
            "SELECT seq, scope, item_type, item_id, action, content_sha256, algo, prev_chain_hash, chain_hash, recorded_at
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
            ) = r?;
            if let Some(filter) = scopes_filter
                && !filter.contains(&scope)
            {
                continue;
            }
            ledger_entries_checked += 1;
            if action == "manual_reseal" || action == "manual_reseal_deleted" {
                reseal_count += 1;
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
                expected_live.remove(&(scope.clone(), item_type.clone(), item_id.clone()));
                deleted_markers.insert((scope, item_type, item_id), true);
            } else if item_type != "ledger_checkpoint" {
                deleted_markers.remove(&(scope.clone(), item_type.clone(), item_id.clone()));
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
    for (scope, item_type, item_id, actual_sha) in live_items {
        live_items_checked += 1;
        let k = (scope.clone(), item_type.clone(), item_id.clone());
        match expected_live.get(&k) {
            Some(exp_sha) => {
                if exp_sha != &actual_sha {
                    anomalies.push(json!({
                        "kind": "content_tampered",
                        "scope": scope,
                        "item_type": item_type,
                        "item_id": item_id,
                        "detail": format!("{item_type} `{item_id}` was modified directly in SQLite (digest mismatch)"),
                    }));
                }
            }
            None => {
                anomalies.push(json!({
                    "kind": "unsealed_row_inserted",
                    "scope": scope,
                    "item_type": item_type,
                    "item_id": item_id,
                    "detail": format!("{item_type} `{item_id}` exists in SQLite with no sealed entry in integrity_ledger (possible direct INSERT)"),
                }));
            }
        }
        seen_live.insert(k, actual_sha);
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
    // Cap returned detail list to keep JSON outputs bounded on catastrophic corruption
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
        "anomaly_count": total_anomalies,
        "anomalies_truncated": truncated,
        "anomalies": anomalies,
        "heads": heads_json,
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
/// Appends permanent `"manual_reseal"` / `"manual_reseal_deleted"` records to `integrity_ledger` so
/// agents remain permanently aware that a manual DB intervention occurred.
pub fn reseal_integrity(
    conn: &mut Connection,
    data_dir: &Path,
    key: Option<&[u8]>,
    scopes_filter: Option<&BTreeSet<String>>,
    reason: &str,
    recorded_at: &str,
) -> Result<Value> {
    let tx = conn.transaction()?;

    // Collect latest expected semantic digests
    let mut expected_live: HashMap<(String, String, String), String> = HashMap::new();
    {
        let mut stmt = tx.prepare(
            "SELECT scope, item_type, item_id, action, content_sha256 FROM integrity_ledger ORDER BY seq ASC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
            ))
        })?;
        for r in rows {
            let (scope, it, iid, act, sha) = r?;
            if scopes_filter.map(|f| f.contains(&scope)).unwrap_or(true) {
                if act == "manual_reseal_deleted" {
                    expected_live.remove(&(scope, it, iid));
                } else if it != "ledger_checkpoint" {
                    expected_live.insert((scope, it, iid), sha);
                }
            }
        }
    }

    let live = snapshot_live_semantic_items(&tx, scopes_filter)?;
    let mut live_keys: HashMap<(String, String, String), String> = HashMap::new();
    let mut resealed_items = 0usize;
    let mut acknowledged_deletions = 0usize;

    for (scope, item_type, item_id, actual_sha) in live {
        let k = (scope.clone(), item_type.clone(), item_id.clone());
        let needs_seal = match expected_live.get(&k) {
            Some(exp) => exp != &actual_sha,
            None => true,
        };
        if needs_seal {
            append_ledger_entry(
                &tx,
                key,
                &scope,
                &item_type,
                &item_id,
                "manual_reseal",
                &actual_sha,
                recorded_at,
            )?;
            resealed_items += 1;
        }
        live_keys.insert(k, actual_sha);
    }

    for (scope, item_type, item_id) in expected_live.keys() {
        if !live_keys.contains_key(&(scope.clone(), item_type.clone(), item_id.clone())) {
            let tomb_sha = sha256_hex(&canonical_bytes(&["deleted", item_type, item_id, reason]));
            append_ledger_entry(
                &tx,
                key,
                scope,
                item_type,
                item_id,
                "manual_reseal_deleted",
                &tomb_sha,
                recorded_at,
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

    // If raw_index or key changed with no semantic edits, still stamp a visible manual_reseal checkpoint
    if resealed_items == 0 && acknowledged_deletions == 0 && raw_resealed > 0 {
        let ck_sha = sha256_hex(&canonical_bytes(&[
            "raw_reseal",
            &raw_resealed.to_string(),
            reason,
        ]));
        let scope_label = scopes_filter
            .and_then(|s| s.iter().next().cloned())
            .unwrap_or_else(|| "group".to_string());
        append_ledger_entry(
            &tx,
            key,
            &scope_label,
            "ledger_checkpoint",
            "raw_index",
            "manual_reseal",
            &ck_sha,
            recorded_at,
        )?;
    }

    // Ensure integrity_heads accurately reflects the tail of integrity_ledger for all scopes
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
        "post_verify": post,
    }))
}

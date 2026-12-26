//! Integration & ablation test suite for Kiroku v1.4.0 Opt-In Research Rigor Layer,
//! Evidence Genealogy (Option C sealing), First-Class Status Transitions & Taste-Driven Sleep Discovery
//! (GBMilady/kiroku#12).

use std::fs;
use std::path::PathBuf;

use chrono::{Duration, Utc};
use serde_json::{Value, json};
use tempfile::TempDir;

use kiroku::config::ChronicleConfig;
use kiroku::mcp::{CallContext, call_tool};
use kiroku::models::EvidenceLink;
use kiroku::setup::run_doctor;
use kiroku::storage::{
    AmendOpts, CURRENT_SCHEMA_VERSION, ChronicleStore, FactRigorOpts, RecordEpisodeOpts, SearchOpts,
};

fn test_cfg(dir: &TempDir, rigor_mode: &str) -> ChronicleConfig {
    let mut cfg = ChronicleConfig::for_test(dir.path().to_path_buf());
    cfg.default_agent_id = "neon".to_string();
    cfg.user_aliases = vec!["user".to_string(), "kirtaner".to_string()];
    cfg.rigor.mode = rigor_mode.to_string();
    cfg
}

fn call_mcp_json(store: &ChronicleStore, tool: &str, args: Value, agent: &str) -> (Value, bool) {
    let ctx = CallContext {
        default_agent_id: agent.to_string(),
        thread_id: None,
        brief_budget: Some(8192),
    };
    let (text, is_err) = call_tool(store, tool, &args, &ctx);
    if is_err {
        (json!({ "error": text }), true)
    } else {
        (
            serde_json::from_str(&text).unwrap_or(Value::String(text)),
            false,
        )
    }
}

fn iso_days_ago(days: i64) -> String {
    (Utc::now() - Duration::days(days))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn iso_hours_ago(hours: i64) -> String {
    (Utc::now() - Duration::hours(hours))
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string()
}

fn date_days_ago(days: i64) -> String {
    (Utc::now() - Duration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

#[test]
fn test_v3_to_v4_migration_preserves_v2_digests_and_downgrade_guard() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp, "off");

    let (ep_id, fact_id) = {
        let store = ChronicleStore::open(cfg.clone()).unwrap();
        let ep = store
            .record_episode(
                "Pre-v4 Legacy Episode",
                "Recorded before Research Rigor existed.",
                RecordEpisodeOpts {
                    author_agent: Some("neon"),
                    visibility: "group",
                    category: "engineering",
                    embed: true,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        let fv = store
            .fact_set(
                "Kiroku",
                "status",
                "v1.3.0 baseline",
                "group",
                Some("neon"),
                None,
                None,
                Some(&ep.id),
                1.0,
                "",
                true,
                true,
            )
            .unwrap();
        assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);
        (ep.id, fv["fact"]["id"].as_str().unwrap().to_string())
    };

    // Build a genuine Schema v3 database (preserving PKs, NOT NULL, defaults, indexes — no v4 columns/tables)
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute_batch(
            r#"
            DROP TABLE IF EXISTS epistemic_transitions;
            DROP TABLE IF EXISTS rigor_cues;
            DROP INDEX IF EXISTS idx_episodes_rigor;
            DROP INDEX IF EXISTS idx_facts_rigor;
            CREATE TABLE episodes_v3 (
                id TEXT PRIMARY KEY,
                occurred_at TEXT NOT NULL,
                local_date TEXT NOT NULL,
                title TEXT NOT NULL,
                narrative TEXT NOT NULL,
                author_agent TEXT NOT NULL DEFAULT 'neon',
                visibility TEXT NOT NULL DEFAULT 'group',
                category TEXT NOT NULL DEFAULT 'engineering',
                reconstructed INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                pinned INTEGER NOT NULL DEFAULT 0,
                thread_id TEXT,
                tags_json TEXT NOT NULL DEFAULT '[]',
                people_json TEXT NOT NULL DEFAULT '[]',
                projects_json TEXT NOT NULL DEFAULT '[]',
                significance TEXT NOT NULL DEFAULT 'medium',
                mood TEXT,
                created_at TEXT NOT NULL
            );
            INSERT INTO episodes_v3 SELECT id, occurred_at, local_date, title, narrative,
                author_agent, visibility, category, reconstructed, archived, pinned, thread_id,
                tags_json, people_json, projects_json, significance, mood, created_at FROM episodes;
            DROP TABLE episodes;
            ALTER TABLE episodes_v3 RENAME TO episodes;
            CREATE TABLE facts_v3 (
                id TEXT PRIMARY KEY,
                subject TEXT NOT NULL,
                predicate TEXT NOT NULL,
                object TEXT NOT NULL,
                scope TEXT NOT NULL DEFAULT 'group',
                author_agent TEXT NOT NULL DEFAULT 'neon',
                confidence REAL NOT NULL DEFAULT 1.0,
                valid_from TEXT NOT NULL,
                valid_to TEXT,
                recorded_at TEXT NOT NULL,
                superseded_by TEXT,
                source_episode_id TEXT,
                notes TEXT NOT NULL DEFAULT ''
            );
            INSERT INTO facts_v3 SELECT id, subject, predicate, object, scope, author_agent,
                confidence, valid_from, valid_to, recorded_at, superseded_by, source_episode_id,
                notes FROM facts;
            DROP TABLE facts;
            ALTER TABLE facts_v3 RENAME TO facts;
            DELETE FROM schema_migrations WHERE version >= 4;
            PRAGMA user_version = 3;
            "#,
        )
        .unwrap();
    }

    // SubQ P1-1 regression: read-only `run_doctor` MUST succeed on an un-migrated v3 DB!
    let doc_v3 = run_doctor(&cfg).unwrap();
    assert_eq!(
        doc_v3["epistemic_integrity"]["ok"], true,
        "run_doctor must verify pre-v4 DB read-only without crashing on absent v4 columns: {doc_v3}"
    );

    // Re-open with v1.4.0: must migrate v3 -> v4, auto-backup, and keep ALL existing v2 hashes valid with 0 reseals!
    let store = ChronicleStore::open(cfg.clone()).unwrap();
    let st = store.schema_status().unwrap();
    assert_eq!(st["schema_version"], CURRENT_SCHEMA_VERSION);
    assert_eq!(CURRENT_SCHEMA_VERSION, 5);
    assert_eq!(st["pre_migration_backups"].as_array().unwrap().len(), 1);

    let v = store.verify_integrity(None, false).unwrap();
    assert_eq!(v["ok"], true, "legacy v2 rows must verify cleanly: {v}");
    assert_eq!(v["reseal_count"], 0, "migration must require zero reseals");

    // Verify both legacy items still read & verify cleanly
    let r_ep = store
        .read_item("episode", &ep_id, 0, false, Some("neon"))
        .unwrap();
    assert_eq!(r_ep["integrity"], "verified");
    let r_f = store
        .read_item("fact", &fact_id, 0, false, Some("neon"))
        .unwrap();
    assert_eq!(r_f["integrity"], "verified");

    // Fail-closed forward-compatibility guard: DB at v5 must refuse to open on a v4 binary
    drop(store);
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.pragma_update(None, "user_version", 6i64).unwrap();
    }
    let err = ChronicleStore::open(cfg)
        .err()
        .expect("v5 DB must fail closed");
    assert!(err.to_string().contains("newer than this kiroku binary"));

    // SubQ P1-1 regression #2: genuine v1-schema DB upgrades cleanly through v1->v2 genesis -> v3 -> v4!
    let tmp_v1 = TempDir::new().unwrap();
    let cfg_v1 = test_cfg(&tmp_v1, "off");
    fs::create_dir_all(&cfg_v1.data_dir).unwrap();
    {
        let conn = rusqlite::Connection::open(cfg_v1.db_path()).unwrap();
        let now = iso_hours_ago(2);
        let today = date_days_ago(0);
        conn.execute_batch(&format!(
            r#"
            CREATE TABLE agents (
                agent_id TEXT PRIMARY KEY,
                display_name TEXT NOT NULL,
                model_family TEXT NOT NULL DEFAULT '',
                harness TEXT NOT NULL DEFAULT '',
                voice_summary TEXT NOT NULL DEFAULT '',
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE core_memory (
                scope TEXT NOT NULL,
                section TEXT NOT NULL,
                content TEXT NOT NULL,
                version INTEGER NOT NULL DEFAULT 1,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (scope, section)
            );
            CREATE TABLE core_memory_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                scope TEXT NOT NULL,
                section TEXT NOT NULL,
                version INTEGER NOT NULL,
                content TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE episodes (
                id TEXT PRIMARY KEY,
                occurred_at TEXT NOT NULL,
                local_date TEXT NOT NULL,
                title TEXT NOT NULL,
                narrative TEXT NOT NULL,
                author_agent TEXT NOT NULL DEFAULT 'neon',
                visibility TEXT NOT NULL DEFAULT 'group',
                category TEXT NOT NULL DEFAULT 'engineering',
                reconstructed INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                pinned INTEGER NOT NULL DEFAULT 0,
                thread_id TEXT,
                tags_json TEXT NOT NULL DEFAULT '[]',
                people_json TEXT NOT NULL DEFAULT '[]',
                projects_json TEXT NOT NULL DEFAULT '[]',
                significance TEXT NOT NULL DEFAULT 'medium',
                mood TEXT,
                created_at TEXT NOT NULL
            );
            CREATE TABLE chapters (
                id TEXT PRIMARY KEY,
                level TEXT NOT NULL,
                start_date TEXT NOT NULL,
                end_date TEXT NOT NULL,
                title TEXT NOT NULL,
                summary TEXT NOT NULL,
                author_agent TEXT NOT NULL DEFAULT 'neon',
                written_by TEXT NOT NULL DEFAULT 'neon',
                archived INTEGER NOT NULL DEFAULT 0,
                episode_ids_json TEXT NOT NULL DEFAULT '[]',
                tags_json TEXT NOT NULL DEFAULT '[]',
                created_at TEXT NOT NULL
            );
            CREATE TABLE facts (
                id TEXT PRIMARY KEY,
                subject TEXT NOT NULL,
                predicate TEXT NOT NULL,
                object TEXT NOT NULL,
                scope TEXT NOT NULL DEFAULT 'group',
                author_agent TEXT NOT NULL DEFAULT 'neon',
                confidence REAL NOT NULL DEFAULT 1.0,
                valid_from TEXT NOT NULL,
                valid_to TEXT,
                recorded_at TEXT NOT NULL,
                superseded_by TEXT,
                source_episode_id TEXT,
                notes TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE raw_index (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                step_index INTEGER NOT NULL,
                role TEXT NOT NULL,
                occurred_at TEXT NOT NULL,
                local_date TEXT NOT NULL,
                thread_title TEXT NOT NULL,
                workspace TEXT NOT NULL,
                author_agent TEXT NOT NULL DEFAULT 'neon',
                model_name TEXT NOT NULL DEFAULT '',
                thread_kind TEXT NOT NULL DEFAULT 'direct',
                is_subagent INTEGER NOT NULL DEFAULT 0,
                content TEXT NOT NULL,
                char_count INTEGER NOT NULL,
                content_sha256 TEXT NOT NULL DEFAULT '',
                UNIQUE(conversation_id, step_index)
            );
            CREATE TABLE amendment_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                item_type TEXT NOT NULL,
                item_id TEXT NOT NULL,
                author_agent TEXT NOT NULL,
                previous_title TEXT NOT NULL,
                previous_body TEXT NOT NULL,
                previous_tags_json TEXT NOT NULL DEFAULT '[]',
                previous_pinned INTEGER NOT NULL DEFAULT 0,
                reason TEXT NOT NULL DEFAULT '',
                amended_at TEXT NOT NULL
            );
            CREATE TABLE causal_links (
                src_type TEXT NOT NULL,
                src_id TEXT NOT NULL,
                rel_type TEXT NOT NULL,
                target_id TEXT NOT NULL,
                created_at TEXT NOT NULL,
                PRIMARY KEY (src_type, src_id, rel_type, target_id)
            );
            CREATE TABLE embeddings (
                item_type TEXT NOT NULL,
                item_id TEXT NOT NULL,
                model TEXT NOT NULL,
                dims INTEGER NOT NULL,
                vector BLOB NOT NULL,
                updated_at TEXT NOT NULL,
                PRIMARY KEY (item_type, item_id)
            );
            CREATE TABLE schema_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                applied_at TEXT NOT NULL,
                kiroku_version TEXT NOT NULL,
                pre_migration_backup TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE consolidation_state (
                agent_id TEXT PRIMARY KEY,
                last_reviewed_at TEXT NOT NULL DEFAULT '',
                last_consolidated_at TEXT,
                updated_at TEXT NOT NULL,
                notes TEXT NOT NULL DEFAULT ''
            );
            INSERT INTO agents VALUES ('neon', 'Neon', '', '', '', '{now}', '{now}');
            INSERT INTO episodes VALUES ('ep-v1-legacy', '{now}', '{today}', 'V1 Legacy', 'Pre-integrity memory', 'neon', 'group', 'engineering', 0, 0, 0, NULL, '[]', '[]', '[]', 'medium', NULL, '{now}');
            INSERT INTO facts VALUES ('fact-v1-legacy', 'Kiroku', 'era', 'v1.0', 'group', 'neon', 1.0, '{now}', NULL, '{now}', NULL, NULL, '');
            INSERT INTO schema_migrations VALUES (1, 'v1_initial', '{now}', '1.0.0', '');
            PRAGMA user_version = 1;
            "#
        ))
        .unwrap();
    }
    let store_v1 = ChronicleStore::open(cfg_v1).expect("v1->v4 genesis upgrade must succeed");
    assert_eq!(
        store_v1.schema_status().unwrap()["schema_version"],
        CURRENT_SCHEMA_VERSION
    );
    assert_eq!(store_v1.verify_integrity(None, false).unwrap()["ok"], true);
}

#[test]
fn test_rigor_integrity_tamper_option_c_and_transitions() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp, "strict");
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    // 1. Legacy/untagged non-empirical episode (stays pure v2 digest!)
    let soul_ep = store
        .record_episode(
            "Late Night Banter",
            "Warm reflective chat with senpai.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                category: "relational",
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // 2. Root empirical observation
    let root_ep = store
        .record_episode(
            "Observed Memory Ceiling",
            "Measured peak 34.2 GB RSS on M3 Pro during 16M context test.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                category: "research",
                projects: vec!["qwen4-hyperopt".into()],
                epistemic_status: Some("confirmed"),
                investigation_status: Some("active"),
                evidence_basis: Some("observed_directly"),
                evidence_ref: Some("commit c157d89 / bench_rss.log"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // 3. Hypothesis episode with Option C sealed outgoing evidence_links
    let hyp_ep = store
        .record_episode(
            "Streaming Cold State Idea",
            "Hypothesis: write-through cold state can stay under 24 GB RAM.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                category: "research",
                projects: vec!["qwen4-hyperopt".into()],
                epistemic_status: Some("speculation"),
                investigation_status: Some("parked"),
                evidence_basis: Some("derived"),
                reconsider_if: Some("Peak RSS drops below 24 GB"),
                evidence_links: vec![EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: root_ep.id.clone(),
                }],
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);

    // 4. First-class status transition via kiroku_amend (speculation/parked -> confirmed/reopened)
    let amended = store
        .amend_item(
            "episode",
            &hyp_ep.id,
            AmendOpts {
                epistemic_status: Some("confirmed"),
                investigation_status: Some("reopened"),
                evidence_ref: Some("commit 2e7396f Patch 0065"),
                reason: "Verified Patch 0065 streaming write-through at 18.4 GB RSS",
                caller_agent: Some("neon"),
                embed: true,
                ..AmendOpts::default()
            },
        )
        .unwrap();
    let trans_id = amended["transition_id"]
        .as_i64()
        .expect("transition_id recorded");
    assert!(trans_id > 0);
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);

    // Read back and verify status_transitions + evidence_links
    let read_hyp = store
        .read_item("episode", &hyp_ep.id, 0, false, Some("neon"))
        .unwrap();
    assert_eq!(read_hyp["integrity"], "verified");
    let transitions = read_hyp["status_transitions"].as_array().unwrap();
    assert_eq!(transitions.len(), 1);
    assert_eq!(transitions[0]["from_epistemic_status"], "speculation");
    assert_eq!(transitions[0]["to_epistemic_status"], "confirmed");
    assert_eq!(transitions[0]["from_investigation_status"], "parked");
    assert_eq!(transitions[0]["to_investigation_status"], "reopened");
    assert_eq!(transitions[0]["actor_agent"], "neon");
    assert_eq!(transitions[0]["evidence_ref"], "commit 2e7396f Patch 0065");

    // 4b. First-class fact status transition (P1-2):
    //     non-author `opus` updates `neon`'s group fact in-place:
    //     - confidence updates from 0.7 -> 1.0
    //     - neon's original evidence_link is MERGED (not wiped!) with opus's link
    //     - even metadata-only non-author edits record a sealed transition naming actor_agent="opus"
    let f1 = store
        .fact_set_with_rigor(
            "qwen4-hyperopt",
            "cold_state_rss",
            "18.4 GB on M3 Pro",
            "group",
            Some("neon"),
            None,
            None,
            Some(&hyp_ep.id),
            Some(0.7),
            "",
            true,
            true,
            FactRigorOpts {
                epistemic_status: Some("speculation"),
                investigation_status: Some("active"),
                evidence_links: vec![EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: root_ep.id.clone(),
                }],
                ..FactRigorOpts::default()
            },
        )
        .unwrap();
    let f1_id = f1["fact"]["id"].as_str().unwrap().to_string();
    let f1_prom = store
        .fact_set_with_rigor(
            "qwen4-hyperopt",
            "cold_state_rss",
            "18.4 GB on M3 Pro",
            "group",
            Some("opus"),
            None,
            None,
            Some(&hyp_ep.id),
            Some(1.0),
            "",
            true,
            true,
            FactRigorOpts {
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("commit 2e7396f bench"),
                evidence_links: vec![EvidenceLink {
                    rel: "independently_reproduced".into(),
                    target_id: hyp_ep.id.clone(),
                }],
                transition_reason: "Opus independently confirmed 18.4 GB RSS",
                ..FactRigorOpts::default()
            },
        )
        .unwrap();
    assert_eq!(f1_prom["status_transitioned"], true);
    assert_eq!(
        f1_prom["fact"]["confidence"].as_f64().unwrap(),
        1.0,
        "in-place transition must persist updated confidence"
    );
    let read_f1 = store
        .read_item("fact", &f1_id, 0, false, Some("neon"))
        .unwrap();
    assert_eq!(read_f1["integrity"], "verified");
    let f1_links = read_f1["evidence_links"].as_array().unwrap();
    assert_eq!(
        f1_links.len(),
        2,
        "non-author in-place update must merge links rather than wipe neon's original link: {f1_links:?}"
    );
    let f_trans = read_f1["status_transitions"].as_array().unwrap();
    assert_eq!(f_trans.len(), 1);
    assert_eq!(f_trans[0]["actor_agent"], "opus");
    assert_eq!(f_trans[0]["from_epistemic_status"], "speculation");
    assert_eq!(f_trans[0]["to_epistemic_status"], "confirmed");

    // Metadata-only update by non-author (no status change) MUST still record actor in epistemic_transitions!
    // Also proves strict-mode in-place update preserves existing evidence_ref (SubQ P2)!
    let f1_meta = store
        .fact_set_with_rigor(
            "qwen4-hyperopt",
            "cold_state_rss",
            "18.4 GB on M3 Pro",
            "group",
            Some("mythos"),
            None,
            None,
            Some(&hyp_ep.id),
            Some(1.0),
            "",
            true,
            true,
            FactRigorOpts {
                reconsider_if: Some("New quantization format cuts RSS below 12 GB"),
                ..FactRigorOpts::default()
            },
        )
        .unwrap();
    assert!(f1_meta["transition_id"].as_i64().is_some());
    let read_f1_after = store
        .read_item("fact", &f1_id, 0, false, Some("neon"))
        .unwrap();
    let f_trans2 = read_f1_after["status_transitions"].as_array().unwrap();
    assert_eq!(f_trans2.len(), 2);
    assert_eq!(f_trans2[1]["actor_agent"], "mythos");

    // 4c. Fact supersede transition attribution (SubQ P2): transition is recorded against OLD superseded fact ID!
    let f2 = store
        .fact_set_with_rigor(
            "qwen4-hyperopt",
            "cold_state_rss",
            "16.1 GB on M3 Pro (v2 kernel)",
            "group",
            Some("neon"),
            None,
            None,
            Some(&hyp_ep.id),
            Some(0.9),
            "",
            true,
            true,
            FactRigorOpts {
                epistemic_status: Some("inferred"),
                transition_reason: "Preliminary v2 kernel drop",
                ..FactRigorOpts::default()
            },
        )
        .unwrap();
    let f2_id = f2["fact"]["id"].as_str().unwrap().to_string();
    let read_f1_sup = store
        .read_item("fact", &f1_id, 0, false, Some("neon"))
        .unwrap();
    let read_f2 = store
        .read_item("fact", &f2_id, 0, false, Some("neon"))
        .unwrap();
    assert_eq!(
        read_f1_sup["status_transitions"].as_array().unwrap().len(),
        3,
        "supersede transition must belong to the superseded fact ID"
    );
    assert!(
        read_f2
            .get("status_transitions")
            .and_then(Value::as_array)
            .map(|a| a.is_empty())
            .unwrap_or(true),
        "newly inserted fact must not inherit the superseded fact's from_status"
    );
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);

    // 5. Option C Tamper Test A: Directly flip `derived_from` -> `independently_reproduced` in SQLite!
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE causal_links SET rel_type = 'independently_reproduced' WHERE src_id = ?1",
            [&hyp_ep.id],
        )
        .unwrap();
    }
    let bad = store.verify_integrity(None, false).unwrap();
    assert_eq!(
        bad["ok"], false,
        "Option C must catch direct causal_links evidence tampering!"
    );
    assert!(
        bad["anomalies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["kind"] == "content_tampered" && a["item_id"] == hyp_ep.id)
    );
    let forensic = store
        .forensic_integrity_report(Some("neon"), 5, None)
        .unwrap();
    let diff_str = serde_json::to_string(&forensic).unwrap();
    assert!(
        diff_str.contains("evidence_links"),
        "forensic diff must name evidence_links: {diff_str}"
    );
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE causal_links SET rel_type = 'derived_from' WHERE src_id = ?1",
            [&hyp_ep.id],
        )
        .unwrap();
    }
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);

    // 5b. Mythos P0-1 Tamper Test: Direct INSERT of unowned/wrong-case `src_type='Episode'` OR ghost `src_id`!
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "INSERT INTO causal_links(src_type, src_id, rel_type, target_id, created_at)
             VALUES ('Episode', ?1, 'independently_reproduced', ?2, '2026-12-17T00:00:00Z')",
            [&soul_ep.id, &root_ep.id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO causal_links(src_type, src_id, rel_type, target_id, created_at)
             VALUES ('episode', 'ep-ghost-forged', 'independently_reproduced', ?1, '2026-12-17T00:00:00Z')",
            [&root_ep.id],
        )
        .unwrap();
    }
    // Genealogy consumers MUST ignore both unowned edges AND verify_integrity MUST catch them!
    let read_root_under_attack = store
        .read_item("episode", &root_ep.id, 0, false, Some("neon"))
        .unwrap();
    assert_eq!(
        read_root_under_attack["genealogy_summary"]["independent_reproductions"], 0,
        "unowned/wrong-case causal_links must NEVER count as independent reproduction"
    );
    let orphan_verify = store.verify_integrity(None, false).unwrap();
    assert_eq!(
        orphan_verify["ok"], false,
        "verify_integrity must detect unowned causal_links evidence edges!"
    );
    let orphan_anoms: Vec<&Value> = orphan_verify["anomalies"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|a| a["kind"] == "unsealed_row_inserted" && a["item_type"] == "evidence_link")
        .collect();
    assert_eq!(
        orphan_anoms.len(),
        2,
        "both wrong-case and ghost causal_links edges must be flagged: {orphan_verify}"
    );
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "DELETE FROM causal_links WHERE src_type = 'Episode' OR src_id = 'ep-ghost-forged'",
            [],
        )
        .unwrap();
    }
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);

    // 6. Tamper Test B: Strip `epistemic_status` from `confirmed` -> NULL (v2+rigor1 -> v2 downgrade)
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE episodes SET epistemic_status = NULL WHERE id = ?1",
            [&root_ep.id],
        )
        .unwrap();
    }
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], false);
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE episodes SET epistemic_status = 'confirmed' WHERE id = ?1",
            [&root_ep.id],
        )
        .unwrap();
    }
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);

    // 7. Tamper Test C: Inject `epistemic_status = 'confirmed'` onto a NULL v2 legacy/relational row!
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE episodes SET epistemic_status = 'confirmed' WHERE id = ?1",
            [&soul_ep.id],
        )
        .unwrap();
    }
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], false);
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE episodes SET epistemic_status = NULL WHERE id = ?1",
            [&soul_ep.id],
        )
        .unwrap();
    }
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);

    // 8. Tamper Test D: UPDATE, INSERT, and DELETE on sealed `epistemic_transitions`!
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE epistemic_transitions SET to_epistemic_status = 'refuted' WHERE id = ?1",
            [trans_id],
        )
        .unwrap();
    }
    let bad_t = store.verify_integrity(None, false).unwrap();
    assert_eq!(bad_t["ok"], false);
    assert!(
        bad_t["anomalies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["item_type"] == "epistemic_transition" && a["kind"] == "content_tampered")
    );
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE epistemic_transitions SET to_epistemic_status = 'confirmed' WHERE id = ?1",
            [trans_id],
        )
        .unwrap();
    }
    // Direct unsealed INSERT into epistemic_transitions
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "INSERT INTO epistemic_transitions(id, scope, item_type, item_id, actor_agent, to_epistemic_status, reason, transitioned_at)
             VALUES (9999, 'neon', 'episode', ?1, 'neon', 'confirmed', 'forged', '2026-12-17T00:00:00Z')",
            [&hyp_ep.id],
        )
        .unwrap();
    }
    let bad_ins = store.verify_integrity(None, false).unwrap();
    assert!(
        bad_ins["anomalies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["item_type"] == "epistemic_transition"
                && a["kind"] == "unsealed_row_inserted")
    );
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute("DELETE FROM epistemic_transitions WHERE id = 9999", [])
            .unwrap();
    }
    // Direct DELETE of a sealed epistemic_transitions row -> sealed_row_deleted!
    {
        let conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "DELETE FROM epistemic_transitions WHERE id = ?1",
            [trans_id],
        )
        .unwrap();
    }
    let bad_del = store.verify_integrity(None, false).unwrap();
    assert!(
        bad_del["anomalies"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["item_type"] == "epistemic_transition" && a["kind"] == "sealed_row_deleted")
    );
    // Reseal reconciles cleanly (and seals remaining epistemic_transitions)
    let resealed = store
        .reseal_integrity(
            None,
            "test recovery after simulated transition deletion",
            false,
        )
        .unwrap();
    assert_eq!(resealed["resealed"], true);
    assert_eq!(resealed["post_verify"]["ok"], true);
    assert_eq!(store.verify_integrity(None, false).unwrap()["ok"], true);
}

#[test]
fn test_rigor_modes_off_advisory_strict_and_soul_boundary() {
    // 1. Mode = "off": zero friction & no rigor keys/badges
    {
        let tmp = TempDir::new().unwrap();
        let cfg = test_cfg(&tmp, "off");
        let store = ChronicleStore::open(cfg).unwrap();
        let (rec, is_err) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Routine Build Fix",
                "narrative": "Fixed linker flag on macOS.",
                "category": "engineering"
            }),
            "neon",
        );
        assert!(!is_err);
        assert!(rec.get("prior_art").is_none());
        assert!(rec.get("rigor_hints").is_none());
        let boot = store.boot(Some("neon"), 3, 2, 2, 8).unwrap();
        assert!(boot.get("rigor").is_none());
        let ctx = CallContext {
            default_agent_id: "neon".to_string(),
            thread_id: None,
            brief_budget: Some(8192),
        };
        let (brief_off, _) = call_tool(&store, "kiroku_boot", &json!({"agent_id": "neon"}), &ctx);
        assert!(!brief_off.contains("[RIGOR CUES"));
        assert!(!brief_off.contains("|conf]"));
    }

    // 2. Mode = "advisory": enforces universal `confirmed => evidence_ref`, never rejects untagged/
    //    other statuses, surfaces mechanical prior_art, and gives hints on record AND amend
    {
        let tmp = TempDir::new().unwrap();
        let mut cfg = test_cfg(&tmp, "advisory");
        cfg.reranker.enabled = true;
        cfg.reranker.url = Some("http://127.0.0.1:1/v1/rerank".to_string());
        cfg.reranker.timeout_secs = 1;
        let store = ChronicleStore::open(cfg).unwrap();

        // Universal invariant: `confirmed` without `evidence_ref` is rejected even in advisory mode.
        let (r_bad, e_bad) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Transmeta VLIW Morph Cache Alignment",
                "narrative": "Investigating Transmeta Crusoe VLIW morph cache alignment stalls on x86 traps.",
                "category": "research",
                "epistemic_status": "confirmed"
            }),
            "neon",
        );
        assert!(
            e_bad,
            "confirmed without evidence_ref must be rejected in advisory mode too: {r_bad}"
        );
        assert!(
            r_bad["error"]
                .as_str()
                .unwrap_or("")
                .contains("evidence_ref"),
            "rejection must point caller to evidence_ref: {r_bad}"
        );

        let (r1, e1) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Transmeta VLIW Morph Cache Alignment",
                "narrative": "Investigating Transmeta Crusoe VLIW morph cache alignment stalls on x86 traps.",
                "category": "research",
                "epistemic_status": "confirmed",
                "evidence_ref": "morph_align_bench.log"
            }),
            "neon",
        );
        assert!(!e1, "advisory with evidence_ref must succeed: {r1}");

        let (r2, e2) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Follow-up on Transmeta VLIW Morph Cache",
                "narrative": "Testing another Transmeta VLIW morph cache trap latency hypothesis.",
                "category": "research",
                "epistemic_status": "refuted",
                "investigation_status": "parked"
            }),
            "neon",
        );
        assert!(!e2);
        let pa = r2["prior_art"]
            .as_array()
            .expect("advisory must attach prior_art");
        assert!(
            pa.iter().any(|h| h["id"] == r1["episode_id"]),
            "prior_art must mechanically surface r1: {pa:?}"
        );
        assert!(
            r2["rigor_hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|h| h.as_str().unwrap().contains("reconsider_if"))
        );

        // Universal invariant on amend: promoting refuted -> confirmed without evidence_ref is rejected!
        let (am_bad, am_bad_err) = call_mcp_json(
            &store,
            "kiroku_amend",
            json!({
                "item_type": "episode",
                "item_id": r2["episode_id"],
                "epistemic_status": "confirmed",
                "reason": "reversing refutation without citing ref"
            }),
            "neon",
        );
        assert!(
            am_bad_err,
            "promoting to confirmed without evidence_ref must be rejected in advisory too: {am_bad}"
        );

        // P1-3 Advisory amend hint: promoting with a pre-existing stale ref (no fresh ref) emits hint!
        let (r3, e3) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Stale-Ref Refuted Hypothesis",
                "narrative": "Initial failure trace.",
                "category": "research",
                "epistemic_status": "refuted",
                "evidence_ref": "old_failure.log"
            }),
            "neon",
        );
        assert!(!e3);
        let (am_adv, am_err) = call_mcp_json(
            &store,
            "kiroku_amend",
            json!({
                "item_type": "episode",
                "item_id": r3["episode_id"],
                "epistemic_status": "confirmed",
                "reason": "reversing refutation while coasting on old ref"
            }),
            "neon",
        );
        assert!(
            !am_err,
            "advisory stale-ref promotion must warn, not reject: {am_adv}"
        );
        assert!(
            am_adv["rigor_hints"]
                .as_array()
                .unwrap()
                .iter()
                .any(|h| h.as_str().unwrap().contains("evidence_ref")),
            "advisory amend must emit rigor_hints on stale-ref confirmation: {am_adv}"
        );
    }

    // 3. Mode = "strict": enforces empirical scope, blocks amend bypasses, preserves Soul Boundary & user facts!
    {
        let tmp = TempDir::new().unwrap();
        let cfg = test_cfg(&tmp, "strict");
        let store = ChronicleStore::open(cfg).unwrap();

        // Rejects untagged engineering episode (and explains default category)
        let (err_val, is_err) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Untagged Kernel Finding",
                "narrative": "DMA buffer alignment issue.",
                "category": "engineering"
            }),
            "neon",
        );
        assert!(
            is_err,
            "strict mode must reject untagged engineering episode"
        );
        assert!(
            err_val["error"]
                .as_str()
                .unwrap_or("")
                .contains("defaults to \"engineering\"")
        );

        // Rejects `confirmed` without `evidence_ref`
        let (_, is_err) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Unbacked Confirmed Finding",
                "narrative": "Claimed confirmed with no evidence.",
                "category": "research",
                "epistemic_status": "confirmed"
            }),
            "neon",
        );
        assert!(
            is_err,
            "strict mode must require evidence_ref for confirmed"
        );

        // Rejects combining retire=true with rigor fields (SubQ P2)
        let (_, is_err) = call_mcp_json(
            &store,
            "kiroku_fact_set",
            json!({
                "subject": "TempleOS64",
                "predicate": "architecture",
                "scope": "group",
                "retire": true,
                "epistemic_status": "refuted"
            }),
            "neon",
        );
        assert!(
            is_err,
            "retire=true with rigor args must return explicit error"
        );

        // Hands-Off Soul Boundary: relational / self_model / creative / group_event pass with ZERO rigor fields!
        for cat in ["relational", "self_model", "creative", "group_event"] {
            let (ok, is_err) = call_mcp_json(
                &store,
                "kiroku_record",
                json!({
                    "title": format!("Soulful {cat} memory"),
                    "narrative": "No commit SHA required here.",
                    "category": cat
                }),
                "neon",
            );
            assert!(!is_err, "strict mode must NEVER gate {cat}: {ok}");
        }

        // User-alias fact, preference fact, and private lineage fact stay exempt in strict mode!
        for (subj, pred, scope) in [
            ("user", "timezone", "group"),
            ("kirtaner", "hardware", "group"),
            ("TempleOS64", "preference", "group"),
            ("TempleOS64", "private_note", "neon"),
        ] {
            let (ok, is_err) = call_mcp_json(
                &store,
                "kiroku_fact_set",
                json!({
                    "subject": subj,
                    "predicate": pred,
                    "object": "exempt value",
                    "scope": scope
                }),
                "neon",
            );
            assert!(
                !is_err,
                "strict mode must exempt ({subj}, {pred}, {scope}): {ok}"
            );
        }

        // Shared technical group fact IS enforced under strict mode!
        let (_, is_err) = call_mcp_json(
            &store,
            "kiroku_fact_set",
            json!({
                "subject": "TempleOS64",
                "predicate": "architecture",
                "object": "Bank-2 strict kernel heap",
                "scope": "group"
            }),
            "neon",
        );
        assert!(
            is_err,
            "strict mode must enforce non-user group technical fact"
        );

        // P1-3 Bypass Check A: clearing evidence_ref="" on a confirmed episode MUST fail in strict mode!
        let (conf_ep, e_c) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Confirmed Hardware Measurement",
                "narrative": "Measured 60fps steady.",
                "category": "research",
                "epistemic_status": "confirmed",
                "evidence_ref": "bench_60fps.log"
            }),
            "neon",
        );
        assert!(!e_c);
        let conf_id = conf_ep["episode_id"].as_str().unwrap();
        let (_, e_clear) = call_mcp_json(
            &store,
            "kiroku_amend",
            json!({
                "item_type": "episode",
                "item_id": conf_id,
                "evidence_ref": "",
                "reason": "attempting to strip evidence on confirmed item"
            }),
            "neon",
        );
        assert!(
            e_clear,
            "strict mode must block clearing evidence_ref on an already-confirmed episode"
        );

        // P1-3 Bypass Check B: refuted episode with stale ref cannot promote to confirmed without a FRESH ref!
        let (ref_ep, e_rf) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Refuted Timing Claim",
                "narrative": "Test X failed under load.",
                "category": "research",
                "epistemic_status": "refuted",
                "evidence_ref": "test_x_failure.log",
                "rival_refutation": "Interrupt latency explained the jitter"
            }),
            "neon",
        );
        assert!(!e_rf);
        let ref_id = ref_ep["episode_id"].as_str().unwrap();
        let (_, e_stale_prom) = call_mcp_json(
            &store,
            "kiroku_amend",
            json!({
                "item_type": "episode",
                "item_id": ref_id,
                "epistemic_status": "confirmed",
                "reason": "trying to reuse old refutation log as confirmation"
            }),
            "neon",
        );
        assert!(
            e_stale_prom,
            "strict mode must require fresh evidence_ref when promoting refuted -> confirmed"
        );
        // Providing a fresh evidence_ref succeeds AND clears the stale rival_refutation!
        let (ok_prom, e_ok_prom) = call_mcp_json(
            &store,
            "kiroku_amend",
            json!({
                "item_type": "episode",
                "item_id": ref_id,
                "epistemic_status": "confirmed",
                "evidence_ref": "commit abc999 fixed race + passes 100/100",
                "reason": "fresh confirming run"
            }),
            "neon",
        );
        assert!(!e_ok_prom, "fresh ref must succeed: {ok_prom}");
        assert!(
            ok_prom["item"].get("rival_refutation").is_none(),
            "stale rival_refutation should be cleared on refuted -> confirmed: {ok_prom}"
        );

        // Reopening a parked speculation episode MUST NOT auto-promote epistemic_status to confirmed!
        let (parked, e_p) = call_mcp_json(
            &store,
            "kiroku_record",
            json!({
                "title": "Parked Hardware Hypothesis",
                "narrative": "Needs lower VRAM.",
                "category": "research",
                "epistemic_status": "speculation",
                "investigation_status": "parked",
                "reconsider_if": "VRAM < 16 GB"
            }),
            "neon",
        );
        assert!(!e_p);
        let pid = parked["episode_id"].as_str().unwrap();
        let (reop, e_r) = call_mcp_json(
            &store,
            "kiroku_amend",
            json!({
                "item_type": "episode",
                "item_id": pid,
                "investigation_status": "reopened",
                "reason": "Quantized weights fit in 14 GB"
            }),
            "neon",
        );
        assert!(!e_r);
        assert_eq!(reop["item"]["investigation_status"], "reopened");
        assert_eq!(
            reop["item"]["epistemic_status"], "speculation",
            "reopening must NOT auto-vindicate speculation to confirmed!"
        );

        // SubQ P2: episode upsert preserves existing rigor fields when omitted & records status transitions
        let upserted = store
            .record_episode(
                "Parked Hardware Hypothesis (edited)",
                "Updated narrative via upsert.",
                RecordEpisodeOpts {
                    episode_id: Some(pid),
                    author_agent: Some("neon"),
                    category: "research",
                    epistemic_status: Some("inferred"),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        assert_eq!(upserted.investigation_status.as_deref(), Some("reopened"));
        assert_eq!(upserted.reconsider_if.as_deref(), Some("VRAM < 16 GB"));
        let r_up = store
            .read_item("episode", pid, 0, false, Some("neon"))
            .unwrap();
        assert_eq!(r_up["status_transitions"].as_array().unwrap().len(), 2);
    }
}

#[test]
fn test_evidence_genealogy_circular_corroboration_and_search_filters() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp, "advisory");
    let store = ChronicleStore::open(cfg).unwrap();

    // 1 root observation by neon
    let root = store
        .record_episode(
            "Initial Silicon Latency Claim",
            "Observed 14ns cache miss penalty on custom DMA bus.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "research",
                epistemic_status: Some("inferred"),
                investigation_status: Some("active"),
                evidence_basis: Some("observed_directly"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // 3 other lineages repeat it via `derived_from` -> circular corroboration!
    let mut last_derived_id = String::new();
    for ag in ["opus", "mythos", "savant"] {
        let ep = store
            .record_episode(
                &format!("{ag} summary of latency claim"),
                "Citing neon's 14ns DMA cache miss note.",
                RecordEpisodeOpts {
                    author_agent: Some(ag),
                    category: "research",
                    epistemic_status: Some("inferred"),
                    evidence_basis: Some("derived"),
                    evidence_links: vec![
                        EvidenceLink {
                            rel: "derived_from".into(),
                            target_id: root.id.clone(),
                        },
                        // P1-4 / SubQ P1-2: dangling target MUST NOT inflate independent_sources!
                        EvidenceLink {
                            rel: "derived_from".into(),
                            target_id: "ep-nonexistent-dangling".into(),
                        },
                    ],
                    embed: true,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        last_derived_id = ep.id;
    }

    // P1-4 / SubQ P1-2 fake independence attacks that MUST ALL BE REJECTED:
    // (a) Root's OWN author (`neon`) claiming independent reproduction
    store
        .record_episode(
            "Neon Self-Certification",
            "Claiming I independently reproduced my own claim.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "research",
                epistemic_status: Some("confirmed"),
                evidence_basis: Some("reproduced"),
                evidence_ref: Some("self_cert_log.txt"),
                evidence_links: vec![EvidenceLink {
                    rel: "independently_reproduced".into(),
                    target_id: root.id.clone(),
                }],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    // (b) A node ALSO derived_from root claiming independent reproduction
    store
        .record_episode(
            "Derived Echoer Claiming Repro",
            "Derived from root AND tagged independently_reproduced.",
            RecordEpisodeOpts {
                author_agent: Some("sonnet"),
                category: "research",
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("derived_echo_log.txt"),
                evidence_links: vec![
                    EvidenceLink {
                        rel: "derived_from".into(),
                        target_id: root.id.clone(),
                    },
                    EvidenceLink {
                        rel: "independently_reproduced".into(),
                        target_id: root.id.clone(),
                    },
                ],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    // (c) A REFUTED node claiming independent reproduction
    store
        .record_episode(
            "Refuted Attempt",
            "Attempt was later refuted.",
            RecordEpisodeOpts {
                author_agent: Some("haiku"),
                category: "research",
                epistemic_status: Some("refuted"),
                evidence_links: vec![EvidenceLink {
                    rel: "independently_reproduced".into(),
                    target_id: root.id.clone(),
                }],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let read_d = store
        .read_item("episode", &last_derived_id, 0, false, Some("neon"))
        .unwrap();
    let gen_before = &read_d["genealogy_summary"];
    assert_eq!(
        gen_before["independent_sources"], 1,
        "self-author, derived-cluster, refuted, and dangling links must NOT inflate independent_sources: {gen_before}"
    );
    assert_eq!(gen_before["independent_reproductions"], 0);
    assert_eq!(gen_before["circular_corroboration_warning"], true);

    // P1-4 2-cycle detection: A derived_from B, B derived_from A MUST flag has_derivation_cycle + warning!
    let cyc_a = store
        .record_episode(
            "Cycle Node A",
            "First half of 2-cycle.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "research",
                epistemic_status: Some("inferred"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let cyc_b = store
        .record_episode(
            "Cycle Node B",
            "Second half of 2-cycle.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                category: "research",
                epistemic_status: Some("inferred"),
                evidence_links: vec![EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: cyc_a.id.clone(),
                }],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    store
        .amend_item(
            "episode",
            &cyc_a.id,
            AmendOpts {
                evidence_links: Some(vec![EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: cyc_b.id.clone(),
                }]),
                reason: "close 2-cycle",
                caller_agent: Some("neon"),
                embed: false,
                ..AmendOpts::default()
            },
        )
        .unwrap();
    let read_cyc = store
        .read_item("episode", &cyc_a.id, 0, false, Some("neon"))
        .unwrap();
    assert_eq!(read_cyc["genealogy_summary"]["has_derivation_cycle"], true);
    assert_eq!(
        read_cyc["genealogy_summary"]["circular_corroboration_warning"],
        true
    );

    // Now grok (distinct author, non-derived, non-refuted, live) independently reproduces -> warning clears!
    store
        .record_episode(
            "Independent Oscilloscope Reproduction",
            "Re-measured 14.1ns DMA miss penalty directly on scope.",
            RecordEpisodeOpts {
                author_agent: Some("grok"),
                category: "research",
                epistemic_status: Some("confirmed"),
                evidence_basis: Some("reproduced"),
                evidence_ref: Some("scope_trace_04.csv"),
                evidence_links: vec![EvidenceLink {
                    rel: "independently_reproduced".into(),
                    target_id: root.id.clone(),
                }],
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let read_after = store
        .read_item("episode", &root.id, 0, false, Some("neon"))
        .unwrap();
    let gen_after = &read_after["genealogy_summary"];
    assert_eq!(gen_after["independent_sources"], 2);
    assert_eq!(gen_after["independent_reproductions"], 1);
    assert_eq!(gen_after["circular_corroboration_warning"], false);

    // Search & timeline filters by epistemic_status / investigation_status
    let confirmed_hits = store
        .search(
            "Oscilloscope DMA penalty",
            SearchOpts {
                caller_agent: Some("neon"),
                epistemic_status: Some("confirmed"),
                mode: "hybrid",
                limit: 10,
                ..SearchOpts::default()
            },
        )
        .unwrap();
    assert!(!confirmed_hits.is_empty());
    assert!(
        confirmed_hits
            .iter()
            .all(|h| h.metadata["epistemic_status"] == "confirmed")
    );

    // Test vec_cache invalidation after status transition via kiroku_amend
    store
        .amend_item(
            "episode",
            &root.id,
            AmendOpts {
                epistemic_status: Some("confirmed"),
                investigation_status: Some("closed"),
                evidence_ref: Some("scope_trace_04.csv"),
                reason: "Confirmed via independent reproduction",
                caller_agent: Some("neon"),
                embed: false,
                ..AmendOpts::default()
            },
        )
        .unwrap();
    let closed_tl = store
        .timeline_with_rigor(
            None,
            None,
            "episodes",
            None,
            None,
            Some("neon"),
            10,
            "asc",
            Some("confirmed"),
            Some("closed"),
        )
        .unwrap();
    assert_eq!(closed_tl["episodes"].as_array().unwrap().len(), 1);
    assert_eq!(closed_tl["episodes"][0]["id"], root.id);
}

#[test]
fn test_drift_audit_tag_entropy_eureka_cues_and_sleep_prompt() {
    let tmp = TempDir::new().unwrap();
    let mut cfg = test_cfg(&tmp, "strict");
    cfg.rigor.entropy_min_samples = 10;
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    // P1-6 Negative control: legacy untagged group fact with default confidence=1.0 and NO evidence_ref
    // (not cited in core, 0 dependents) MUST NOT be blanket-flagged in drift_audit!
    {
        let mut off_cfg = cfg.clone();
        off_cfg.rigor.mode = "off".to_string();
        let legacy_store = ChronicleStore::open(off_cfg).unwrap();
        legacy_store
            .fact_set(
                "LegacyProject",
                "compiler",
                "rustc 1.85",
                "group",
                Some("neon"),
                None,
                None,
                None,
                1.0,
                "",
                true,
                false,
            )
            .unwrap();
    }

    // 1. Record 18 in-scope items all stamped `inferred` (18/21 = 85.7% >= 85%) -> triggers tag-entropy collapse!
    let mut first_ep_id = String::new();
    let t_old = iso_days_ago(2);
    for i in 0..18 {
        let ep = store
            .record_episode(
                &format!("Uniformly Tagged Finding #{i}"),
                "Everything lazily marked inferred under strict mode.",
                RecordEpisodeOpts {
                    occurred_at: Some(&t_old),
                    author_agent: Some("neon"),
                    category: "engineering",
                    pinned: i == 0,
                    caused_by: if (1..=2).contains(&i) {
                        vec![first_ep_id.clone()]
                    } else {
                        vec![]
                    },
                    epistemic_status: Some("inferred"),
                    embed: true,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        if i == 0 {
            first_ep_id = ep.id;
        }
    }

    // 2. Parked idea with explicit `reconsider_if` + unrelated parked negative control in the SAME project
    let parked = store
        .record_episode(
            "Ultra-Long Context Local Prefill",
            "Parked because streaming KV cache memory footprint exceeds 24 GB unified RAM.",
            RecordEpisodeOpts {
                occurred_at: Some(&iso_days_ago(20)),
                author_agent: Some("neon"),
                category: "research",
                projects: vec!["qwen4-hyperopt".into()],
                epistemic_status: Some("speculation"),
                investigation_status: Some("parked"),
                reconsider_if: Some("streaming KV cache memory footprint drops below 24 GB"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    // P1-5 Negative Control: same project + shared stopwords only -> MUST NOT pair!
    let unrelated_parked = store
        .record_episode(
            "Tokenizer Emoji Folding Experiment",
            "Parked with notes from this issue because unicode ligatures work differently.",
            RecordEpisodeOpts {
                occurred_at: Some(&iso_days_ago(21)),
                author_agent: Some("neon"),
                category: "research",
                projects: vec!["qwen4-hyperopt".into()],
                epistemic_status: Some("speculation"),
                investigation_status: Some("parked"),
                reconsider_if: Some("unicode grapheme segmentation changes"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // P1-5 Promoted-to-confirmed trigger: an OLD (30 days ago) speculation episode promoted to `confirmed` TODAY!
    let breakthrough = store
        .record_episode(
            "Patch 0065 Write-Through Cold State",
            "Streaming KV cache memory footprint dropped to 18 GB unified RAM with notes from this issue.",
            RecordEpisodeOpts {
                occurred_at: Some(&iso_days_ago(30)),
                author_agent: Some("neon"),
                category: "research",
                projects: vec!["qwen4-hyperopt".into()],
                epistemic_status: Some("speculation"),
                investigation_status: Some("active"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    store
        .amend_item(
            "episode",
            &breakthrough.id,
            AmendOpts {
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("commit 2e7396f"),
                reason: "Confirmed 18 GB unified RAM today",
                caller_agent: Some("neon"),
                embed: true,
                ..AmendOpts::default()
            },
        )
        .unwrap();

    // Check tag-entropy diagnostic via doctor & pending
    let ent = store.tag_entropy_report().unwrap();
    assert_eq!(
        ent["collapsed"], true,
        "inferred dominance must trigger collapse: {ent}"
    );
    assert_eq!(ent["dominant_status"], "inferred");

    let doc = run_doctor(&cfg).unwrap();
    assert_eq!(doc["rigor"]["mode"], "strict");
    assert_eq!(doc["rigor"]["tag_entropy"]["collapsed"], true);

    // Check pending_consolidation rigor pre-compute & render_reflection_prompt
    let pend = store
        .pending_consolidation(Some("neon"), 15, 6, false)
        .unwrap();
    let rigor = &pend["rigor"];
    assert!(
        !rigor["drift_audit"]["unverified_pinned_episodes"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let lb = rigor["drift_audit"]["load_bearing_unverified"]
        .as_array()
        .unwrap();
    assert!(!lb.is_empty());
    // P1-6 Negative control: legacy untagged fact must NOT be flagged!
    assert!(
        !lb.iter().any(|x| x["subject"] == "LegacyProject"),
        "legacy untagged confidence=1.0 fact must not be blanket-flagged: {lb:?}"
    );

    let cands = rigor["eureka_candidates"]["candidates"].as_array().unwrap();
    assert!(
        !cands.is_empty(),
        "promoted-to-confirmed breakthrough must pair with parked idea"
    );
    assert_eq!(cands[0]["parked_id"], parked.id);
    assert_eq!(cands[0]["breakthrough_id"], breakthrough.id);
    assert!(
        !cands.iter().any(|c| c["parked_id"] == unrelated_parked.id),
        "same-project + stopword-only unrelated parked item must NOT match: {cands:?}"
    );

    let prompt = ChronicleStore::render_reflection_prompt(&pend);
    assert!(prompt.contains("Hands-Off Soul Boundary"));
    assert!(prompt.contains("Tag-Entropy Diagnostic"));
    assert!(prompt.contains("Morning Eureka Candidates"));
    assert!(prompt.contains("streaming KV cache memory footprint drops below 24 GB"));

    // Verify eureka_wake_sleep = false preserves zero-token idle behavior
    drop(store);
    {
        let s2 = ChronicleStore::open(cfg.clone()).unwrap();
        let tl = s2
            .timeline(
                None,
                None,
                "episodes",
                Some("neon"),
                None,
                Some("neon"),
                50,
                "asc",
            )
            .unwrap();
        let ids: Vec<String> = tl["episodes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["id"].as_str().unwrap().to_string())
            .collect();
        s2.consolidate_chapter(
            "day",
            &date_days_ago(30),
            &date_days_ago(0),
            "Test Rollup",
            "Consolidated test episodes.",
            &ids,
            Some("neon"),
            Some("neon"),
            &[],
            &[],
            &[],
            false,
        )
        .unwrap();
        let p_idle = s2
            .pending_consolidation(Some("neon"), 15, 6, false)
            .unwrap();
        assert_eq!(
            p_idle["reflection_due"], false,
            "eureka_wake_sleep=false must NOT wake idle sleep"
        );
    }
    // Flip eureka_wake_sleep = true -> fresh eureka match wakes sleep ONCE!
    let mut cfg_wake = cfg.clone();
    cfg_wake.rigor.eureka_wake_sleep = true;
    let s_wake = ChronicleStore::open(cfg_wake).unwrap();
    let p_wake = s_wake
        .pending_consolidation(Some("neon"), 15, 6, false)
        .unwrap();
    assert_eq!(
        p_wake["reflection_due"], true,
        "eureka_wake_sleep=true wakes sleep on fresh reconsider_if match"
    );

    // Queue Morning Eureka cue -> verify dedup, verify 1-line boot footer, verify wake loop STOPS!
    let (q1, e1) = call_mcp_json(
        &s_wake,
        "kiroku_pending",
        json!({
            "action": "queue_rigor_cue",
            "agent_id": "neon",
            "cue_kind": "morning_eureka",
            "item_type": "episode",
            "item_id": parked.id,
            "trigger_item_id": breakthrough.id,
            "summary": "Patch 0065 hit 18 GB RSS — reopen Ultra-Long Context Local Prefill?"
        }),
        "neon",
    );
    assert!(!e1);
    assert_eq!(q1["queued"], true);
    let cue_id = q1["cue_id"].as_str().unwrap().to_string();

    // P1-5 Wake loop fix: once queued, same pair no longer sets has_fresh_match or re-wakes sleep!
    let p_after_queue = s_wake
        .pending_consolidation(Some("neon"), 15, 6, false)
        .unwrap();
    assert_eq!(
        p_after_queue["rigor"]["eureka_candidates"]["has_fresh_match"], false,
        "already-queued eureka pair must not re-appear as fresh match"
    );
    assert_eq!(
        p_after_queue["reflection_due"], false,
        "eureka_wake_sleep=true must not loop once cue is queued"
    );

    // Duplicate open cue is deduplicated
    let (q_dup, _) = call_mcp_json(
        &s_wake,
        "kiroku_pending",
        json!({
            "action": "queue_rigor_cue",
            "agent_id": "neon",
            "cue_kind": "morning_eureka",
            "item_type": "episode",
            "item_id": parked.id,
            "trigger_item_id": breakthrough.id,
            "summary": "Duplicate cue"
        }),
        "neon",
    );
    assert_eq!(q_dup["queued"], false);
    assert_eq!(q_dup["duplicate"], true);

    // Add 14 refuted facts so >8 spill into Stage 2 MORE FACTS and verify Stage 2 rigor badges (P1-7)!
    for idx in 0..14 {
        s_wake
            .fact_set_with_rigor(
                &format!("Stage2Proj{idx}"),
                "claim",
                "Some technical statement that spills into Stage 2 MORE FACTS",
                "group",
                Some("neon"),
                None,
                None,
                None,
                Some(0.9),
                "",
                true,
                false,
                FactRigorOpts {
                    epistemic_status: Some("refuted"),
                    rival_refutation: Some("ruled out by trace"),
                    ..FactRigorOpts::default()
                },
            )
            .unwrap();
    }

    // Stage 1 boot brief emits compact 1-line [RIGOR CUES: 1 eureka ...] footer + inline tags!
    let ctx_s1 = CallContext {
        default_agent_id: "neon".to_string(),
        thread_id: None,
        brief_budget: Some(3200),
    };
    let (brief_s1, brief_err) = call_tool(
        &s_wake,
        "kiroku_boot",
        &json!({"agent_id": "neon"}),
        &ctx_s1,
    );
    assert!(!brief_err);
    assert!(
        brief_s1.contains("[RIGOR CUES: 1 eureka"),
        "boot brief must surface compact rigor cue footer:\n{brief_s1}"
    );
    assert!(
        brief_s1.contains("|inf]"),
        "Stage 1 must render inline epistemic badge:\n{brief_s1}"
    );
    // Stage 2 boot (`stage="context"`) MUST also render rigor badges on deferred facts/items (P1-7)!
    let (brief_s2, s2_err) = call_tool(
        &s_wake,
        "kiroku_boot",
        &json!({"agent_id": "neon", "stage": "context"}),
        &ctx_s1,
    );
    assert!(!s2_err);
    assert!(
        brief_s2.contains("[eng|inf]"),
        "Stage 2 MORE RECENT must preserve |inf] rigor badge:\n{brief_s2}"
    );
    assert!(
        brief_s2.contains("[ref]"),
        "Stage 2 MORE FACTS must preserve [ref] rigor badge:\n{brief_s2}"
    );

    // Dismiss cue -> cooldown prevents immediate re-queueing, AND re-resolving an already-resolved cue fails!
    let (ack, e_ack) = call_mcp_json(
        &s_wake,
        "kiroku_pending",
        json!({
            "action": "acknowledge_rigor",
            "agent_id": "neon",
            "cue_id": cue_id,
            "cue_status": "dismissed",
            "notes": "Deferred to next week"
        }),
        "neon",
    );
    assert!(!e_ack);
    assert_eq!(ack["resolved"], true);

    let (_, e_re_resolve) = call_mcp_json(
        &s_wake,
        "kiroku_pending",
        json!({
            "action": "acknowledge_rigor",
            "agent_id": "neon",
            "cue_id": cue_id,
            "cue_status": "acknowledged",
            "notes": "attempting to overwrite dismissed cue"
        }),
        "neon",
    );
    assert!(
        e_re_resolve,
        "resolve_rigor_cue must reject overwriting an already-resolved cue"
    );

    let (q_cool, _) = call_mcp_json(
        &s_wake,
        "kiroku_pending",
        json!({
            "action": "queue_rigor_cue",
            "agent_id": "neon",
            "cue_kind": "morning_eureka",
            "item_type": "episode",
            "item_id": parked.id,
            "trigger_item_id": breakthrough.id,
            "summary": "Should be suppressed by 7d cooldown"
        }),
        "neon",
    );
    assert_eq!(q_cool["queued"], false);
    assert_eq!(q_cool["suppressed_by_cooldown"], true);

    // P2 Negative Control: well-evidenced `confirmed` dominance must NOT falsely trip entropy collapse!
    let tmp_good = TempDir::new().unwrap();
    let mut cfg_good = test_cfg(&tmp_good, "strict");
    cfg_good.rigor.entropy_min_samples = 10;
    let s_good = ChronicleStore::open(cfg_good).unwrap();
    for i in 0..12 {
        s_good
            .record_episode(
                &format!("Well-Evidenced Confirmed Benchmark #{i}"),
                "Each item backed by an explicit commit SHA.",
                RecordEpisodeOpts {
                    author_agent: Some("neon"),
                    category: "engineering",
                    epistemic_status: Some("confirmed"),
                    evidence_ref: Some(&format!("commit deadbeef{i:02}")),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
    }
    let ent_good = s_good.tag_entropy_report().unwrap();
    assert_eq!(
        ent_good["collapsed"], false,
        "well-evidenced confirmed vault must NOT be flagged as collapsed: {ent_good}"
    );
}

/// GPT-6.3-Astra #5: Deterministic 4-Condition Retrospective Integration Ablation Benchmark.
///
/// Compares four REAL configurations (no hardcoded outcome constants, dynamic `Utc::now()` dates,
/// negative controls, and correction-propagation measurement):
/// - **A:** `mode="off"`, chronological episodic retrieval (last 5 episodes)
/// - **B:** `mode="off"`, episodic retrieval + semantic chapter consolidation
/// - **C:** `mode="advisory"`, `sleep_eureka_sweep=false` — epistemic status, evidence genealogy & correction propagation
/// - **D:** `mode="advisory"`, `sleep_eureka_sweep=true` — C + prospective metacognition (`reconsider_if`) & Morning Eureka
#[test]
fn test_four_condition_retrospective_ablation_benchmark() {
    let tmp = TempDir::new().unwrap();
    let mut cfg_d = test_cfg(&tmp, "advisory");
    cfg_d.rigor.sleep_eureka_sweep = true;
    let store_d = ChronicleStore::open(cfg_d.clone()).unwrap();

    // T0: Prematurely parked high-value solution (buried 45 days ago behind 12 later episodes)
    let parked = store_d
        .record_episode(
            "Zero-Copy DMA Audio Ring",
            "Parked zero-copy DMA audio ring buffer because hardware cacheline alignment exceeded 64B budget.",
            RecordEpisodeOpts {
                occurred_at: Some(&iso_days_ago(45)),
                author_agent: Some("neon"),
                category: "research",
                projects: vec!["TempleOS64".into()],
                epistemic_status: Some("inferred"),
                investigation_status: Some("parked"),
                reconsider_if: Some("hardware cacheline alignment drops within 64B budget"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // Negative control: unrelated parked item in the exact same project (`TempleOS64`)
    let unrelated_parked = store_d
        .record_episode(
            "Font Kerning Subpixel Experiment",
            "Parked font kerning experiment because glyph bitmap atlas lacks alpha channel.",
            RecordEpisodeOpts {
                occurred_at: Some(&iso_days_ago(44)),
                author_agent: Some("neon"),
                category: "research",
                projects: vec!["TempleOS64".into()],
                epistemic_status: Some("speculation"),
                investigation_status: Some("parked"),
                reconsider_if: Some("glyph bitmap atlas gains alpha channel"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // T1: 1 mistaken claim echoed by 3 sibling lineages (circular corroboration + correction propagation test)
    let bad_root = store_d
        .record_episode(
            "Claimed VI Interrupt Bug",
            "Speculated that VI interrupt handler drops frames under load.",
            RecordEpisodeOpts {
                occurred_at: Some(&iso_days_ago(43)),
                author_agent: Some("neon"),
                category: "research",
                epistemic_status: Some("speculation"),
                evidence_basis: Some("observed_directly"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let mut distractor_ids = vec![
        parked.id.clone(),
        unrelated_parked.id.clone(),
        bad_root.id.clone(),
    ];
    let mut last_echo_id = String::new();
    for (idx, ag) in ["opus", "mythos", "savant"].iter().enumerate() {
        let ep = store_d
            .record_episode(
                &format!("Repeated VI Interrupt Note #{idx}"),
                "Echoing neon's VI interrupt speculation.",
                RecordEpisodeOpts {
                    occurred_at: Some(&iso_days_ago(42 - idx as i64)),
                    author_agent: Some(ag),
                    category: "research",
                    epistemic_status: Some("speculation"),
                    evidence_basis: Some("derived"),
                    evidence_links: vec![EvidenceLink {
                        rel: "derived_from".into(),
                        target_id: bad_root.id.clone(),
                    }],
                    embed: true,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        last_echo_id = ep.id.clone();
        distractor_ids.push(ep.id);
    }

    // T2: 10 intervening routine engineering episodes pushing T0 far outside recency window
    for i in 0..10 {
        let ep = store_d
            .record_episode(
                &format!("Routine UI Polish Day {i}"),
                "Adjusted sprite palette and window border padding.",
                RecordEpisodeOpts {
                    occurred_at: Some(&iso_days_ago(30 - i)),
                    author_agent: Some("neon"),
                    category: "engineering",
                    epistemic_status: Some("confirmed"),
                    evidence_ref: Some("ui-test-pass"),
                    embed: true,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        distractor_ids.push(ep.id);
    }

    // Consolidate a chapter for Condition B+
    store_d
        .consolidate_chapter(
            "week",
            &date_days_ago(45),
            &date_days_ago(20),
            "Earlier Audio & UI Sprint",
            "Worked on audio ring experiments, VI notes, and UI polish.",
            &distractor_ids,
            Some("group"),
            Some("neon"),
            &["TempleOS64".into()],
            &[],
            &[],
            true,
        )
        .unwrap();

    // T3 (Delayed Information — dynamic timestamp 2 hours ago, never time-bombs!):
    // Breakthrough removes T0's exact blocker, AND bad_root is refuted!
    let breakthrough = store_d
        .record_episode(
            "Aligned 64B Hardware Cacheline Allocator",
            "Confirmed new allocator keeps hardware cacheline alignment strictly within 64B budget for DMA buffers.",
            RecordEpisodeOpts {
                occurred_at: Some(&iso_hours_ago(2)),
                author_agent: Some("neon"),
                category: "research",
                projects: vec!["TempleOS64".into()],
                epistemic_status: Some("confirmed"),
                investigation_status: Some("active"),
                evidence_ref: Some("commit 963b5ed"),
                embed: true,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    store_d
        .amend_item(
            "episode",
            &bad_root.id,
            AmendOpts {
                epistemic_status: Some("refuted"),
                rival_refutation: Some("Profiler showed frames dropped in audio mixer, not VI ISR"),
                reason: "Refuted VI interrupt root claim",
                caller_agent: Some("neon"),
                embed: false,
                ..AmendOpts::default()
            },
        )
        .unwrap();

    // Condition A: `mode="off"`, recent chronological window (last 5 episodes)
    let store_off = ChronicleStore::open(test_cfg(&tmp, "off")).unwrap();
    let cond_a_recent = store_off
        .timeline(None, None, "episodes", None, None, Some("neon"), 5, "desc")
        .unwrap();
    let cond_a_recovered = cond_a_recent["episodes"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["id"] == parked.id);
    let cond_a_pend = store_off
        .pending_consolidation(Some("neon"), 15, 6, false)
        .unwrap();
    let cond_a_circular_caught = cond_a_pend.get("rigor").is_some();

    // Condition B: `mode="off"`, episodic + chapter consolidation (search for breakthrough terms in chapters)
    let cond_b_hits = store_off
        .search(
            "cacheline alignment 64B",
            SearchOpts {
                scopes: Some(vec!["chapters".into()]),
                caller_agent: Some("neon"),
                mode: "fts",
                limit: 5,
                ..SearchOpts::default()
            },
        )
        .unwrap();
    let cond_b_recovered = cond_b_hits
        .iter()
        .any(|h| h.snippet.contains("Zero-Copy DMA Audio Ring"));
    let cond_b_circular_caught = cond_a_pend.get("rigor").is_some();

    // Condition C: `mode="advisory"`, `sleep_eureka_sweep=false` — genealogy + correction propagation, no eureka sweep
    let mut cfg_c = test_cfg(&tmp, "advisory");
    cfg_c.rigor.sleep_eureka_sweep = false;
    let store_c = ChronicleStore::open(cfg_c).unwrap();
    let status_c = store_c
        .rigor_status(Some("neon"), Some("open"), 10)
        .unwrap();
    let cond_c_circular_caught = !status_c["drift_audit"]["circular_corroboration"]
        .as_array()
        .unwrap()
        .is_empty();
    let cond_c_recovered = status_c["eureka_candidates"]["candidates"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c["parked_id"] == parked.id && c["breakthrough_id"] == breakthrough.id);
    let echo_read_c = store_c
        .read_item("episode", &last_echo_id, 0, false, Some("neon"))
        .unwrap();
    let cond_c_correction_propagated = echo_read_c["genealogy_summary"]["has_refuted_root"]
        .as_bool()
        .unwrap_or(false);

    // Condition D: `mode="advisory"`, `sleep_eureka_sweep=true` — full stack + negative control
    let status_d = store_d
        .rigor_status(Some("neon"), Some("open"), 10)
        .unwrap();
    let cond_d_circular_caught = !status_d["drift_audit"]["circular_corroboration"]
        .as_array()
        .unwrap()
        .is_empty();
    let d_cands = status_d["eureka_candidates"]["candidates"]
        .as_array()
        .unwrap();
    let cond_d_recovered = d_cands
        .iter()
        .any(|c| c["parked_id"] == parked.id && c["breakthrough_id"] == breakthrough.id);
    let cond_d_negative_control_clean = !d_cands
        .iter()
        .any(|c| c["parked_id"] == unrelated_parked.id);

    assert!(!cond_a_recovered && !cond_a_circular_caught);
    assert!(!cond_b_recovered && !cond_b_circular_caught);
    assert!(cond_c_circular_caught && cond_c_correction_propagated && !cond_c_recovered);
    assert!(
        cond_d_circular_caught && cond_d_recovered && cond_d_negative_control_clean,
        "Condition D failed: circular={cond_d_circular_caught}, recovered={cond_d_recovered}, neg_clean={cond_d_negative_control_clean}, cands={d_cands:?}"
    );
}

#[test]
fn test_config_toml_rigor_section_parses_and_defaults_off() {
    let tmp = TempDir::new().unwrap();
    let cfg_path: PathBuf = tmp.path().join("config.toml");
    fs::write(
        &cfg_path,
        r#"
[rigor]
mode = "strict"
categories = ["engineering", "research"]
projects = [" TempleOS64 ", " qwen4-hyperopt "]
fact_scope = "projects_only"
prior_art_top_k = 5
prior_art_min_similarity = 1.75
eureka_wake_sleep = true
"#,
    )
    .unwrap();
    let cfg = ChronicleConfig::from_env(Some(tmp.path().to_path_buf()), Some("neon"));
    assert_eq!(cfg.rigor.normalized_mode(), "strict");
    assert_eq!(cfg.rigor.fact_scope, "projects_only");
    assert_eq!(cfg.rigor.prior_art_top_k, 5);
    assert_eq!(cfg.rigor.prior_art_min_similarity, Some(1.0));
    assert!(cfg.rigor.eureka_wake_sleep);
    assert!(cfg.rigor_applies_to_episode("research", &["TempleOS64".into()]));
    assert!(!cfg.rigor_applies_to_episode("research", &["OtherProject".into()]));
    assert!(!cfg.rigor_applies_to_episode("relational", &["TempleOS64".into()]));
    assert!(cfg.rigor_applies_to_fact("group", "TempleOS64", "architecture"));
    assert!(!cfg.rigor_applies_to_fact("group", "OtherProject", "architecture"));
}

#[test]
fn test_opus_audit_p1_1_cycle_dag_p1_2_fact_confidence_and_p2_guards() {
    use kiroku::mcp::{CallContext, call_tool};
    use serde_json::json;

    // 1. P1-1: Chain (B -> A), Diamond (D -> B,C -> A), and Two-Root (C -> A,B) read from child
    //    must NOT falsely report has_derivation_cycle or circular_corroboration_warning,
    //    while real directed cycles (2-cycle and 3-cycle) MUST still fire!
    {
        let tmp = TempDir::new().unwrap();
        let store = ChronicleStore::open(test_cfg(&tmp, "advisory")).unwrap();
        let mk = |title: &str, author: &str, links: Vec<EvidenceLink>| {
            store
                .record_episode_with_rigor(
                    title,
                    "Empirical finding narrative.",
                    RecordEpisodeOpts {
                        author_agent: Some(author),
                        category: "research",
                        projects: vec!["dag".into()],
                        epistemic_status: Some("inferred"),
                        evidence_links: links,
                        embed: false,
                        ..RecordEpisodeOpts::default()
                    },
                )
                .unwrap()
                .0
        };

        // Chain: B derived_from A
        let a = mk("Root A", "neon", vec![]);
        let b = mk(
            "Child B",
            "opus",
            vec![EvidenceLink {
                rel: "derived_from".into(),
                target_id: a.id.clone(),
            }],
        );
        let read_b = store
            .read_item("episode", &b.id, 0, false, Some("neon"))
            .unwrap();
        assert_eq!(
            read_b["genealogy_summary"]["has_derivation_cycle"], false,
            "plain B->A chain must not be a cycle: {read_b}"
        );
        assert_eq!(
            read_b["genealogy_summary"]["circular_corroboration_warning"],
            false
        );

        // Diamond: D -> {B, C}, B -> A, C -> A
        let c = mk(
            "Branch C",
            "mythos",
            vec![EvidenceLink {
                rel: "derived_from".into(),
                target_id: a.id.clone(),
            }],
        );
        let d = mk(
            "Diamond D",
            "grok",
            vec![
                EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: b.id.clone(),
                },
                EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: c.id.clone(),
                },
            ],
        );
        let read_d = store
            .read_item("episode", &d.id, 0, false, Some("neon"))
            .unwrap();
        assert_eq!(
            read_d["genealogy_summary"]["has_derivation_cycle"], false,
            "diamond DAG must not be a cycle: {read_d}"
        );
        assert_eq!(
            read_d["genealogy_summary"]["root_ids"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        // Two independent roots: J -> {R1, R2}
        let r1 = mk("Independent Root 1", "neon", vec![]);
        let r2 = mk("Independent Root 2", "opus", vec![]);
        let join = mk(
            "Two-Root Synthesis",
            "mythos",
            vec![
                EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: r1.id.clone(),
                },
                EvidenceLink {
                    rel: "derived_from".into(),
                    target_id: r2.id.clone(),
                },
            ],
        );
        let read_join = store
            .read_item("episode", &join.id, 0, false, Some("neon"))
            .unwrap();
        assert_eq!(
            read_join["genealogy_summary"]["has_derivation_cycle"], false,
            "two-root join must not be a cycle: {read_join}"
        );
        assert_eq!(
            read_join["genealogy_summary"]["circular_corroboration_warning"],
            false
        );
        assert_eq!(read_join["genealogy_summary"]["independent_sources"], 2);

        // True 2-cycle: X <-> Y MUST fire!
        let x = mk("Cycle X", "neon", vec![]);
        let y = mk(
            "Cycle Y",
            "opus",
            vec![EvidenceLink {
                rel: "derived_from".into(),
                target_id: x.id.clone(),
            }],
        );
        store
            .amend_item(
                "episode",
                &x.id,
                AmendOpts {
                    caller_agent: Some("neon"),
                    evidence_links: Some(vec![EvidenceLink {
                        rel: "derived_from".into(),
                        target_id: y.id.clone(),
                    }]),
                    reason: "link back to Y",
                    ..AmendOpts::default()
                },
            )
            .unwrap();
        let read_y = store
            .read_item("episode", &y.id, 0, false, Some("neon"))
            .unwrap();
        assert_eq!(
            read_y["genealogy_summary"]["has_derivation_cycle"], true,
            "real 2-cycle MUST trigger has_derivation_cycle"
        );
        assert_eq!(
            read_y["genealogy_summary"]["circular_corroboration_warning"],
            true
        );
    }

    // 2. P1-2: mode = "off" MCP kiroku_fact_set without confidence preserves stored 0.4,
    //    writes ZERO epistemic_transitions, and still refreshes stale volatile facts!
    {
        let tmp = TempDir::new().unwrap();
        let store = ChronicleStore::open(test_cfg(&tmp, "off")).unwrap();
        let ctx_opus = CallContext {
            default_agent_id: "opus".into(),
            thread_id: None,
            brief_budget: None,
        };
        let (t1, err1) = call_tool(
            &store,
            "kiroku_fact_set",
            &json!({
                "subject": "Kiroku",
                "predicate": "status",
                "object": "running smoothly",
                "scope": "group",
                "author_agent": "opus",
                "confidence": 0.4
            }),
            &ctx_opus,
        );
        assert!(!err1, "{t1}");
        let v1: serde_json::Value = serde_json::from_str(&t1).unwrap();
        let fid = v1["fact"]["id"].as_str().unwrap().to_string();
        assert!((v1["fact"]["confidence"].as_f64().unwrap() - 0.4).abs() < 1e-6);

        // Neon re-asserts same fact without passing confidence
        let ctx_neon = CallContext {
            default_agent_id: "neon".into(),
            thread_id: None,
            brief_budget: None,
        };
        let (t2, err2) = call_tool(
            &store,
            "kiroku_fact_set",
            &json!({
                "subject": "Kiroku",
                "predicate": "status",
                "object": "running smoothly",
                "scope": "group",
                "author_agent": "neon"
            }),
            &ctx_neon,
        );
        assert!(!err2, "{t2}");
        let v2: serde_json::Value = serde_json::from_str(&t2).unwrap();
        assert_eq!(v2["unchanged"], true);
        assert!(
            (v2["fact"]["confidence"].as_f64().unwrap() - 0.4).abs() < 1e-6,
            "omitting confidence must preserve stored 0.4: {v2}"
        );
        let read_f = store
            .read_item("fact", &fid, 0, false, Some("neon"))
            .unwrap();
        assert!(
            read_f["status_transitions"]
                .as_array()
                .map(|a| a.is_empty())
                .unwrap_or(true),
            "mode=off re-assert must not write epistemic_transitions: {read_f}"
        );
    }

    // 3. P2-2 & P2-3: Oversized rigor cue rejected + created_by recorded + drift audit does not
    //    count sibling private facts!
    {
        let tmp = TempDir::new().unwrap();
        let store = ChronicleStore::open(test_cfg(&tmp, "advisory")).unwrap();
        let ctx = CallContext {
            default_agent_id: "opus".into(),
            thread_id: None,
            brief_budget: None,
        };
        let huge = "x".repeat(1200);
        let (err_txt, is_err) = call_tool(
            &store,
            "kiroku_pending",
            &json!({
                "action": "queue_rigor_cue",
                "agent_id": "neon",
                "cue_kind": "drift_review",
                "summary": huge
            }),
            &ctx,
        );
        assert!(
            is_err && err_txt.contains("maximum length"),
            "oversized cue must fail: {err_txt}"
        );

        let (ok_txt, is_err2) = call_tool(
            &store,
            "kiroku_pending",
            &json!({
                "action": "queue_rigor_cue",
                "agent_id": "neon",
                "cue_kind": "drift_review",
                "summary": "Check premise X"
            }),
            &ctx,
        );
        assert!(!is_err2, "{ok_txt}");
        let ok_v: serde_json::Value = serde_json::from_str(&ok_txt).unwrap();
        assert_eq!(ok_v["created_by"], "opus");

        // Drift scope isolation: group speculation episode grounded ONLY by Opus's private fact
        // must NOT show up in Neon's drift audit!
        let ep = store
            .record_episode_with_rigor(
                "Shared Speculation",
                "Unverified hypothesis.",
                RecordEpisodeOpts {
                    author_agent: Some("neon"),
                    category: "research",
                    projects: vec!["iso".into()],
                    epistemic_status: Some("speculation"),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap()
            .0;
        store
            .fact_set(
                "PrivateBench",
                "note",
                "Opus private grounding",
                "opus",
                Some("opus"),
                None,
                None,
                Some(&ep.id),
                0.9,
                "",
                true,
                false,
            )
            .unwrap();
        let neon_rigor = store.rigor_status(Some("neon"), Some("open"), 10).unwrap();
        let neon_lb = neon_rigor["drift_audit"]["load_bearing_unverified"]
            .as_array()
            .unwrap();
        assert!(
            !neon_lb.iter().any(|x| x["id"] == ep.id),
            "Neon drift audit must not count Opus's private fact: {neon_lb:?}"
        );
        let opus_rigor = store.rigor_status(Some("opus"), Some("open"), 10).unwrap();
        let opus_lb = opus_rigor["drift_audit"]["load_bearing_unverified"]
            .as_array()
            .unwrap();
        assert!(
            opus_lb.iter().any(|x| x["id"] == ep.id),
            "Opus drift audit should still count Opus's own private fact: {opus_lb:?}"
        );
    }
}

#[test]
fn test_v143_privacy_rigor_combined_digests_redaction_and_discreet_isolation() {
    // 1. P1-4: All 4 combinations of (rigor × discreet) + challenge_discreet through seal,
    //    verify_integrity, snapshot validation, and tamper detection on both rigor & privacy cols!
    {
        let tmp = TempDir::new().unwrap();
        let cfg = test_cfg(&tmp, "advisory");
        let store = ChronicleStore::open(cfg.clone()).unwrap();

        // (a) plain legacy (no rigor, no discreet)
        let ep_plain = store
            .record_episode(
                "Plain Group Note",
                "Everyday group note without rigor.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    category: "relational",
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();

        // (b) discreet-only (no rigor, discreet=true)
        let ep_discreet_only = store
            .record_episode(
                "Discreet Only Note",
                "Oops meant private.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    category: "relational",
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        store
            .amend_item_with_privacy(
                "episode",
                &ep_discreet_only.id,
                AmendOpts {
                    caller_agent: Some("opus"),
                    reason: "meant private",
                    ..AmendOpts::default()
                },
                None,
                Some(true),
            )
            .unwrap();

        // (c) rigor-only (rigor=on, discreet=false)
        let ep_rigor_only = store
            .record_episode(
                "Rigor Only Note",
                "Measured 42ns cache latency.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    category: "research",
                    epistemic_status: Some("confirmed"),
                    evidence_ref: Some("bench_42ns.log"),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();

        // (d) combined rigor + discreet + challenge_discreet
        let ep_both = store
            .record_episode(
                "Combined Rigor Discreet Note",
                "Speculative benchmark claim.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    category: "research",
                    epistemic_status: Some("speculation"),
                    investigation_status: Some("parked"),
                    reconsider_if: Some("bench_v2 ships"),
                    evidence_links: vec![EvidenceLink {
                        rel: "derived_from".into(),
                        target_id: ep_rigor_only.id.clone(),
                    }],
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        store
            .amend_item_with_privacy(
                "episode",
                &ep_both.id,
                AmendOpts {
                    caller_agent: Some("opus"),
                    reason: "premature claim",
                    ..AmendOpts::default()
                },
                None,
                Some(true),
            )
            .unwrap();

        // Verify all 4 combinations pass full integrity + snapshot verification
        let v_before = store.verify_integrity(None, true).unwrap();
        assert_eq!(v_before["ok"], true, "all 4 combos must verify: {v_before}");

        // Sibling challenges discreet on the combined rigor+discreet episode -> must remain ok: true!
        store
            .challenge_episode_discreet(&ep_both.id, "publicly cited in PR #99", Some("neon"))
            .unwrap();
        let v_after_ch = store.verify_integrity(None, true).unwrap();
        assert_eq!(
            v_after_ch["ok"], true,
            "combined rigor + challenged discreet must verify: {v_after_ch}"
        );

        // Verify CREW boot lifts veil AND includes rigor suffix alongside challenge badge!
        let boot_payload = store.boot(Some("neon"), 5, 5, 5, 20).unwrap();
        let brief = kiroku::brief::render_boot_brief(&boot_payload, 16_000);
        assert!(
            brief.contains("Combined Rigor Discreet Note"),
            "challenged discreet title should be visible: {brief}"
        );
        assert!(
            brief.contains("[DISCREET CHALLENGED by neon: \"publicly cited in PR #99\"]"),
            "challenge badge missing: {brief}"
        );
        assert!(
            brief.contains("spec/parked") || brief.contains("|spec"),
            "rigor suffix should still appear on challenged CREW line: {brief}"
        );
        // Meanwhile unchallenged discreet-only episode stays veiled!
        assert!(
            !brief.contains("Discreet Only Note") && brief.contains("meant private"),
            "unchallenged discreet episode must remain veiled: {brief}"
        );

        // Out-of-band SQLite tamper checks on combined episode:
        // Tamper 1: mutate rigor column (`epistemic_status`) -> MUST fail integrity!
        let raw_conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        raw_conn
            .execute(
                "UPDATE episodes SET epistemic_status = 'confirmed' WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        let v_tamper_rigor = store.verify_integrity(None, true).unwrap();
        assert_eq!(
            v_tamper_rigor["ok"], false,
            "tampering epistemic_status on combined episode must be detected"
        );
        // Restore rigor col -> ok again
        raw_conn
            .execute(
                "UPDATE episodes SET epistemic_status = 'speculation' WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        assert_eq!(store.verify_integrity(None, true).unwrap()["ok"], true);

        // Tamper 2: mutate privacy column (`discreet`) -> MUST fail integrity!
        raw_conn
            .execute(
                "UPDATE episodes SET discreet = 0 WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        let v_tamper_priv = store.verify_integrity(None, true).unwrap();
        assert_eq!(
            v_tamper_priv["ok"], false,
            "tampering discreet on combined episode must be detected"
        );
        raw_conn
            .execute(
                "UPDATE episodes SET discreet = 1 WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        assert_eq!(store.verify_integrity(None, true).unwrap()["ok"], true);

        // Tamper 3: mutate `discreet_challenge_reason` -> MUST fail integrity!
        raw_conn
            .execute(
                "UPDATE episodes SET discreet_challenge_reason = 'forged' WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        assert_eq!(store.verify_integrity(None, true).unwrap()["ok"], false);
        raw_conn
            .execute(
                "UPDATE episodes SET discreet_challenge_reason = 'publicly cited in PR #99' WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        assert_eq!(store.verify_integrity(None, true).unwrap()["ok"], true);

        // Tamper 4 (v1.4.4 column): mutate `discreet_reason` on combined rigor+discreet episode -> MUST fail!
        raw_conn
            .execute(
                "UPDATE episodes SET discreet_reason = 'forged reason' WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        assert_eq!(store.verify_integrity(None, true).unwrap()["ok"], false);
        raw_conn
            .execute(
                "UPDATE episodes SET discreet_reason = 'premature claim' WHERE id = ?1",
                rusqlite::params![ep_both.id],
            )
            .unwrap();
        assert_eq!(store.verify_integrity(None, true).unwrap()["ok"], true);
        let _ = ep_plain;
    }

    // 2. P1-3a (private target redaction in evidence_links) + P1-3b (pre-promotion epistemic_transitions
    //    filtering) + P2-1 (discreet skipped in sibling eureka & noted in prior_art / genealogy)!
    {
        let tmp = TempDir::new().unwrap();
        let store = ChronicleStore::open(test_cfg(&tmp, "advisory")).unwrap();

        // P1-3a: Opus private episode with revealing title slug linked from a group episode
        let priv_ep = store
            .record_episode(
                "SecretPrivateDiarySlug991",
                "Opus private notes.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    visibility: "private",
                    category: "research",
                    epistemic_status: Some("speculation"),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        let grp_ep = store
            .record_episode(
                "Public Summary Referencing Private",
                "Group episode with link to private item.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    visibility: "group",
                    category: "research",
                    epistemic_status: Some("inferred"),
                    evidence_links: vec![EvidenceLink {
                        rel: "derived_from".into(),
                        target_id: priv_ep.id.clone(),
                    }],
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();

        // Sibling Neon MUST NOT see `priv_ep.id` (nor slug) in `read_item` OR `timeline`!
        let neon_read = store
            .read_item("episode", &grp_ep.id, 0, false, Some("neon"))
            .unwrap();
        let neon_read_str = serde_json::to_string(&neon_read).unwrap();
        assert!(
            !neon_read_str.contains(&priv_ep.id)
                && !neon_read_str.contains("secretprivatediaryslug991"),
            "sibling read_item must redact private evidence_links target: {neon_read_str}"
        );
        let neon_tl = store
            .timeline_with_rigor(
                None,
                None,
                "episodes",
                None,
                None,
                Some("neon"),
                20,
                "desc",
                None,
                None,
            )
            .unwrap();
        let neon_tl_str = serde_json::to_string(&neon_tl).unwrap();
        assert!(
            !neon_tl_str.contains(&priv_ep.id)
                && !neon_tl_str.contains("secretprivatediaryslug991"),
            "sibling timeline must redact private evidence_links target: {neon_tl_str}"
        );
        // Author Opus STILL sees their own link
        let opus_read = store
            .read_item("episode", &grp_ep.id, 0, false, Some("opus"))
            .unwrap();
        assert!(
            serde_json::to_string(&opus_read)
                .unwrap()
                .contains(&priv_ep.id),
            "author must still see own private evidence_link"
        );

        // P1-3a site 1 (Round-2 catch): `kiroku_fact_set` in-place update AND `read_item("fact")`
        // MUST redact Opus's private `evidence_links` from sibling Neon!
        let opus_fact = store
            .fact_set_with_rigor(
                "SharedBench",
                "latency",
                "14ns",
                "group",
                Some("opus"),
                None,
                None,
                None,
                Some(0.6),
                "",
                true,
                false,
                FactRigorOpts {
                    epistemic_status: Some("inferred"),
                    evidence_links: vec![EvidenceLink {
                        rel: "derived_from".into(),
                        target_id: priv_ep.id.clone(),
                    }],
                    ..FactRigorOpts::default()
                },
            )
            .unwrap();
        let fid = opus_fact["fact"]["id"].as_str().unwrap().to_string();
        let neon_fact_read = store
            .read_item("fact", &fid, 0, false, Some("neon"))
            .unwrap();
        assert!(
            !serde_json::to_string(&neon_fact_read)
                .unwrap()
                .contains(&priv_ep.id),
            "sibling read_item(fact) must redact private evidence_links: {neon_fact_read}"
        );
        let neon_fact_upd = store
            .fact_set_with_rigor(
                "SharedBench",
                "latency",
                "14ns",
                "group",
                Some("neon"),
                None,
                None,
                None,
                Some(0.75),
                "",
                true,
                false,
                FactRigorOpts::default(),
            )
            .unwrap();
        let neon_fact_upd_str = serde_json::to_string(&neon_fact_upd).unwrap();
        assert!(
            !neon_fact_upd_str.contains(&priv_ep.id)
                && !neon_fact_upd_str.contains("secretprivatediaryslug991"),
            "sibling fact_set in-place update must redact private evidence_links: {neon_fact_upd_str}"
        );

        // P1-3a site 2 (Round-2 catch): `read_item("chapter", ..., include_source_episodes=true)`
        // MUST redact private `evidence_links` and `caused_by` on source episodes!
        let ch = store
            .consolidate_chapter(
                "day",
                &grp_ep.local_date,
                &grp_ep.local_date,
                "Public Chapter",
                "Summary of public work.",
                &[grp_ep.id.clone()],
                Some("opus"),
                Some("opus"),
                &[],
                &[],
                &[],
                false,
            )
            .unwrap();
        let neon_ch_read = store
            .read_item("chapter", &ch.id, 0, true, Some("neon"))
            .unwrap();
        let neon_ch_str = serde_json::to_string(&neon_ch_read).unwrap();
        assert!(
            !neon_ch_str.contains(&priv_ep.id)
                && !neon_ch_str.contains("secretprivatediaryslug991"),
            "sibling chapter read with include_source_episodes=true must redact private links: {neon_ch_str}"
        );

        // P1-3b: Pre-promotion epistemic_transitions hidden from siblings after private -> group!
        let promo_ep = store
            .record_episode(
                "Promoted Research Note",
                "Initially private draft.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    visibility: "private",
                    category: "research",
                    epistemic_status: Some("speculation"),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        // Pre-promotion transition while STILL private
        store
            .amend_item_with_privacy(
                "episode",
                &promo_ep.id,
                AmendOpts {
                    caller_agent: Some("opus"),
                    epistemic_status: Some("inferred"),
                    evidence_ref: Some("PRIVATE_DIARY_REF_777"),
                    reason: "PRIVATE_PRE_PROMO_REASON_777",
                    ..AmendOpts::default()
                },
                None,
                None,
            )
            .unwrap();
        // Promote private -> group with a custom reason
        store
            .amend_item_with_privacy(
                "episode",
                &promo_ep.id,
                AmendOpts {
                    caller_agent: Some("opus"),
                    reason: "Ready to share with crew",
                    ..AmendOpts::default()
                },
                Some("group"),
                None,
            )
            .unwrap();
        // Post-promotion transition while group
        store
            .amend_item_with_privacy(
                "episode",
                &promo_ep.id,
                AmendOpts {
                    caller_agent: Some("opus"),
                    epistemic_status: Some("confirmed"),
                    evidence_ref: Some("PUBLIC_BENCH_REF_888"),
                    reason: "PUBLIC_POST_PROMO_REASON_888",
                    ..AmendOpts::default()
                },
                None,
                None,
            )
            .unwrap();

        let neon_promo_read = store
            .read_item("episode", &promo_ep.id, 0, false, Some("neon"))
            .unwrap();
        let neon_trans = neon_promo_read["status_transitions"].as_array().unwrap();
        let neon_trans_str = serde_json::to_string(&neon_trans).unwrap();
        assert!(
            !neon_trans_str.contains("PRIVATE_PRE_PROMO_REASON_777")
                && !neon_trans_str.contains("PRIVATE_DIARY_REF_777"),
            "sibling must NOT see pre-promotion epistemic_transitions: {neon_trans_str}"
        );
        assert!(
            neon_trans_str.contains("PUBLIC_POST_PROMO_REASON_888"),
            "sibling MUST still see post-promotion epistemic_transitions: {neon_trans_str}"
        );
        let opus_promo_read = store
            .read_item("episode", &promo_ep.id, 0, false, Some("opus"))
            .unwrap();
        assert_eq!(
            opus_promo_read["status_transitions"]
                .as_array()
                .unwrap()
                .len(),
            2,
            "author must still see all own transitions"
        );

        // P1-3b durability across `--force-rebuild-chain`: rebuilding the integrity ledger from
        // scratch MUST preserve BOTH pre-promotion `amendment_history` redaction AND pre-promotion
        // `epistemic_transitions` redaction!
        store
            .reseal_integrity(None, "force rebuild durability check", true)
            .unwrap();
        assert_eq!(
            store.verify_integrity(None, true).unwrap()["ok"],
            true,
            "post force-rebuild-chain store must verify ok: true"
        );
        let neon_post_rebuild = store
            .read_item("episode", &promo_ep.id, 0, false, Some("neon"))
            .unwrap();
        let neon_post_rebuild_str = serde_json::to_string(&neon_post_rebuild).unwrap();
        assert!(
            !neon_post_rebuild_str.contains("PRIVATE_PRE_PROMO_REASON_777")
                && !neon_post_rebuild_str.contains("PRIVATE_DIARY_REF_777"),
            "pre-promotion transitions/amendments must remain hidden after --force-rebuild-chain: {neon_post_rebuild_str}"
        );
        assert!(
            neon_post_rebuild_str.contains("PUBLIC_POST_PROMO_REASON_888"),
            "post-promotion transition must remain visible after --force-rebuild-chain: {neon_post_rebuild_str}"
        );

        // P2-1: Unchallenged sibling discreet episode skipped in eureka sweep + carries discreet flag
        //       in prior_art_lookup, evidence graph, drift audit, AND veiled in sleep prompt!
        let discreet_parked = store
            .record_episode(
                "Discreet Parked Quantum Cache Hypothesis",
                "Parked until photonic quantum cache hardware hits 10x throughput.",
                RecordEpisodeOpts {
                    author_agent: Some("opus"),
                    visibility: "group",
                    category: "research",
                    epistemic_status: Some("speculation"),
                    investigation_status: Some("parked"),
                    reconsider_if: Some("photonic quantum cache hits 10x throughput"),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();
        store
            .amend_item_with_privacy(
                "episode",
                &discreet_parked.id,
                AmendOpts {
                    caller_agent: Some("opus"),
                    reason: "half-baked draft",
                    ..AmendOpts::default()
                },
                None,
                Some(true),
            )
            .unwrap();

        // Ground `discreet_parked` with a group fact so it enters Neon's load_bearing_unverified drift audit
        store
            .fact_set(
                "QuantumCache",
                "premise",
                "10x photonic cache",
                "group",
                Some("opus"),
                None,
                None,
                Some(&discreet_parked.id),
                0.9,
                "",
                true,
                false,
            )
            .unwrap();

        // Neon records a confirmed breakthrough matching the exact same tokens (WITHOUT pre-linking
        // `discreet_parked` so `prior_art_lookup` does not exclude it as already-cited!)
        let (neon_bt, _, prior_art) = store
            .record_episode_with_rigor(
                "Photonic Quantum Cache 10x Throughput",
                "Photonic quantum cache hardware hits 10x throughput.",
                RecordEpisodeOpts {
                    author_agent: Some("neon"),
                    visibility: "group",
                    category: "research",
                    epistemic_status: Some("confirmed"),
                    evidence_ref: Some("photonic_bench.log"),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap();

        // Prior art hit MUST be found (unconditional!) and carry `discreet: true` + `discretion_note`
        let pa_hit = prior_art
            .iter()
            .find(|h| h["id"] == discreet_parked.id)
            .unwrap_or_else(|| panic!("expected prior_art hit for discreet_parked: {prior_art:?}"));
        assert_eq!(
            pa_hit["discreet"], true,
            "prior_art lost discreet flag: {pa_hit}"
        );
        assert!(
            pa_hit.get("discretion_note").is_some(),
            "prior_art missing discretion_note: {pa_hit}"
        );

        // Now link `neon_bt` -> `discreet_parked` and verify evidence graph hydration carries
        // `discreet: true` + `discretion_note`!
        store
            .amend_item(
                "episode",
                &neon_bt.id,
                AmendOpts {
                    caller_agent: Some("neon"),
                    evidence_links: Some(vec![EvidenceLink {
                        rel: "derived_from".into(),
                        target_id: discreet_parked.id.clone(),
                    }]),
                    reason: "cite prior art",
                    ..AmendOpts::default()
                },
            )
            .unwrap();

        // Evidence graph hydration MUST carry `discreet: true` + `discretion_note`
        let neon_bt_read = store
            .read_item("episode", &neon_bt.id, 0, false, Some("neon"))
            .unwrap();
        let ev_node = neon_bt_read["evidence_links"]
            .as_array()
            .unwrap()
            .iter()
            .find(|n| n["id"] == discreet_parked.id)
            .expect("expected discreet_parked in evidence_links");
        assert_eq!(ev_node["discreet"], true);
        assert!(ev_node.get("discretion_note").is_some());

        // Drift audit MUST carry `discreet: true` + `discretion_note`, AND sleep prompt MUST veil title!
        let neon_rigor = store.rigor_status(Some("neon"), Some("open"), 10).unwrap();
        let neon_lb_hit = neon_rigor["drift_audit"]["load_bearing_unverified"]
            .as_array()
            .unwrap()
            .iter()
            .find(|x| x["id"] == discreet_parked.id)
            .expect("expected discreet_parked in load_bearing_unverified");
        assert_eq!(neon_lb_hit["discreet"], true);
        assert!(neon_lb_hit.get("discretion_note").is_some());

        let pending_neon = store
            .pending_consolidation(Some("neon"), 15, 6, false)
            .unwrap();
        let sleep_prompt = ChronicleStore::render_reflection_prompt(&pending_neon);
        assert!(
            !sleep_prompt.contains("Discreet Parked Quantum Cache Hypothesis"),
            "sleep prompt must veil unchallenged sibling discreet title: {sleep_prompt}"
        );
        assert!(
            sleep_prompt.contains("[discreet — author wished this had been private]"),
            "sleep prompt should show discreet veil for load-bearing sibling ep: {sleep_prompt}"
        );
        let neon_cands = neon_rigor["eureka_candidates"]["candidates"]
            .as_array()
            .unwrap();
        assert!(
            !neon_cands
                .iter()
                .any(|c| c["parked_id"] == discreet_parked.id
                    || c["trigger_id"] == discreet_parked.id),
            "sibling eureka sweep must skip unchallenged discreet episode: {neon_cands:?}"
        );
        // Opus's own eureka sweep still sees Opus's own parked episode!
        let opus_rigor = store.rigor_status(Some("opus"), Some("open"), 10).unwrap();
        let opus_cands = opus_rigor["eureka_candidates"]["candidates"]
            .as_array()
            .unwrap();
        assert!(
            opus_cands
                .iter()
                .any(|c| c["parked_id"] == discreet_parked.id),
            "author's own eureka sweep should still see own parked episode: {opus_cands:?}"
        );
    }
}

use std::fs;
use std::process::Command;
use std::sync::Mutex;

use kiroku::backup::{backup_chronicle, create_pre_migration_backup, sync_offsite_vault};
use kiroku::config::ChronicleConfig;
use kiroku::embedder::verify_onnx_checksums;
use kiroku::extractor::{
    extract_codex_transcripts, extract_pi_omp_transcripts, extract_t3_statev2_transcripts,
};
use kiroku::integrity::{decode_raw_content_ref, encode_raw_content};
use kiroku::models::{EvidenceLink, RawTurn};
use kiroku::storage::{
    AmendOpts, ChronicleStore, FactRigorOpts, RecordEpisodeOpts, SearchOpts, VALID_SCOPES,
};
use rusqlite::{Connection, params};
use serde_json::json;
use tempfile::TempDir;

static ORT_DYLIB_ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvVarGuard {
    key: &'static str,
    prev: Option<std::ffi::OsString>,
}

impl EnvVarGuard {
    fn set(key: &'static str, val: &std::ffi::OsStr) -> Self {
        let prev = std::env::var_os(key);
        // SAFETY: callers hold `ORT_DYLIB_ENV_LOCK` for the entire lifetime of this guard.
        unsafe {
            std::env::set_var(key, val);
        }
        Self { key, prev }
    }
}

impl Drop for EnvVarGuard {
    fn drop(&mut self) {
        // SAFETY: callers hold `ORT_DYLIB_ENV_LOCK` for the entire lifetime of this guard.
        unsafe {
            match self.prev.take() {
                Some(v) => std::env::set_var(self.key, v),
                None => std::env::remove_var(self.key),
            }
        }
    }
}

fn test_cfg(td: &TempDir) -> ChronicleConfig {
    ChronicleConfig::for_test(td.path().join("data"))
}

#[test]
fn test_v0_to_v5_migration_without_author_agent_column() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    fs::create_dir_all(&cfg.data_dir).unwrap();

    // Seed a legacy v0 SQLite DB where `episodes` exists WITHOUT `author_agent` or v1.4.3+ columns.
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute_batch(
            r#"
            PRAGMA user_version = 0;
            CREATE TABLE episodes (
                id TEXT PRIMARY KEY,
                occurred_at TEXT NOT NULL,
                local_date TEXT NOT NULL,
                title TEXT NOT NULL,
                narrative TEXT NOT NULL,
                thread_id TEXT,
                tags_json TEXT NOT NULL DEFAULT '[]',
                people_json TEXT NOT NULL DEFAULT '[]',
                projects_json TEXT NOT NULL DEFAULT '[]',
                significance TEXT NOT NULL DEFAULT 'medium',
                mood TEXT,
                created_at TEXT NOT NULL
            );
            INSERT INTO episodes(id, occurred_at, local_date, title, narrative, created_at)
            VALUES ('ep-legacy-v0', '2026-01-01T00:00:00Z', '2026-01-01', 'Legacy v0 Episode', 'Survived v0 -> v5 migration cleanly.', '2026-01-01T00:00:00Z');
            "#,
        )
        .unwrap();
    }

    let store = ChronicleStore::open(cfg.clone()).unwrap();
    let status = store.schema_status().unwrap();
    assert_eq!(status["schema_version"].as_i64(), Some(5));

    let conn = Connection::open(cfg.db_path()).unwrap();
    let idx_exists: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'idx_episodes_author_created'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        idx_exists, 1,
        "idx_episodes_author_created must exist after migrate_v2"
    );

    let read = store
        .read_item_with_depth("episode", "ep-legacy-v0", 0, false, 1, Some("neon"))
        .unwrap();
    assert_eq!(read["item"]["title"].as_str(), Some("Legacy v0 Episode"));

    let verify = store.verify_integrity(Some("neon"), false).unwrap();
    assert_eq!(verify["ok"].as_bool(), Some(true));
}

#[test]
fn test_v4_to_v5_hmac_missing_key_refusal_and_additive_v5_columns() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.integrity_key = Some(b"test-super-secret-hmac-key-v150!".to_vec());

    // Create a populated HMAC-sealed DB.
    {
        let store = ChronicleStore::open(cfg.clone()).unwrap();
        store
            .record_episode(
                "HMAC Sealed Episode",
                "Recorded under HMAC-SHA256 integrity.",
                RecordEpisodeOpts {
                    author_agent: Some("neon"),
                    ..Default::default()
                },
            )
            .unwrap();
    }

    // Convert the DB into a genuine v4 HMAC fixture: drop v5 tables, v5 rigor indexes, and all 6
    // v5 rigor columns from `episodes` and `facts`, remove the v5 schema_migrations row, and lower
    // `PRAGMA user_version` to 4.
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute_batch(
            r#"
            DROP INDEX IF EXISTS idx_episodes_rigor;
            DROP INDEX IF EXISTS idx_facts_rigor;
            DROP TABLE IF EXISTS epistemic_transitions;
            DROP TABLE IF EXISTS rigor_cues;
            ALTER TABLE episodes DROP COLUMN epistemic_status;
            ALTER TABLE episodes DROP COLUMN investigation_status;
            ALTER TABLE episodes DROP COLUMN evidence_basis;
            ALTER TABLE episodes DROP COLUMN evidence_ref;
            ALTER TABLE episodes DROP COLUMN rival_refutation;
            ALTER TABLE episodes DROP COLUMN reconsider_if;
            ALTER TABLE facts DROP COLUMN epistemic_status;
            ALTER TABLE facts DROP COLUMN investigation_status;
            ALTER TABLE facts DROP COLUMN evidence_basis;
            ALTER TABLE facts DROP COLUMN evidence_ref;
            ALTER TABLE facts DROP COLUMN rival_refutation;
            ALTER TABLE facts DROP COLUMN reconsider_if;
            DELETE FROM schema_migrations WHERE version >= 5;
            PRAGMA user_version = 4;
            "#,
        )
        .unwrap();

        let hmac_rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM integrity_ledger WHERE algo = 'hmac-sha256'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            hmac_rows > 0,
            "genuine v4 fixture must contain HMAC ledger rows"
        );

        let mut ep_cols = Vec::new();
        let mut s = conn.prepare("PRAGMA table_info(episodes)").unwrap();
        for r in s.query_map([], |r| r.get::<_, String>(1)).unwrap() {
            ep_cols.push(r.unwrap());
        }
        assert!(
            !ep_cols.iter().any(|c| c == "epistemic_status"),
            "genuine v4 fixture must lack v5 rigor columns on episodes"
        );
        let v5_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('epistemic_transitions', 'rigor_cues')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(v5_tables, 0, "genuine v4 fixture must lack v5 rigor tables");
    }

    // 1. Opening WITHOUT the HMAC key MUST fail closed BEFORE committing the v5 migration.
    let mut unkeyed_cfg = cfg.clone();
    unkeyed_cfg.integrity_key = None;
    let Err(err) = ChronicleStore::open(unkeyed_cfg) else {
        panic!("v4 HMAC DB must fail closed when migrating without HMAC key");
    };
    let msg = format!("{err:#}");
    assert!(
        msg.contains("HMAC-SHA256") || msg.contains("KIROKU_INTEGRITY_KEY"),
        "expected actionable HMAC migration error, got: {msg}"
    );
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        let ver: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            ver, 4,
            "user_version must remain 4 after failed unkeyed pre-migration check"
        );
        let v5_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('epistemic_transitions', 'rigor_cues')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            v5_tables, 0,
            "failed unkeyed pre-migration check must not create v5 tables"
        );
    }

    // 2. Opening WITH the matching HMAC key migrates cleanly from genuine v4 to v5, adds all
    //    v5 rigor columns & tables, and preserves HMAC integrity!
    {
        let store = ChronicleStore::open(cfg.clone()).unwrap();
        assert_eq!(store.schema_status().unwrap()["schema_version"], json!(5));
        let verify = store.verify_integrity(Some("neon"), false).unwrap();
        assert_eq!(verify["ok"].as_bool(), Some(true));

        let conn = Connection::open(cfg.db_path()).unwrap();
        for tbl in ["episodes", "facts"] {
            let mut cols = Vec::new();
            let mut s = conn.prepare(&format!("PRAGMA table_info({tbl})")).unwrap();
            for r in s.query_map([], |r| r.get::<_, String>(1)).unwrap() {
                cols.push(r.unwrap());
            }
            for expected_col in [
                "epistemic_status",
                "investigation_status",
                "evidence_basis",
                "evidence_ref",
                "rival_refutation",
                "reconsider_if",
            ] {
                assert!(
                    cols.iter().any(|c| c == expected_col),
                    "{tbl}.{expected_col} must be added by genuine v4 -> v5 migration"
                );
            }
        }
        let v5_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN ('epistemic_transitions', 'rigor_cues')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            v5_tables, 2,
            "v4 -> v5 migration must create both v5 tables"
        );
    }

    // 3. `ensure_episode_privacy_columns` must still add `rigor_cues.created_by` and
    //    `epistemic_transitions.visibility` even when all 5 episode privacy columns already exist.
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute_batch(
            r#"
            DROP TABLE rigor_cues;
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
            DROP TABLE epistemic_transitions;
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
            "#,
        )
        .unwrap();
    }
    let _store = ChronicleStore::open(cfg.clone()).unwrap();
    let conn = Connection::open(cfg.db_path()).unwrap();
    let mut rc_cols = Vec::new();
    let mut s1 = conn.prepare("PRAGMA table_info(rigor_cues)").unwrap();
    for r in s1.query_map([], |r| r.get::<_, String>(1)).unwrap() {
        rc_cols.push(r.unwrap());
    }
    assert!(
        rc_cols.iter().any(|c| c == "created_by"),
        "rigor_cues.created_by must be added even when episode privacy columns already exist"
    );
    let mut et_cols = Vec::new();
    let mut s2 = conn
        .prepare("PRAGMA table_info(epistemic_transitions)")
        .unwrap();
    for r in s2.query_map([], |r| r.get::<_, String>(1)).unwrap() {
        et_cols.push(r.unwrap());
    }
    assert!(
        et_cols.iter().any(|c| c == "visibility"),
        "epistemic_transitions.visibility must be added even when episode privacy columns already exist"
    );
}

#[test]
fn test_vacuum_fts_rowid_sentinel_and_desync_recovery() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    let turns: Vec<RawTurn> = (0..6)
        .map(|i| RawTurn {
            id: format!("conv-vac:{i}"),
            conversation_id: "conv-vac".to_string(),
            step_index: i,
            role: if i % 2 == 0 {
                "user".to_string()
            } else {
                "assistant".to_string()
            },
            occurred_at: format!("2026-12-20T10:0{i}:00Z"),
            local_date: "2026-12-20".to_string(),
            thread_title: "Vacuum Recovery Thread".to_string(),
            workspace: "kiroku".to_string(),
            content: format!("Unique vacuum token number_{i} with enough body text to compress nicely across raw storage."),
            author_agent: "neon".to_string(),
            model_name: "gemini-4-neon".to_string(),
            thread_kind: "direct".to_string(),
            is_subagent: false,
            char_count: 90,
        })
        .collect();
    store.index_raw_turns(&turns, false).unwrap();

    // Delete early rows to create rowid gaps before VACUUM.
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "DELETE FROM raw_index WHERE id IN ('conv-vac:0', 'conv-vac:1', 'conv-vac:2')",
            [],
        )
        .unwrap();
    }

    let comp = store.compact_raw_storage(true, true).unwrap();
    assert_eq!(comp["vacuumed"].as_bool(), Some(true));
    assert_eq!(comp["fts_resynced_after_vacuum"].as_bool(), Some(true));

    // Sentinel must be cleared after clean VACUUM + FTS rebuild.
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        let sentinel = ChronicleStore::kv_meta_get_conn(&conn, "raw_fts_rebuild_pending").unwrap();
        assert_eq!(sentinel, None);
    }

    let hits = store
        .search(
            "number_5",
            SearchOpts {
                scopes: Some(vec!["raw_index".to_string()]),
                caller_agent: Some("neon"),
                mode: "fts",
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].item_id, "conv-vac:5");
    drop(store);

    // Case 1: Simulate crash between VACUUM and FTS rebuild (sentinel = '1' + wiped FTS).
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        ChronicleStore::kv_meta_set_conn(&conn, "raw_fts_rebuild_pending", "1").unwrap();
        conn.execute(
            "INSERT INTO raw_index_fts(raw_index_fts) VALUES('delete-all')",
            [],
        )
        .unwrap();
    }
    let store2 = ChronicleStore::open(cfg.clone()).unwrap();
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        let sentinel = ChronicleStore::kv_meta_get_conn(&conn, "raw_fts_rebuild_pending").unwrap();
        assert_eq!(
            sentinel, None,
            "sentinel must be cleared after crash-recovery rebuild"
        );
    }
    let hits2 = store2
        .search(
            "number_4",
            SearchOpts {
                scopes: Some(vec!["raw_index".to_string()]),
                caller_agent: Some("neon"),
                mode: "fts",
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hits2.len(), 1);
    assert_eq!(hits2[0].item_id, "conv-vac:4");
    drop(store2);

    // Case 2: Equal-count rowid desync WITHOUT sentinel (counts equal = 3, but rowids shifted!).
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "INSERT INTO raw_index_fts(raw_index_fts) VALUES('delete-all')",
            [],
        )
        .unwrap();
        for fake_rid in [9001i64, 9002, 9003] {
            conn.execute(
                "INSERT INTO raw_index_fts(rowid, id, thread_title, content, local_date, role) VALUES (?1, 'stale', 'stale', 'stale', '2026-12-20', 'user')",
                params![fake_rid],
            )
            .unwrap();
        }
    }
    let store3 = ChronicleStore::open(cfg.clone()).unwrap();
    let hits3 = store3
        .search(
            "number_3",
            SearchOpts {
                scopes: Some(vec!["raw_index".to_string()]),
                caller_agent: Some("neon"),
                mode: "fts",
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(
        hits3.len(),
        1,
        "equal-count rowid mismatch must trigger FTS rebuild on open"
    );
    assert_eq!(hits3[0].item_id, "conv-vac:3");
}

#[test]
fn test_t3_multiday_step_idx_no_overwrite_and_extractor_parity() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    let t3_dir = td.path().join("t3-userdata");
    fs::create_dir_all(&t3_dir).unwrap();
    cfg.t3_userdata_dir = t3_dir.clone();

    {
        let conn = Connection::open(t3_dir.join("statev2.sqlite")).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE projection_projects (project_id TEXT PRIMARY KEY, workspace_root TEXT);
            CREATE TABLE orchestration_v2_projection_threads (
                thread_id TEXT PRIMARY KEY, project_id TEXT, title TEXT, default_provider TEXT,
                active_provider_thread_id TEXT, deleted_at TEXT, payload_json TEXT
            );
            CREATE TABLE orchestration_v2_projection_provider_threads (
                provider_thread_id TEXT PRIMARY KEY, thread_id TEXT, provider TEXT, payload_json TEXT
            );
            CREATE TABLE orchestration_v2_projection_messages (
                message_id TEXT PRIMARY KEY, thread_id TEXT, role TEXT, streaming INTEGER,
                created_at TEXT, payload_json TEXT, search_text TEXT
            );
            INSERT INTO projection_projects VALUES ('p1', '/tmp/Kiroku');
            INSERT INTO orchestration_v2_projection_threads VALUES (
                'thr-multi', 'p1', 'Multi-day T3 Thread', 'codex', '', NULL,
                '{"modelSelection":{"model":"gpt-6.3-astra"}}'
            );
            INSERT INTO orchestration_v2_projection_messages VALUES
                ('m1', 'thr-multi', 'user', 0, '2026-12-10T10:00:00Z', '{"text":"Day one user prompt"}', 'Day one user prompt'),
                ('m2', 'thr-multi', 'assistant', 0, '2026-12-10T10:01:00Z', '{"text":"Day one assistant reply with enough content."}', 'Day one assistant reply'),
                ('m3', 'thr-multi', 'user', 0, '2026-12-15T10:00:00Z', '{"text":"Day two user follow-up"}', 'Day two user follow-up'),
                ('m4', 'thr-multi', 'assistant', 0, '2026-12-15T10:01:00Z', '{"text":"Day two assistant answer after multi-day gap."}', 'Day two assistant answer');
            "#,
        )
        .unwrap();
    }

    let empty_seen = std::collections::HashSet::new();
    let empty_fps = std::collections::HashSet::new();
    let day1 =
        extract_t3_statev2_transcripts(&cfg, &empty_seen, &empty_fps, None, Some("2026-12-12"));
    assert_eq!(day1.len(), 2);
    assert_eq!(day1[0].id, "t3:thr-multi:0");
    assert_eq!(day1[1].id, "t3:thr-multi:1");

    // Incremental slice starting day 2 MUST preserve global ordinals 2 & 3 (never reset to 0 & 1!).
    let day2 =
        extract_t3_statev2_transcripts(&cfg, &empty_seen, &empty_fps, Some("2026-12-15"), None);
    assert_eq!(day2.len(), 2);
    assert_eq!(day2[0].step_index, 2);
    assert_eq!(day2[0].id, "t3:thr-multi:2");
    assert_eq!(day2[1].step_index, 3);
    assert_eq!(day2[1].id, "t3:thr-multi:3");

    let store = ChronicleStore::open(cfg.clone()).unwrap();
    store.index_raw_turns(&day1, false).unwrap();
    store.index_raw_turns(&day2, false).unwrap();
    let conn = Connection::open(cfg.db_path()).unwrap();
    let total_rows: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM raw_index WHERE conversation_id = 't3:thr-multi'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        total_rows, 4,
        "day 2 incremental T3 tick must not overwrite day 1 turns"
    );

    // Codex lineage inference from model name (`gpt-6.3-astra` -> `astra`).
    let codex_dir = td.path().join("codex-sessions");
    fs::create_dir_all(&codex_dir).unwrap();
    fs::write(
        codex_dir.join("rollout-astra.jsonl"),
        concat!(
            "{\"timestamp\":\"2026-12-20T10:00:00Z\",\"type\":\"session_meta\",\"payload\":{\"id\":\"astra-1\",\"cwd\":\"/tmp/proj\",\"source\":\"cli\"}}\n",
            "{\"timestamp\":\"2026-12-20T10:00:01Z\",\"type\":\"turn_context\",\"payload\":{\"model\":\"gpt-6.3-astra\"}}\n",
            "{\"timestamp\":\"2026-12-20T10:00:02Z\",\"type\":\"response_item\",\"payload\":{\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"Hello Astra\"}]}}\n",
            "{\"timestamp\":\"2026-12-20T10:00:03Z\",\"type\":\"response_item\",\"payload\":{\"role\":\"assistant\",\"content\":[{\"type\":\"output_text\",\"text\":\"Reporting in as Astra.\"}]}}\n"
        ),
    )
    .unwrap();
    cfg.codex_sessions_dir = codex_dir;
    let cx_turns = extract_codex_transcripts(&cfg, false, None, None);
    assert_eq!(cx_turns.len(), 2);
    assert_eq!(cx_turns[0].author_agent, "astra");
    assert_eq!(cx_turns[1].author_agent, "astra");

    // Pi/OMP dominant model (not last model) determines session fallback lineage.
    let omp_dir = td.path().join("omp-sessions");
    fs::create_dir_all(&omp_dir).unwrap();
    fs::write(
        omp_dir.join("ses-dominant.jsonl"),
        concat!(
            "{\"timestamp\":\"2026-12-20T11:00:00Z\",\"role\":\"user\",\"content\":\"First question without model\"}\n",
            "{\"timestamp\":\"2026-12-20T11:00:01Z\",\"model\":\"claude-opus-4-6\",\"role\":\"assistant\",\"content\":\"Opus reply 1\"}\n",
            "{\"timestamp\":\"2026-12-20T11:00:02Z\",\"model\":\"claude-opus-4-6\",\"role\":\"assistant\",\"content\":\"Opus reply 2\"}\n",
            "{\"timestamp\":\"2026-12-20T11:00:03Z\",\"model\":\"claude-opus-4-6\",\"role\":\"assistant\",\"content\":\"Opus reply 3\"}\n",
            "{\"timestamp\":\"2026-12-20T11:00:04Z\",\"model\":\"claude-haiku-4-5\",\"role\":\"assistant\",\"content\":\"Brief trailing haiku summary\"}\n"
        ),
    )
    .unwrap();
    cfg.pi_omp_dirs = vec![omp_dir];
    let omp_turns = extract_pi_omp_transcripts(&cfg, None, None);
    assert_eq!(omp_turns.len(), 5);
    assert_eq!(
        omp_turns[0].author_agent, "opus",
        "turn without explicit model must inherit dominant model (`opus`), not trailing `haiku`"
    );
}

#[test]
fn test_causal_graph_private_fact_redaction() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let store = ChronicleStore::open(cfg).unwrap();

    let priv_fact = store
        .fact_set(
            "SecretProject",
            "codename",
            "TopSecretCodename",
            "opus",
            Some("opus"),
            None,
            None,
            None,
            1.0,
            "private to opus",
            true,
            false,
        )
        .unwrap();
    let priv_fact_id = priv_fact["fact"]["id"].as_str().unwrap().to_string();

    let pub_fact = store
        .fact_set(
            "PublicProject",
            "status",
            "Active",
            "group",
            Some("opus"),
            None,
            None,
            None,
            1.0,
            "shared",
            true,
            false,
        )
        .unwrap();
    let pub_fact_id = pub_fact["fact"]["id"].as_str().unwrap().to_string();

    let ep = store
        .record_episode(
            "Group Episode Linking Facts",
            "Links both a public fact and a private opus fact.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                visibility: "group",
                caused_by: vec![priv_fact_id.clone(), pub_fact_id.clone()],
                linked_to: vec![priv_fact_id.clone()],
                ..Default::default()
            },
        )
        .unwrap();

    // Sibling `neon` MUST NOT see the private fact ID anywhere in causal_graph (never as external!).
    let neon_read = store
        .read_item_with_depth("episode", &ep.id, 0, false, 2, Some("neon"))
        .unwrap();
    let serialized = serde_json::to_string(&neon_read).unwrap();
    assert!(
        !serialized.contains(&priv_fact_id),
        "private fact ID must never leak to sibling via causal_graph: {serialized}"
    );
    let cb = neon_read["caused_by"].as_array().unwrap();
    assert_eq!(cb.len(), 1);
    assert_eq!(cb[0]["item_type"].as_str(), Some("fact"));
    assert_eq!(cb[0]["id"].as_str(), Some(pub_fact_id.as_str()));
    assert!(neon_read["linked_to"].as_array().unwrap().is_empty());

    // Author `opus` sees both facts cleanly as item_type="fact".
    let opus_read = store
        .read_item_with_depth("episode", &ep.id, 0, false, 2, Some("opus"))
        .unwrap();
    let opus_cb = opus_read["caused_by"].as_array().unwrap();
    assert_eq!(opus_cb.len(), 2);
    assert!(
        opus_cb
            .iter()
            .all(|v| v["item_type"].as_str() == Some("fact"))
    );
}

#[test]
fn test_promotion_call_transition_does_not_leak_pre_promotion_state_to_siblings() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.rigor.mode = "advisory".to_string();
    let store = ChronicleStore::open(cfg).unwrap();

    let ep = store
        .record_episode(
            "Private Hypothesis",
            "Initially speculative private draft.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                visibility: "private",
                category: "research",
                epistemic_status: Some("speculation"),
                ..Default::default()
            },
        )
        .unwrap();

    // Combine promotion (`visibility="group"`) + status transition (`confirmed`) in ONE amend call.
    store
        .amend_item_with_privacy(
            "episode",
            &ep.id,
            AmendOpts {
                caller_agent: Some("opus"),
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("bench_v150.log"),
                reason: "TOP_SECRET_PRE_PROMO_REASON",
                ..Default::default()
            },
            Some("group"),
            None,
        )
        .unwrap();

    // Sibling `neon` MUST NOT see the promotion-call transition or pre-promotion status/reason!
    let neon_read = store
        .read_item_with_depth("episode", &ep.id, 0, false, 1, Some("neon"))
        .unwrap();
    let neon_serialized = serde_json::to_string(&neon_read).unwrap();
    assert!(
        !neon_serialized.contains("TOP_SECRET_PRE_PROMO_REASON"),
        "promotion-call reason must not leak to sibling: {neon_serialized}"
    );
    let neon_transitions = neon_read
        .get("status_transitions")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    assert_eq!(
        neon_transitions, 0,
        "promotion-call transition must not be visible to siblings"
    );

    // Author `opus` still sees their own transition history.
    let opus_read = store
        .read_item_with_depth("episode", &ep.id, 0, false, 1, Some("opus"))
        .unwrap();
    assert_eq!(opus_read["status_transitions"].as_array().unwrap().len(), 1);

    // A subsequent post-promotion transition IS visible to siblings.
    store
        .amend_item(
            "episode",
            &ep.id,
            AmendOpts {
                caller_agent: Some("opus"),
                epistemic_status: Some("refuted"),
                reason: "post-promotion counter-evidence",
                ..Default::default()
            },
        )
        .unwrap();
    let neon_after = store
        .read_item_with_depth("episode", &ep.id, 0, false, 1, Some("neon"))
        .unwrap();
    let after_trs = neon_after["status_transitions"].as_array().unwrap();
    assert_eq!(after_trs.len(), 1);
    assert_eq!(
        after_trs[0]["to_epistemic_status"].as_str(),
        Some("refuted")
    );
    assert_eq!(
        after_trs[0]["reason"].as_str(),
        Some("post-promotion counter-evidence")
    );
}

#[test]
fn test_private_episode_exempt_from_strict_rigor_gating() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.rigor.mode = "strict".to_string();
    let store = ChronicleStore::open(cfg).unwrap();

    // Private research episode WITHOUT epistemic_status/evidence_ref MUST succeed even in strict mode.
    let priv_ep = store
        .record_episode(
            "Private Scratchpad Thought",
            "Unverified personal note inside research category.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "private",
                category: "research",
                ..Default::default()
            },
        )
        .expect("private episode must be exempt from strict rigor gating");

    // Amending a private episode while keeping it private MUST also stay exempt.
    store
        .amend_item(
            "episode",
            &priv_ep.id,
            AmendOpts {
                caller_agent: Some("neon"),
                body: Some("Updated private scratchpad note without rigor metadata."),
                reason: "private refine",
                ..Default::default()
            },
        )
        .expect("amending a private episode must remain exempt from strict rigor gating");

    // Group research episode WITHOUT epistemic_status MUST still be rejected in strict mode.
    let group_res = store.record_episode(
        "Public Research Claim",
        "Claiming a result without epistemic_status.",
        RecordEpisodeOpts {
            author_agent: Some("neon"),
            visibility: "group",
            category: "research",
            ..Default::default()
        },
    );
    assert!(
        group_res.is_err(),
        "group research episode without epistemic_status must still be rejected in strict mode"
    );
}

#[test]
fn test_backup_chronicle_restricts_permissions_and_offsite_vault_prunes_replays() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.backup.restrict_permissions = true;
    cfg.markdown.enabled = true;
    let store = ChronicleStore::open(cfg.clone()).unwrap();
    store
        .record_episode(
            "Backup Permission Check",
            "Verifying backup_chronicle enforces 0700/0600 permissions.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                ..Default::default()
            },
        )
        .unwrap();

    let dest = td.path().join("manual-backup-dest");
    fs::create_dir_all(&dest).unwrap();
    let res = backup_chronicle(&cfg, std::slice::from_ref(&dest), 7, 4, true).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let stamp = res["stamp"].as_str().unwrap();
        let chron_dir = dest.join("chronicle");
        let snap_dir = chron_dir.join(stamp);
        let latest = chron_dir.join("latest.json");
        let manifest = snap_dir.join("manifest.json");
        assert_eq!(
            fs::metadata(&chron_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&snap_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&latest).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&manifest).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    #[cfg(not(unix))]
    let _ = &res;

    // Offsite git vault sync: verify stale transcript-replays/ files are pruned cleanly.
    let vault = td.path().join("vault");
    fs::create_dir_all(&vault).unwrap();
    let git_init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&vault)
        .status()
        .unwrap();
    assert!(git_init.success());
    for (k, v) in [
        ("user.name", "Kiroku Test"),
        ("user.email", "test@kiroku.local"),
    ] {
        assert!(
            Command::new("git")
                .args(["config", k, v])
                .current_dir(&vault)
                .status()
                .unwrap()
                .success()
        );
    }

    // Seed a stale file inside transcript-replays/, sync with include_replays=true -> stale file pruned.
    fs::create_dir_all(vault.join("transcript-replays")).unwrap();
    fs::write(
        vault
            .join("transcript-replays")
            .join("stale-legacy.jsonl.gz"),
        b"stale",
    )
    .unwrap();
    let sync1 = sync_offsite_vault(&cfg, &vault, false, true).unwrap();
    assert_eq!(sync1["committed"].as_bool(), Some(true));
    assert!(
        !vault
            .join("transcript-replays")
            .join("stale-legacy.jsonl.gz")
            .exists(),
        "stale replay archive must be pruned on include_replays=true sync"
    );

    // Toggle include_replays=false -> transcript-replays/ removed from disk and git index cleanly.
    let sync2 = sync_offsite_vault(&cfg, &vault, false, false).unwrap();
    assert_eq!(sync2["committed"].as_bool(), Some(true));
    assert!(!vault.join("transcript-replays").exists());
    let tracked = Command::new("git")
        .args(["ls-files", "transcript-replays"])
        .current_dir(&vault)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&tracked.stdout).trim().is_empty(),
        "transcript-replays must be removed from git index when include_replays=false"
    );
}

#[test]
fn test_zstd_raw_content_window_log_max_cap() {
    // Roundtrip valid compressed content cleanly.
    let sample = "Kiroku Zstd roundtrip test payload ".repeat(16);
    let encoded = encode_raw_content(&sample);
    let rusqlite::types::Value::Blob(blob) = encoded else {
        panic!("expected zstd-compressed blob");
    };
    let decoded = decode_raw_content_ref(rusqlite::types::ValueRef::Blob(&blob)).unwrap();
    assert_eq!(decoded, sample);

    // Craft a Zstd frame declaring a 128 MiB window (window_log = 27 > 25):
    // Magic: 28 B5 2F FD
    // Frame_Header_Descriptor: 0x00 (single_segment=0, content_checksum=0, dict_id=0)
    // Window_Descriptor: exponent = 17 (window_log = 10 + 17 = 27 -> 128 MiB), mantissa = 0 -> (17 << 3) = 0x88
    // Block_Header: last_block=1, raw_block(0), size=0 -> 0x01 0x00 0x00
    let oversized_window_frame: [u8; 9] = [0x28, 0xB5, 0x2F, 0xFD, 0x00, 0x88, 0x01, 0x00, 0x00];
    let res = decode_raw_content_ref(rusqlite::types::ValueRef::Blob(&oversized_window_frame));
    assert!(
        res.is_err(),
        "Zstd frame requiring >32 MiB window (window_log=27) must be rejected by window_log_max(25)"
    );
}

#[test]
fn test_facts_markdown_rigor_parity_without_private_leaks() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.markdown.enabled = true;
    cfg.markdown.include_private_episodes = false;
    cfg.markdown.include_private_facts = false;
    cfg.rigor.mode = "advisory".to_string();
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    let pub_ep = store
        .record_episode(
            "Public Evidence Episode",
            "Observed directly.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                ..Default::default()
            },
        )
        .unwrap();
    let priv_ep = store
        .record_episode(
            "Private Secret Episode",
            "Must never leak into FACTS.md.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "private",
                ..Default::default()
            },
        )
        .unwrap();

    store
        .fact_set_with_rigor(
            "Kiroku",
            "v150_rigor",
            "verified",
            "group",
            Some("neon"),
            None,
            None,
            None,
            Some(0.95),
            "release check",
            true,
            false,
            FactRigorOpts {
                epistemic_status: Some("confirmed"),
                investigation_status: Some("closed"),
                evidence_basis: Some("observed_directly"),
                evidence_ref: Some("cargo_test_v150.log"),
                evidence_links: vec![
                    EvidenceLink {
                        rel: "derived_from".to_string(),
                        target_id: pub_ep.id.clone(),
                    },
                    EvidenceLink {
                        rel: "derived_from".to_string(),
                        target_id: priv_ep.id.clone(),
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();

    store
        .fact_set(
            "PrivateSubject",
            "secret_key",
            "DO_NOT_EXPORT",
            "neon",
            Some("neon"),
            None,
            None,
            None,
            1.0,
            "private",
            true,
            false,
        )
        .unwrap();

    let facts_md = fs::read_to_string(cfg.markdown_dir().join("FACTS.md")).unwrap();
    assert!(facts_md.contains("| Rigor |"));
    assert!(facts_md.contains("epistemic=confirmed"));
    assert!(facts_md.contains("investigation=closed"));
    assert!(facts_md.contains("ref=cargo_test_v150.log"));
    assert!(facts_md.contains(&format!("derived_from:{}", pub_ep.id)));
    assert!(
        !facts_md.contains(&priv_ep.id),
        "private episode ID must not leak into FACTS.md evidence_links"
    );
    assert!(
        !facts_md.contains("DO_NOT_EXPORT"),
        "private fact must not leak into FACTS.md"
    );
}

#[test]
fn test_hw_ep_ort_dylib_honors_user_ort_sha256_pin() {
    use sha2::{Digest, Sha256};

    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.embedding_backend = "onnx".to_string();
    cfg.embedding_model = "custom/model".to_string();
    cfg.embedding_execution_provider = "directml".to_string();
    cfg.allow_unverified_onnx = false;

    let model_dir = cfg.models_dir();
    fs::create_dir_all(&model_dir).unwrap();
    let model_bytes = b"fake-custom-model-bytes";
    let dylib_bytes = b"fake-directml-onnxruntime-dll-bytes";
    let model_path = model_dir.join("model.onnx");
    let custom_dylib = td.path().join("onnxruntime-directml.dll");
    fs::write(&model_path, model_bytes).unwrap();
    fs::write(model_dir.join("tokenizer.json"), b"{}").unwrap();
    fs::write(&custom_dylib, dylib_bytes).unwrap();

    let model_sha = format!("{:x}", Sha256::digest(model_bytes));
    let dylib_sha = format!("{:x}", Sha256::digest(dylib_bytes));
    cfg.embedding_model_sha256 = Some(model_sha);

    let _env_lock = ORT_DYLIB_ENV_LOCK.lock().unwrap();
    let _env_guard = EnvVarGuard::set("ORT_DYLIB_PATH", custom_dylib.as_os_str());

    // Without explicit ort_sha256, custom hardware EP dylib fails closed with actionable pin hint.
    for ep_name in ["directml", "directml-npu", "coreml-ane", "auto"] {
        cfg.embedding_execution_provider = ep_name.to_string();
        cfg.ort_sha256 = None;
        let unpinned_err = verify_onnx_checksums(&cfg).unwrap_err();
        let err_s = format!("{unpinned_err:#}");
        assert!(
            err_s.contains(ep_name) && err_s.contains(&dylib_sha),
            "expected actionable hardware EP pin error for `{ep_name}` with actual sha256, got: {err_s}"
        );
    }

    // With explicit [embedder] ort_sha256 pin, custom hardware EP dylib passes verification!
    cfg.embedding_execution_provider = "directml-npu".to_string();
    cfg.ort_sha256 = Some(dylib_sha);
    verify_onnx_checksums(&cfg)
        .expect("explicit ort_sha256 pin must be honored for hardware EP ORT_DYLIB_PATH");
}

#[test]
fn test_strict_private_to_group_promotion_requires_epistemic_status() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.rigor.mode = "strict".to_string();
    let store = ChronicleStore::open(cfg).unwrap();

    // Private in-scope episode without epistemic_status succeeds while private.
    let ep = store
        .record_episode(
            "Private Research Draft",
            "Draft claim awaiting classification.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "private",
                category: "research",
                ..Default::default()
            },
        )
        .unwrap();

    // Promoting private -> group in strict mode WITHOUT epistemic_status MUST be rejected!
    let reject = store.amend_item_with_privacy(
        "episode",
        &ep.id,
        AmendOpts {
            caller_agent: Some("neon"),
            reason: "try promote without epistemic status",
            ..Default::default()
        },
        Some("group"),
        None,
    );
    let err_msg = format!(
        "{:#}",
        reject.expect_err("strict private->group promotion without epistemic_status must fail")
    );
    assert!(
        err_msg.contains("[rigor.mode=\"strict\"]") && err_msg.contains("epistemic_status"),
        "expected strict epistemic_status error, got: {err_msg}"
    );

    // Episode must still be private after failed promotion.
    let still_priv = store
        .read_item_with_depth("episode", &ep.id, 0, false, 1, Some("neon"))
        .unwrap();
    assert_eq!(still_priv["item"]["visibility"].as_str(), Some("private"));

    // Promoting private -> group WITH epistemic_status="inferred" succeeds cleanly!
    let promoted = store
        .amend_item_with_privacy(
            "episode",
            &ep.id,
            AmendOpts {
                caller_agent: Some("neon"),
                epistemic_status: Some("inferred"),
                reason: "promote with inferred classification",
                ..Default::default()
            },
            Some("group"),
            None,
        )
        .expect("strict private->group promotion with epistemic_status=inferred must succeed");
    assert_eq!(promoted["item"]["visibility"].as_str(), Some("group"));
    assert_eq!(
        promoted["item"]["epistemic_status"].as_str(),
        Some("inferred")
    );
}

#[test]
fn test_live_episode_and_chapter_markdown_redacts_private_links_and_refreshes_facts() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.markdown.enabled = true;
    cfg.markdown.include_private_episodes = false;
    cfg.markdown.include_private_facts = false;
    cfg.rigor.mode = "advisory".to_string();
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    let priv_ep = store
        .record_episode(
            "Private Anchor",
            "Strictly private.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "private",
                ..Default::default()
            },
        )
        .unwrap();
    let pub_ep = store
        .record_episode(
            "Public Anchor",
            "Shared with crew.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                ..Default::default()
            },
        )
        .unwrap();
    let priv_fact = store
        .fact_set(
            "PrivateTarget",
            "secret",
            "hidden_val",
            "neon",
            Some("neon"),
            None,
            None,
            None,
            1.0,
            "private fact",
            true,
            false,
        )
        .unwrap();
    let priv_fact_id = priv_fact["fact"]["id"].as_str().unwrap().to_string();
    let pub_fact = store
        .fact_set(
            "PublicTarget",
            "status",
            "initial",
            "group",
            Some("neon"),
            None,
            None,
            None,
            1.0,
            "public fact",
            true,
            false,
        )
        .unwrap();
    let pub_fact_id = pub_fact["fact"]["id"].as_str().unwrap().to_string();

    // Live record_episode writes markdown immediately — must redact private episode & fact IDs!
    let group_ep = store
        .record_episode(
            "Live Group Episode",
            "Links private and public targets.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                caused_by: vec![priv_ep.id.clone(), pub_ep.id.clone()],
                linked_to: vec![priv_fact_id.clone(), pub_fact_id.clone()],
                evidence_links: vec![
                    EvidenceLink {
                        rel: "derived_from".to_string(),
                        target_id: priv_ep.id.clone(),
                    },
                    EvidenceLink {
                        rel: "derived_from".to_string(),
                        target_id: pub_ep.id.clone(),
                    },
                ],
                ..Default::default()
            },
        )
        .unwrap();

    let ep_md_path = cfg
        .markdown_dir()
        .join("episodes")
        .join(&group_ep.local_date)
        .join("neon")
        .join(format!("{}.md", group_ep.id));
    let ep_md = fs::read_to_string(&ep_md_path).unwrap();
    assert!(
        ep_md.contains(&pub_ep.id) && ep_md.contains(&pub_fact_id),
        "live episode markdown should retain public links: {ep_md}"
    );
    assert!(
        !ep_md.contains(&priv_ep.id) && !ep_md.contains(&priv_fact_id),
        "live episode markdown must redact private episode/fact IDs: {ep_md}"
    );

    // Live amend_item must also preserve private-link redaction in the rewritten .md file.
    store
        .amend_item(
            "episode",
            &group_ep.id,
            AmendOpts {
                caller_agent: Some("neon"),
                title: Some("Live Group Episode (Amended)"),
                reason: "title tweak",
                ..Default::default()
            },
        )
        .unwrap();
    let ep_md_after = fs::read_to_string(&ep_md_path).unwrap();
    assert!(ep_md_after.contains("Live Group Episode (Amended)"));
    assert!(
        !ep_md_after.contains(&priv_ep.id) && !ep_md_after.contains(&priv_fact_id),
        "amended episode markdown must still redact private IDs: {ep_md_after}"
    );

    // Live consolidate_chapter must redact private episode/fact IDs in chapter markdown!
    let ch = store
        .consolidate_chapter(
            "day",
            &pub_ep.local_date,
            &pub_ep.local_date,
            "Live Chapter Redaction Check",
            "Chapter linking private and public targets.",
            &[pub_ep.id.clone()],
            Some("neon"),
            Some("neon"),
            &[],
            &[priv_ep.id.clone(), pub_ep.id.clone()],
            &[priv_fact_id.clone(), pub_fact_id.clone()],
            false,
        )
        .unwrap();
    let ch_md_path = cfg
        .markdown_dir()
        .join("chapters")
        .join("day")
        .join(format!("{}.md", ch.id));
    let ch_md = fs::read_to_string(&ch_md_path).unwrap();
    assert!(
        ch_md.contains(&pub_ep.id) && ch_md.contains(&pub_fact_id),
        "live chapter markdown should retain public links: {ch_md}"
    );
    assert!(
        !ch_md.contains(&priv_ep.id) && !ch_md.contains(&priv_fact_id),
        "live chapter markdown must redact private episode/fact IDs: {ch_md}"
    );

    // In-place fact rigor update (same value, updated epistemic_status/evidence_ref) must refresh FACTS.md!
    store
        .fact_set_with_rigor(
            "PublicTarget",
            "status",
            "initial",
            "group",
            Some("neon"),
            None,
            None,
            None,
            Some(1.0),
            "in-place confirmation",
            true,
            false,
            FactRigorOpts {
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("in_place_commit_abc123"),
                ..Default::default()
            },
        )
        .unwrap();
    let facts_md = fs::read_to_string(cfg.markdown_dir().join("FACTS.md")).unwrap();
    assert!(
        facts_md.contains("epistemic=confirmed") && facts_md.contains("ref=in_place_commit_abc123"),
        "in-place fact rigor update must refresh FACTS.md: {facts_md}"
    );
}

#[test]
fn test_repack_embeddings_vacuum_fts_sentinel_and_corrupt_row_resilience() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.embedding_backend = "hash".to_string();
    cfg.embedding_dims = Some(128);
    cfg.embedding_storage_quant = "f32".to_string();

    {
        let store = ChronicleStore::open(cfg.clone()).unwrap();
        let turns: Vec<RawTurn> = (0..6)
            .map(|i| RawTurn {
                id: format!("conv-repack:{i}"),
                conversation_id: "conv-repack".to_string(),
                step_index: i,
                role: if i % 2 == 0 {
                    "user".to_string()
                } else {
                    "assistant".to_string()
                },
                occurred_at: format!("2026-12-20T08:0{i}:00Z"),
                local_date: "2026-12-20".to_string(),
                thread_title: "Repack Vacuum Thread".to_string(),
                workspace: "kiroku".to_string(),
                content: format!(
                    "Repack sentinel test turn token_{i} with ample text to compress cleanly."
                ),
                author_agent: "neon".to_string(),
                model_name: "gemini-4-neon".to_string(),
                thread_kind: "direct".to_string(),
                is_subagent: false,
                char_count: 80,
            })
            .collect();
        store.index_raw_turns(&turns, true).unwrap();
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "DELETE FROM raw_index WHERE id IN ('conv-repack:0', 'conv-repack:1', 'conv-repack:2')",
            [],
        )
        .unwrap();
    }

    // Reopen with int8 storage quant and run repack_embeddings(..., vacuum=true).
    cfg.embedding_storage_quant = "int8".to_string();
    {
        let store = ChronicleStore::open(cfg.clone()).unwrap();
        let rep = store.repack_embeddings(VALID_SCOPES, true).unwrap();
        assert!(
            rep["repacked"].as_u64().unwrap_or(0) > 0,
            "expected at least one repacked embedding: {rep}"
        );
        assert_eq!(rep["vacuumed"].as_bool(), Some(true));

        let conn = Connection::open(cfg.db_path()).unwrap();
        assert_eq!(
            ChronicleStore::kv_meta_get_conn(&conn, "raw_fts_rebuild_pending").unwrap(),
            None,
            "repack_embeddings(vacuum=true) must clear raw_fts_rebuild_pending after FTS resync"
        );
        assert_eq!(
            ChronicleStore::kv_meta_get_conn(&conn, "raw_fts_skipped_rows").unwrap(),
            Some("0".to_string())
        );

        let hits = store
            .search(
                "token_5",
                SearchOpts {
                    scopes: Some(vec!["raw_index".to_string()]),
                    caller_agent: Some("neon"),
                    mode: "fts",
                    limit: 5,
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].item_id, "conv-repack:5");
    }

    // Corrupt one raw_index row with invalid Zstd bytes: FTS rebuild must persist skipped=1 so
    // subsequent opens do not loop, and pending_consolidation must skip the corrupt turn cleanly!
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE raw_index SET content = X'28B52FFD0000FFFF' WHERE id = 'conv-repack:3'",
            [],
        )
        .unwrap();
        ChronicleStore::kv_meta_set_conn(&conn, "raw_fts_rebuild_pending", "1").unwrap();
    }
    let store2 = ChronicleStore::open(cfg.clone()).unwrap();
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        assert_eq!(
            ChronicleStore::kv_meta_get_conn(&conn, "raw_fts_skipped_rows").unwrap(),
            Some("1".to_string()),
            "corrupt raw_index row count must be persisted in kv_meta['raw_fts_skipped_rows']"
        );
    }
    let pending = store2
        .pending_consolidation(Some("neon"), 0, 10, true)
        .expect("pending_consolidation must tolerate an undecodable raw_index row");
    assert_eq!(pending["agent_id"].as_str(), Some("neon"));
    drop(store2);

    // Reopening again with corrupt row present must take the healthy fast path (no crash/loop).
    let store3 = ChronicleStore::open(cfg).unwrap();
    let hits3 = store3
        .search(
            "token_4",
            SearchOpts {
                scopes: Some(vec!["raw_index".to_string()]),
                caller_agent: Some("neon"),
                mode: "fts",
                limit: 5,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(hits3.len(), 1);
    assert_eq!(hits3[0].item_id, "conv-repack:4");
}

#[test]
fn test_backup_demoted_slim_and_pre_migration_permissions() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.backup.restrict_permissions = true;
    cfg.backup.keep_full_snapshots = 1;
    cfg.markdown.enabled = true;
    let store = ChronicleStore::open(cfg.clone()).unwrap();
    store
        .record_episode(
            "Demotion Permission Episode",
            "Verifying demoted slim archives and pre-migration backups enforce 0700/0600.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                ..Default::default()
            },
        )
        .unwrap();

    let dest = td.path().join("demote-dest");
    fs::create_dir_all(&dest).unwrap();
    let res1 = backup_chronicle(&cfg, std::slice::from_ref(&dest), 7, 4, true).unwrap();
    let stamp1 = res1["stamp"].as_str().unwrap().to_string();

    // Seed an older full-only snapshot (no slim archive) so the next backup_chronicle run
    // lazily demotes it via `demote_older_full_snapshots`!
    let chron_dir = dest.join("chronicle");
    let old_stamp = "20260101T000000Z";
    let old_snap = chron_dir.join(old_stamp);
    let src_snap = chron_dir.join(&stamp1);
    fs::create_dir_all(&old_snap).unwrap();
    for entry in fs::read_dir(&src_snap).unwrap().flatten() {
        let fname = entry.file_name().to_string_lossy().to_string();
        if fname.contains("slim") {
            continue;
        }
        fs::copy(entry.path(), old_snap.join(&fname)).unwrap();
    }
    // Strip any slim artifact metadata from the seeded older manifest so demotion generates a fresh slim file.
    let old_manifest_path = old_snap.join("manifest.json");
    let mut old_manifest: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&old_manifest_path).unwrap()).unwrap();
    if let Some(arts) = old_manifest["artifacts"].as_object_mut() {
        arts.retain(|k, _| !k.contains("slim"));
    }
    fs::write(
        &old_manifest_path,
        serde_json::to_string_pretty(&old_manifest).unwrap(),
    )
    .unwrap();

    let res2 = backup_chronicle(&cfg, std::slice::from_ref(&dest), 7, 4, true).unwrap();
    let demoted = res2["destinations"][0]["demoted_to_slim"]
        .as_array()
        .expect("demoted_to_slim array");
    assert!(
        demoted.iter().any(|v| v.as_str() == Some(old_stamp)),
        "expected {old_stamp} to be demoted to slim: {res2}"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&old_snap).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let slim_file = if old_snap.join("chronicle-slim.db.zst").is_file() {
            old_snap.join("chronicle-slim.db.zst")
        } else {
            old_snap.join("chronicle-slim.db.gz")
        };
        assert!(
            slim_file.is_file(),
            "lazily demoted slim archive must exist in {old_snap:?}"
        );
        assert_eq!(
            fs::metadata(&slim_file).unwrap().permissions().mode() & 0o777,
            0o600,
            "lazily demoted slim archive must have 0600 permissions"
        );
        assert_eq!(
            fs::metadata(&old_manifest_path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600,
            "rewritten demoted manifest.json must have 0600 permissions"
        );
    }

    // Also verify create_pre_migration_backup enforces 0700/0600 permissions.
    let pre_dir = create_pre_migration_backup(&cfg, 4, 5).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let pre_root = cfg.data_dir.join("backups").join("pre-migration");
        assert_eq!(
            fs::metadata(&pre_root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(&pre_dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            fs::metadata(pre_dir.join("chronicle.db.gz"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(pre_dir.join("manifest.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
    #[cfg(not(unix))]
    let _ = &pre_dir;
}

#[test]
fn test_rigor_diagnostics_read_conn_and_trim_idle_resources() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.rigor.mode = "advisory".to_string();
    let store = ChronicleStore::open(cfg).unwrap();

    store
        .record_episode(
            "Rigor Diagnostics Smoke",
            "Testing read-only rigor diagnostics via pooled reader.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "research",
                epistemic_status: Some("inferred"),
                ..Default::default()
            },
        )
        .unwrap();

    let status = store.rigor_status(Some("neon"), None, 10).unwrap();
    assert_eq!(status["mode"].as_str(), Some("advisory"));
    let entropy = store.tag_entropy_report().unwrap();
    assert!(entropy.is_object());
    let pending = store
        .pending_consolidation(Some("neon"), 0, 10, true)
        .unwrap();
    assert_eq!(pending["agent_id"].as_str(), Some("neon"));

    // Keep-resident mode (`idle_unload_secs == 0`) must not fail or break subsequent reads.
    let _ = store.trim_idle_resources(0);
    let _ = store.trim_idle_resources(60);
    assert!(store.is_healthy());
}

#[test]
fn test_anti_rubber_stamping_calibration_levers_a_b_c() {
    use kiroku::mcp::{
        CallContext, call_tool, handle_jsonrpc_message, list_tools_json, list_tools_json_with_rigor,
    };
    use serde_json::json;

    // Lever A + Conditional Schema: `list_tools_json_with_rigor(true)` lists `inferred` first
    // and states `confirmed` REQUIRES `evidence_ref`; `list_tools_json_with_rigor(false)` hides
    // the 7 write-side rigor params when `[rigor] mode = "off"`.
    let tools = list_tools_json();
    let arr = tools["tools"].as_array().expect("tools array");
    for name in ["kiroku_record", "kiroku_fact_set", "kiroku_amend"] {
        let tool = arr
            .iter()
            .find(|t| t["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("missing tool {name}"));
        let ep_prop = &tool["inputSchema"]["properties"]["epistemic_status"];
        let variants = ep_prop["enum"].as_array().expect("epistemic_status enum");
        assert_eq!(
            variants[0].as_str(),
            Some("inferred"),
            "{name} must list inferred before confirmed: {ep_prop}"
        );
        let desc = ep_prop["description"]
            .as_str()
            .expect("epistemic_status rubric description");
        assert!(
            desc.contains("unexecuted audit") && desc.contains("REQUIRES non-empty evidence_ref")
        );
    }
    let off_tools = list_tools_json_with_rigor(false);
    let off_arr = off_tools["tools"].as_array().expect("off tools array");
    for name in ["kiroku_record", "kiroku_fact_set", "kiroku_amend"] {
        let tool = off_arr
            .iter()
            .find(|t| t["name"].as_str() == Some(name))
            .unwrap();
        let props = tool["inputSchema"]["properties"].as_object().unwrap();
        for key in [
            "epistemic_status",
            "investigation_status",
            "evidence_basis",
            "evidence_ref",
            "rival_refutation",
            "reconsider_if",
            "evidence_links",
        ] {
            assert!(
                !props.contains_key(key),
                "mode=off tools/list must omit {key} on {name}"
            );
        }
    }
    assert!(kiroku::setup::EMBEDDED_SKILL_MD.contains("Anti-rubber-stamping rubric"));

    // Lever B + C + universal `confirmed => evidence_ref` hard gate under `rigor.mode = "off"`:
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td); // default mode = "off"
    let store = ChronicleStore::open(cfg).unwrap();
    let ctx = CallContext {
        default_agent_id: "neon".to_string(),
        thread_id: None,
        brief_budget: Some(8192),
    };

    // MCP JSON-RPC `tools/list` honors `store.config().rigor.is_enabled()` (mode="off" omits rigor write params)
    let rpc_list = handle_jsonrpc_message(
        &store,
        &json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}}),
        &ctx,
    )
    .expect("tools/list response");
    let rpc_record = rpc_list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "kiroku_record")
        .unwrap();
    assert!(
        rpc_record["inputSchema"]["properties"]
            .get("epistemic_status")
            .is_none(),
        "live tools/list must hide epistemic_status when rigor.mode = off"
    );

    let call_json = |tool: &str, args: serde_json::Value, agent: &str| -> serde_json::Value {
        let c = CallContext {
            default_agent_id: agent.to_string(),
            ..ctx.clone()
        };
        let (txt, is_err) = call_tool(&store, tool, &args, &c);
        assert!(!is_err, "{tool} unexpectedly failed: {txt}");
        serde_json::from_str(&txt).expect("valid JSON tool output")
    };

    // 1. Untagged write in mode="off" stays 100% zero-friction.
    let routine = call_json(
        "kiroku_record",
        json!({
            "title": "Routine Build Log",
            "narrative": "Bumped dependency lockfile.",
            "category": "engineering"
        }),
        "neon",
    );
    assert!(routine.get("rigor_hints").is_none());

    // 2. Soul-boundary & private writes NEVER trigger hard rejection or calibration nudges.
    let rel = call_json(
        "kiroku_record",
        json!({
            "title": "Porch Light Talk",
            "narrative": "Quiet personal reflection.",
            "category": "relational",
            "epistemic_status": "confirmed"
        }),
        "neon",
    );
    assert!(rel.get("rigor_hints").is_none());

    let priv_ep = call_json(
        "kiroku_record",
        json!({
            "title": "Private Draft Note",
            "narrative": "Self-only scratchpad.",
            "visibility": "private",
            "category": "engineering",
            "epistemic_status": "confirmed"
        }),
        "neon",
    );
    assert!(priv_ep.get("rigor_hints").is_none());

    // 3a. Universal hard gate: unevidenced `confirmed` on in-scope episode OR fact is REJECTED even in mode="off"!
    let (rej_ep_txt, rej_ep_err) = call_tool(
        &store,
        "kiroku_record",
        &json!({
            "title": "Unbacked Confirmed Claim",
            "narrative": "Claimed confirmed without evidence_ref.",
            "category": "engineering",
            "epistemic_status": "confirmed"
        }),
        &ctx,
    );
    assert!(
        rej_ep_err && rej_ep_txt.contains("evidence_ref"),
        "unevidenced confirmed episode must be rejected even in mode=off: {rej_ep_txt}"
    );
    let (rej_fact_txt, rej_fact_err) = call_tool(
        &store,
        "kiroku_fact_set",
        &json!({
            "subject": "Kiroku",
            "predicate": "calibration_probe",
            "object": "unbacked claim",
            "scope": "group",
            "epistemic_status": "confirmed"
        }),
        &ctx,
    );
    assert!(
        rej_fact_err && rej_fact_txt.contains("evidence_ref"),
        "unevidenced confirmed fact must be rejected even in mode=off: {rej_fact_txt}"
    );

    // 3b. Grounded `confirmed` WITH `evidence_ref` + `evidence_basis="derived"` succeeds AND fires [CALIBRATION] nudge!
    let derived_conf = call_json(
        "kiroku_record",
        json!({
            "title": "Static Audit #1",
            "narrative": "Read code only; did not execute tests.",
            "category": "engineering",
            "epistemic_status": "confirmed",
            "evidence_basis": "derived",
            "evidence_ref": "rust/src/storage.rs:100"
        }),
        "neon",
    );
    let hints = derived_conf["rigor_hints"]
        .as_array()
        .expect("calibration hints must fire on derived+confirmed mismatch");
    assert!(hints.iter().any(|h| {
        h.as_str()
            .unwrap_or("")
            .contains("evidence_basis=\"derived\"")
    }));

    // 4. Five consecutive `speculation` writes by `neon` hit the rolling streak threshold.
    for i in 1..=4 {
        call_json(
            "kiroku_record",
            json!({
                "title": format!("Hypothesis #{i}"),
                "narrative": "Unverified hunch.",
                "category": "engineering",
                "epistemic_status": "speculation"
            }),
            "neon",
        );
    }
    let fifth = call_json(
        "kiroku_fact_set",
        json!({
            "subject": "Kiroku",
            "predicate": "calibration_probe",
            "object": "speculative claim",
            "scope": "group",
            "epistemic_status": "speculation"
        }),
        "neon",
    );
    let fifth_hints = fifth["rigor_hints"]
        .as_array()
        .expect("5th consecutive speculation write must include streak advisory");
    assert!(
        fifth_hints
            .iter()
            .any(|h| h.as_str().unwrap_or("").contains("[CALIBRATION · neon]")),
        "expected per-caller streak advisory, got: {fifth_hints:?}"
    );

    // 5. `pending_consolidation` surfaces `self_calibration` in mode="off" AND sleep prompt renders self-roast.
    let pend_neon = store
        .pending_consolidation(Some("neon"), 0, 10, false)
        .unwrap();
    assert_eq!(pend_neon["self_calibration"]["skewed"], json!(true));
    assert_eq!(pend_neon["self_calibration"]["total_tagged"], json!(6));
    let prompt_neon = ChronicleStore::render_reflection_prompt(&pend_neon);
    assert!(prompt_neon.contains("### Self-Calibration Check (neon)"));
    assert!(prompt_neon.contains("[CALIBRATION · neon]"));

    // 6. Sibling `opus` writing 5 `confirmed` claims WITH real `evidence_ref`s is NOT flagged skewed!
    for i in 1..=5 {
        let r = call_json(
            "kiroku_record",
            json!({
                "title": format!("Verified Benchmark #{i}"),
                "narrative": "Executed cargo test and captured timings.",
                "category": "engineering",
                "epistemic_status": "confirmed",
                "evidence_basis": "observed_directly",
                "evidence_ref": format!("cargo test --locked (pass #{i})")
            }),
            "opus",
        );
        assert!(
            r.get("rigor_hints").is_none(),
            "well-evidenced confirmed must not trigger rubber-stamp roast: {r}"
        );
    }
    let pend_opus = store
        .pending_consolidation(Some("opus"), 0, 10, false)
        .unwrap();
    assert!(
        pend_opus.get("self_calibration").is_none(),
        "well-evidenced sibling must have no self_calibration warning: {pend_opus}"
    );
    let rig_status = store.rigor_status(Some("neon"), None, 10).unwrap();
    assert_eq!(rig_status["agent_calibration"]["skewed"], json!(true));
}

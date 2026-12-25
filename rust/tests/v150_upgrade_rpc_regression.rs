//! Regression tests for Kiroku v1.5.0 Lane 2 P0/P1/P2 fixes:
//! - `setup.rs`: `parse_sha256sums_for_asset`, `kiroku upgrade` arg order / daemon stop / verify
//!   gating / `--from-file` downgrade guard / `--full` extraction / repo pin, `install-mcp --apply`
//!   creating missing `~/.claude.json` & `~/.gemini/config/mcp_config.json`, Windows backslash
//!   escaping, `build_agy_sleep_agent_md` exact params, `write_config_toml_full` accuracy,
//!   Hermes plugin `.harness_sync_state.json` hash recording.
//! - `config.rs`: `resolve_sandbox_root` `..` rejection, `db_path()` 0-byte `chronicle.db` fallback,
//!   `HttpSection.locked_agent_id`.
//! - `chronicle_rpc.rs`: `MAX_RPC_LIMIT = 1000`, `chronicle/get_node` for `kind = "fact"`,
//!   `chronicle/search` corrupt Zstd skip + metadata prefilter fallback, `chronicle/rigor_snapshot`
//!   corrupt `config.toml` error surfacing.
//! - `http_mcp.rs` & `mcp.rs`: loopback missing/empty `Host` fail-closed 403, HTTP `daemon/status`
//!   `daemon_sig` + `embedder_loaded` parity, `[http] locked_agent_id` enforcement.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
#[cfg(unix)]
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{Connection, params};
use serde_json::{Value, json};

use kiroku::chronicle_rpc;
use kiroku::config::{ChronicleConfig, SleepSection};
use kiroku::http_mcp::{dispatch_http_jsonrpc, start_http_mcp_server};
use kiroku::mcp::CallContext;
#[cfg(unix)]
use kiroku::setup::{CANONICAL_UPGRADE_REPO, UpgradeOptions, run_upgrade};
use kiroku::setup::{
    build_agy_sleep_agent_md, parse_sha256sums_for_asset, run_install_hermes_plugin,
    run_install_mcp_full, write_default_config_toml,
};
use kiroku::storage::{ChronicleStore, FactRigorOpts, RecordEpisodeOpts};

static ENV_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn test_parse_sha256sums_spaced_and_space_free_and_conflicts() {
    let h1 = "1".repeat(64);
    let h2 = "2".repeat(64);
    let h3 = "3".repeat(64);
    let sums = format!(
        "{h1}  kiroku-v1.5.0-aarch64-apple-darwin.tar.gz\n\
         {h2} *Kiroku Chronicle_1.5.0_aarch64.dmg\n\
         {h3}  Kiroku Chronicle Setup 1.5.0.exe\n"
    );

    assert_eq!(
        parse_sha256sums_for_asset(&sums, "kiroku-v1.5.0-aarch64-apple-darwin.tar.gz").unwrap(),
        h1
    );
    assert_eq!(
        parse_sha256sums_for_asset(&sums, "Kiroku Chronicle_1.5.0_aarch64.dmg").unwrap(),
        h2
    );
    assert_eq!(
        parse_sha256sums_for_asset(&sums, "Kiroku Chronicle Setup 1.5.0.exe").unwrap(),
        h3
    );

    // Duplicate identical hash is allowed
    let dup_ok = format!("{h1}  same.tar.gz\n{h1} *same.tar.gz\n");
    assert_eq!(
        parse_sha256sums_for_asset(&dup_ok, "same.tar.gz").unwrap(),
        h1
    );

    // Duplicate conflicting hashes fail closed
    let dup_bad = format!("{h1}  Kiroku Chronicle_1.5.0.dmg\n{h2}  Kiroku Chronicle_1.5.0.dmg\n");
    assert!(parse_sha256sums_for_asset(&dup_bad, "Kiroku Chronicle_1.5.0.dmg").is_err());

    // Invalid hex, path traversal, and separators fail closed
    assert!(parse_sha256sums_for_asset("nothex  foo.tar.gz\n", "foo.tar.gz").is_err());
    assert!(
        parse_sha256sums_for_asset(&format!("{h1}  sub/foo.tar.gz\n"), "sub/foo.tar.gz").is_err()
    );
    assert!(
        parse_sha256sums_for_asset(&format!("{h1}  ..\\foo.tar.gz\n"), "..\\foo.tar.gz").is_err()
    );
}

#[test]
fn test_agy_sleep_prompt_exact_params_and_config_toml_template() {
    let md = build_agy_sleep_agent_md("/usr/local/bin/kiroku", &["mcp"], Some("/tmp/k"), "neon");
    // Exact parameter names
    assert!(
        md.contains("kiroku_read(item_type, item_id,"),
        "kiroku_read must document `item_id`, not `id`: {md}"
    );
    assert!(!md.contains("kiroku_read(item_type, id,"));
    assert!(
        md.contains("kiroku_amend(item_type, item_id, reason, agent_id?, title?, body?, pinned?, tags?, visibility?, discreet?, epistemic_status?, investigation_status?, evidence_basis?, evidence_ref?, rival_refutation?, reconsider_if?, evidence_links?, archive?)"),
        "kiroku_amend must document exact v1.5 parameters: {md}"
    );
    assert!(!md.contains("kiroku_amend(item_type, item_id, reason, agent_id?, title?, narrative?"));
    assert!(
        !md.contains("kiroku_timeline(agent_id?, limit?, category?, project?)"),
        "kiroku_timeline must not document non-existent `project?`"
    );
    assert!(md.contains(
        "kiroku_timeline(agent_id?, limit?, category?, epistemic_status?, investigation_status?)"
    ));
    assert!(md.contains("kiroku_search(query, agent_id?, limit?, mode?, scopes?, epistemic_status?, investigation_status?)"));
    assert!(
        md.contains("kiroku_core_update(section, content, scope?, agent_id?, reason?, source_episode_id?, confirm_rewrite?, expected_version?)"),
        "kiroku_core_update must document guarded v1.5 params: {md}"
    );
    assert!(
        md.contains("evidence_links") && md.contains("{rel, target_id}"),
        "agy sleep prompt must document evidence_links {{rel, target_id}} legend: {md}"
    );
    for param in [
        "cue_kind?",
        "item_type?",
        "item_id?",
        "trigger_item_id?",
        "summary?",
        "cue_id?",
        "cue_status?",
    ] {
        assert!(
            md.contains(param),
            "kiroku_pending in agy sleep prompt missing `{param}`: {md}"
        );
    }

    // Config.toml template accuracy
    let td = tempfile::tempdir().unwrap();
    let cfg = ChronicleConfig::for_test(td.path().to_path_buf());
    assert!(write_default_config_toml(&cfg, true).unwrap());
    let raw = fs::read_to_string(cfg.config_toml_path()).unwrap();
    // Must parse cleanly as valid TOML
    toml::from_str::<kiroku::config::FileConfig>(&raw).expect("generated config.toml must parse");
    assert!(raw.contains("# storage_quant = \"auto\""));
    assert!(raw.contains("# idle_unload_secs = 300"));
    assert!(raw.contains("15,000"));
    assert!(!raw.contains("SQLite always stores exact f32"));
    assert!(!raw.contains("50,000"));
    for key in [
        "entropy_min_samples",
        "entropy_min_normalized",
        "entropy_max_dominant_share",
        "# [core]",
        "# [markdown]",
        "# [integrity]",
        "keep_full_snapshots",
        "compression",
        "pre_migration_retention_days",
        "vault_keep_commits",
        "include_markdown",
        "restrict_permissions",
        "0.38 embeddinggemma, 0.30 bge-m3/others",
        "# profile =",
        "# single_pass =",
    ] {
        assert!(raw.contains(key), "generated config.toml missing `{key}`");
    }
}

#[test]
fn test_config_resolve_sandbox_root_rejects_parent_dir_and_db_path_zero_byte_fallback() {
    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().to_path_buf();
    let default_sb = data_dir.join(".sleep_sandbox");

    for bad in [
        "../escape",
        "sub/../../escape",
        "/tmp/a/../b",
        "~/../escape",
    ] {
        let sec = SleepSection {
            sandbox_dir: Some(bad.to_string()),
            ..SleepSection::default()
        };
        assert_eq!(
            sec.resolve_sandbox_root(&data_dir),
            default_sb,
            "sandbox_dir={bad:?} containing '..' must fall back to <data_dir>/.sleep_sandbox"
        );
    }

    // 0-byte chronicle.db must not shadow non-empty kiroku.db
    let legacy = data_dir.join("chronicle.db");
    let modern = data_dir.join("kiroku.db");
    fs::write(&legacy, b"").unwrap();
    fs::write(&modern, b"SQLite format 3\0").unwrap();
    let cfg = ChronicleConfig::for_test(data_dir.clone());
    assert_eq!(cfg.db_path(), modern);

    // Non-empty chronicle.db still wins for backwards compatibility
    fs::write(&legacy, b"SQLite format 3\0").unwrap();
    assert_eq!(cfg.db_path(), legacy);
}

#[test]
fn test_install_mcp_apply_creates_missing_claude_and_gemini_configs_and_hermes_sync_state() {
    let _env_guard = ENV_LOCK.lock().unwrap();
    let td = tempfile::tempdir().unwrap();
    let fake_home = td.path().join("home");
    let data_dir = td.path().join("data");
    fs::create_dir_all(&fake_home).unwrap();
    fs::create_dir_all(&data_dir).unwrap();

    let prev_home = std::env::var_os("HOME");
    struct RestoreHome(Option<std::ffi::OsString>);
    impl Drop for RestoreHome {
        fn drop(&mut self) {
            unsafe {
                match self.0.take() {
                    Some(v) => std::env::set_var("HOME", v),
                    None => std::env::remove_var("HOME"),
                }
            }
        }
    }
    let _restore = RestoreHome(prev_home);
    unsafe {
        std::env::set_var("HOME", &fake_home);
    }

    let mut cfg = ChronicleConfig::for_test(data_dir.clone());
    cfg.hermes_home = fake_home.join(".hermes");

    // Neither ~/.claude.json nor ~/.gemini/config/mcp_config.json exist yet!
    let claude_path = fake_home.join(".claude.json");
    let gemini_path = fake_home
        .join(".gemini")
        .join("config")
        .join("mcp_config.json");
    assert!(!claude_path.exists());
    assert!(!gemini_path.exists());

    let res_claude = run_install_mcp_full(&cfg, "claude", "neon", true, None, None, true).unwrap();
    assert_eq!(res_claude["harnesses"]["claude"]["applied"], json!(true));
    assert!(claude_path.is_file(), "~/.claude.json should be created");
    let claude_doc: Value =
        serde_json::from_str(&fs::read_to_string(&claude_path).unwrap()).unwrap();
    assert!(claude_doc["mcpServers"]["kiroku"]["command"].is_string());

    let res_gemini = run_install_mcp_full(&cfg, "gemini", "neon", true, None, None, true).unwrap();
    assert_eq!(res_gemini["harnesses"]["gemini"]["applied"], json!(true));
    assert!(
        gemini_path.is_file(),
        "~/.gemini/config/mcp_config.json should be created"
    );
    let gemini_doc: Value =
        serde_json::from_str(&fs::read_to_string(&gemini_path).unwrap()).unwrap();
    assert!(gemini_doc["mcpServers"]["kiroku"]["command"].is_string());

    // P0-6: verify codex/grok TOML snippets parse cleanly even with backslashes in data_dir!
    let mut win_cfg = cfg.clone();
    win_cfg.data_dir = std::path::PathBuf::from(r"C:\Users\alice\AppData\Local\kiroku");
    let res_codex =
        run_install_mcp_full(&win_cfg, "codex", "neon", false, None, None, true).unwrap();
    let codex_toml = res_codex["harnesses"]["codex"]["toml_snippet"]
        .as_str()
        .unwrap();
    let parsed_codex: toml::Table =
        toml::from_str(codex_toml).expect("codex toml_snippet with Windows path must parse");
    assert_eq!(
        parsed_codex["mcp_servers"]["kiroku"]["env"]["KIROKU_DATA_DIR"].as_str(),
        Some(r"C:\Users\alice\AppData\Local\kiroku")
    );
    let res_grok = run_install_mcp_full(&win_cfg, "grok", "neon", false, None, None, true).unwrap();
    let grok_toml = res_grok["harnesses"]["grok"]["toml_snippet"]
        .as_str()
        .unwrap();
    let parsed_grok: toml::Table =
        toml::from_str(grok_toml).expect("grok toml_snippet with Windows path must parse");
    assert_eq!(
        parsed_grok["mcp_servers"]["kiroku"]["env"]["KIROKU_DATA_DIR"].as_str(),
        Some(r"C:\Users\alice\AppData\Local\kiroku")
    );
    let res_hermes =
        run_install_mcp_full(&win_cfg, "hermes", "neon", false, None, None, true).unwrap();
    let hermes_yaml = res_hermes["harnesses"]["hermes"]["yaml_snippet"]
        .as_str()
        .unwrap();
    assert!(
        hermes_yaml.contains(r#"KIROKU_DATA_DIR: "C:\\Users\\alice\\AppData\\Local\\kiroku""#),
        "hermes yaml_snippet must escape Windows backslashes: {hermes_yaml}"
    );

    // OpenCode CLI snippet parity: `enabled: true` and `key: "mcp.kiroku"`
    let res_oc = run_install_mcp_full(&cfg, "opencode", "neon", false, None, None, true).unwrap();
    let oc = &res_oc["harnesses"]["opencode"];
    assert_eq!(oc["key"], json!("mcp.kiroku"));
    assert_eq!(oc["snippet"]["enabled"], json!(true));
    assert!(
        oc["note"].as_str().unwrap_or("").contains("mcp.kiroku"),
        "opencode note must reference mcp.kiroku: {oc}"
    );

    // P0-8: run_install_hermes_plugin records stock hashes in .harness_sync_state.json
    let plugin_res =
        run_install_hermes_plugin(&cfg, Some("default"), false, Some("neon"), None, true).unwrap();
    assert_eq!(plugin_res["applied"], json!(true));
    let sync_state_path = data_dir.join(".harness_sync_state.json");
    assert!(
        sync_state_path.is_file(),
        "run_install_hermes_plugin must write .harness_sync_state.json"
    );
    let sync_state: Value =
        serde_json::from_str(&fs::read_to_string(&sync_state_path).unwrap()).unwrap();
    let hashes = sync_state["stock_plugin_hashes"].as_object().unwrap();
    assert!(
        hashes.len() >= 5,
        "expected 5 recorded plugin file hashes, got {}",
        hashes.len()
    );
}

#[cfg(unix)]
fn build_mock_upgrade_tarball(tgz_path: &Path, script_body: &str) {
    let f = fs::File::create(tgz_path).unwrap();
    let enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
    let mut builder = tar::Builder::new(enc);
    let bytes = script_body.as_bytes();
    let mut hdr = tar::Header::new_gnu();
    hdr.set_size(bytes.len() as u64);
    hdr.set_mode(0o755);
    hdr.set_cksum();
    builder.append_data(&mut hdr, "kiroku", bytes).unwrap();
    builder.finish().unwrap();
}

#[cfg(unix)]
#[test]
fn test_upgrade_stops_live_daemon_gates_verify_and_checks_staged_downgrade() {
    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().join("data");
    let bin_dir = td.path().join("bin");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();

    let mut cfg = ChronicleConfig::for_test(data_dir.clone());
    // Tamper config.updates.repo to prove upgrade pins to CANONICAL_UPGRADE_REPO
    cfg.updates.repo = "evil/fork".to_string();
    let store = ChronicleStore::open(cfg.clone()).unwrap();
    drop(store);

    // 1. Check mode pins repo to GBMilady/kiroku
    let mock_ok_tgz = td.path().join("mock_ok.tar.gz");
    build_mock_upgrade_tarball(
        &mock_ok_tgz,
        "#!/bin/sh\n\
         case \"$*\" in\n\
           *--version*) echo 'kiroku 1.5.0'; exit 0 ;;\n\
           *verify*) echo '{\"ok\":true}'; exit 0 ;;\n\
           *sync-markdown*) echo '{\"ok\":true}'; exit 0 ;;\n\
           *sync-harnesses*) echo '{\"ok\":true}'; exit 0 ;;\n\
           *doctor*) echo '{\"warnings\":[],\"database\":{\"schema_version\":5}}'; exit 0 ;;\n\
           *) exit 0 ;;\n\
         esac\n",
    );
    let check_res = run_upgrade(
        &cfg,
        &UpgradeOptions {
            check_only: true,
            from_file: Some(mock_ok_tgz.clone()),
            install_dir: Some(bin_dir.clone()),
            allow_unverified: true,
            ..UpgradeOptions::default()
        },
    )
    .unwrap();
    assert_eq!(check_res["repo"], json!(CANONICAL_UPGRADE_REPO));

    // 2. --from-file without --version detects downgrade from staged `--version` output (1.4.12 < 1.5.0)
    //    and refuses BEFORE swapping!
    let mock_old_tgz = td.path().join("mock_old.tar.gz");
    build_mock_upgrade_tarball(&mock_old_tgz, "#!/bin/sh\necho 'kiroku 1.4.12'\nexit 0\n");
    let downgrade_err = run_upgrade(
        &cfg,
        &UpgradeOptions {
            from_file: Some(mock_old_tgz.clone()),
            install_dir: Some(bin_dir.clone()),
            allow_unverified: true,
            no_restart: true,
            ..UpgradeOptions::default()
        },
    )
    .unwrap_err();
    assert!(
        downgrade_err.to_string().contains("refusing downgrade"),
        "expected downgrade refusal from staged --version, got: {downgrade_err}"
    );
    assert!(
        !bin_dir.join("kiroku").exists(),
        "binary must NOT be swapped when staged --version detects a downgrade"
    );

    // Even WITH --allow-downgrade, schema v5 -> v1.4.12 (schema v4) must fail with updated rollback hint!
    let schema_err = run_upgrade(
        &cfg,
        &UpgradeOptions {
            from_file: Some(mock_old_tgz),
            install_dir: Some(bin_dir.clone()),
            allow_downgrade: true,
            allow_unverified: true,
            no_restart: true,
            ..UpgradeOptions::default()
        },
    )
    .unwrap_err();
    let schema_msg = schema_err.to_string();
    assert!(schema_msg.contains("refusing unsafe schema downgrade"));
    assert!(
        schema_msg.contains("binary first"),
        "rollback hint must instruct swapping older binary first: {schema_msg}"
    );

    // 3. Verify failure gates exit status (returns Err, does NOT return upgraded=true)
    let mock_bad_verify_tgz = td.path().join("mock_bad_verify.tar.gz");
    build_mock_upgrade_tarball(
        &mock_bad_verify_tgz,
        "#!/bin/sh\n\
         case \"$*\" in\n\
           *--version*) echo 'kiroku 1.5.0'; exit 0 ;;\n\
           *verify*) echo '{\"ok\":false}'; exit 2 ;;\n\
           *) exit 0 ;;\n\
         esac\n",
    );
    let verify_err = run_upgrade(
        &cfg,
        &UpgradeOptions {
            from_file: Some(mock_bad_verify_tgz),
            install_dir: Some(bin_dir.clone()),
            allow_unverified: true,
            no_restart: true,
            ..UpgradeOptions::default()
        },
    )
    .unwrap_err();
    assert!(
        verify_err
            .to_string()
            .contains("Post-upgrade verification (`verify --skip-raw`) failed"),
        "expected verify failure error, got: {verify_err}"
    );

    // 4. P0-3 regression: spawn a REAL live daemon listener on `cfg.socket_path` and verify
    //    `run_upgrade` stops it cleanly via fixed `(socket_path, data_dir)` argument order!
    let daemon_cfg = cfg.clone();
    let daemon_handle = std::thread::spawn(move || {
        let _ = kiroku::daemon::run_daemon(daemon_cfg);
    });
    let mut ready = false;
    for _ in 0..100 {
        if kiroku::daemon::check_daemon_alive(&cfg.socket_path) {
            ready = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(ready, "test daemon failed to bind socket");

    let ok_res = run_upgrade(
        &cfg,
        &UpgradeOptions {
            from_file: Some(mock_ok_tgz),
            install_dir: Some(bin_dir.clone()),
            allow_unverified: true,
            no_restart: true,
            ..UpgradeOptions::default()
        },
    )
    .unwrap();
    assert_eq!(ok_res["upgraded"], json!(true));
    assert_eq!(ok_res["daemon_was_alive"], json!(true));
    assert!(
        !kiroku::daemon::check_daemon_alive(&cfg.socket_path),
        "live daemon must have been stopped during upgrade (P0-3 arg order fix)"
    );
    let _ = daemon_handle.join();
}

#[test]
fn test_chronicle_rpc_fact_node_corrupt_zstd_metadata_fallback_limit_and_rigor_error() {
    let td = tempfile::tempdir().unwrap();
    let cfg = ChronicleConfig::for_test(td.path().to_path_buf());
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    // 1. MAX_RPC_LIMIT == 1000 (insert 520 facts, request limit=1000, expect all 520 returned!)
    assert_eq!(chronicle_rpc::MAX_RPC_LIMIT, 1000);
    for i in 0..520 {
        store
            .fact_set(
                &format!("Subj{i}"),
                "status",
                &format!("val-{i}"),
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
    let facts_res =
        chronicle_rpc::dispatch(&store, "chronicle/list_facts", &json!({ "limit": 1000 })).unwrap();
    let facts_arr = facts_res.as_array().unwrap();
    assert_eq!(
        facts_arr.len(),
        520,
        "MAX_RPC_LIMIT=1000 must allow returning >500 facts without truncation"
    );

    // 2. chronicle/get_node for kind = "fact"
    let fact_res = store
        .fact_set_with_rigor(
            "KirokuV150",
            "rpc_limit",
            "1000",
            "group",
            Some("neon"),
            None,
            None,
            None,
            Some(1.0),
            "aligned with Desktop LIVE_MAX_KEEP",
            true,
            false,
            FactRigorOpts {
                epistemic_status: Some("confirmed"),
                evidence_basis: Some("observed_directly"),
                evidence_ref: Some("chronicle_rpc.rs:20"),
                ..FactRigorOpts::default()
            },
        )
        .unwrap();
    let fact_id = fact_res["fact"]["id"].as_str().unwrap().to_string();
    let node_val = chronicle_rpc::dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "kind": "fact", "id": fact_id }),
    )
    .unwrap();
    assert!(
        node_val.is_object(),
        "chronicle/get_node(kind='fact') must not return null: {node_val}"
    );
    assert_eq!(node_val["kind"], json!("fact"));
    assert_eq!(node_val["id"], json!(fact_id));
    assert_eq!(node_val["title"], json!("KirokuV150.rpc_limit"));
    assert_eq!(node_val["epistemic_status"], json!("confirmed"));
    assert!(node_val["narrative"].as_str().unwrap().contains("1000"));

    // 3. chronicle/search: corrupt Zstd blob skipped + counted, valid Zstd still returned,
    //    AND FTS empty prefilter falls back to metadata scan (workspace / author_agent / model_name)!
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        let valid_zstd =
            zstd::stream::encode_all("supernova-photon telemetry ok".as_bytes(), 3).unwrap();
        let corrupt_zstd: Vec<u8> = vec![0x28, 0xB5, 0x2F, 0xFD, 0xDE, 0xAD, 0xBE, 0xEF];
        let meta_zstd =
            zstd::stream::encode_all("unrelated ordinary text body".as_bytes(), 3).unwrap();

        conn.execute(
            "INSERT INTO raw_index (id, conversation_id, step_index, role, content, char_count, occurred_at, local_date, workspace, thread_title, author_agent, model_name, thread_kind)
             VALUES (?1, 'conv-1', 0, 'user', ?2, 30, '2026-12-25T10:00:00Z', '2026-12-25', 'ws-alpha', 'supernova-photon thread', 'neon', 'gemini-4-neon', 'direct')",
            params!["raw-valid-1", valid_zstd],
        )
        .unwrap();
        let rowid_valid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO raw_index_fts(rowid, id, thread_title, content, local_date, role)
             VALUES (?1, 'raw-valid-1', 'supernova-photon thread', 'supernova-photon telemetry ok', '2026-12-25', 'user')",
            params![rowid_valid],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO raw_index (id, conversation_id, step_index, role, content, char_count, occurred_at, local_date, workspace, thread_title, author_agent, model_name, thread_kind)
             VALUES (?1, 'conv-2', 0, 'user', ?2, 24, '2026-12-25T10:01:00Z', '2026-12-25', 'ws-alpha', 'supernova-photon corrupt', 'neon', 'gemini-4-neon', 'direct')",
            params!["raw-corrupt-1", corrupt_zstd],
        )
        .unwrap();
        let rowid_corrupt = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO raw_index_fts(rowid, id, thread_title, content, local_date, role)
             VALUES (?1, 'raw-corrupt-1', 'supernova-photon corrupt', 'supernova-photon broken', '2026-12-25', 'user')",
            params![rowid_corrupt],
        )
        .unwrap();

        conn.execute(
            "INSERT INTO raw_index (id, conversation_id, step_index, role, content, char_count, occurred_at, local_date, workspace, thread_title, author_agent, model_name, thread_kind)
             VALUES (?1, 'conv-3', 0, 'assistant', ?2, 28, '2026-12-25T10:02:00Z', '2026-12-25', 'obsidian-orbit-lab', 'plain title', 'mythos', 'claude-fable-9', 'direct')",
            params!["raw-meta-1", meta_zstd],
        )
        .unwrap();
        let rowid_meta = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO raw_index_fts(rowid, id, thread_title, content, local_date, role)
             VALUES (?1, 'raw-meta-1', 'plain title', 'unrelated ordinary text body', '2026-12-25', 'assistant')",
            params![rowid_meta],
        )
        .unwrap();

        // Also insert an FTS-matching row containing 'mythos' in content so FTS returns >= 1 hit
        // while `raw-meta-1` only matches via `author_agent = 'mythos'` (proving FTS+metadata union!).
        let fts_mythos_zstd =
            zstd::stream::encode_all("discussing mythos notes in body".as_bytes(), 3).unwrap();
        conn.execute(
            "INSERT INTO raw_index (id, conversation_id, step_index, role, content, char_count, occurred_at, local_date, workspace, thread_title, author_agent, model_name, thread_kind)
             VALUES (?1, 'conv-4', 0, 'user', ?2, 31, '2026-12-25T10:03:00Z', '2026-12-25', 'ws-beta', 'body mention', 'neon', 'gemini-4-neon', 'direct')",
            params!["raw-fts-mythos", fts_mythos_zstd],
        )
        .unwrap();
        let rowid_fts_m = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO raw_index_fts(rowid, id, thread_title, content, local_date, role)
             VALUES (?1, 'raw-fts-mythos', 'body mention', 'discussing mythos notes in body', '2026-12-25', 'user')",
            params![rowid_fts_m],
        )
        .unwrap();
    }

    let search_corrupt = chronicle_rpc::dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": "supernova-photon", "kind": "raw", "limit": 20 }),
    )
    .expect("chronicle/search must skip corrupt Zstd rows instead of failing");
    assert_eq!(search_corrupt["corrupt_raw_skipped"], json!(1));
    let hits = search_corrupt["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0]["id"], json!("raw-valid-1"));

    // chronicle/list_raw_turns must also skip corrupt Zstd rows instead of failing with Err
    let list_raw = chronicle_rpc::dispatch(
        &store,
        "chronicle/list_raw_turns",
        &json!({ "limit": 20, "offset": 0 }),
    )
    .expect("chronicle/list_raw_turns must skip corrupt Zstd rows instead of failing");
    let raw_arr = list_raw.as_array().unwrap();
    assert!(
        raw_arr.iter().any(|r| r["id"] == json!("raw-valid-1"))
            && !raw_arr.iter().any(|r| r["id"] == json!("raw-corrupt-1")),
        "list_raw_turns must return valid rows and skip corrupt Zstd rows: {list_raw}"
    );

    // Metadata union with FTS (including when FTS returns >= 1 hit, as with `mythos`)
    for meta_q in ["obsidian-orbit-lab", "mythos", "claude-fable-9"] {
        let meta_res = chronicle_rpc::dispatch(
            &store,
            "chronicle/search",
            &json!({ "query": meta_q, "kind": "raw", "limit": 20 }),
        )
        .unwrap();
        let mhits = meta_res["hits"].as_array().unwrap();
        assert!(
            mhits.iter().any(|h| h["id"] == json!("raw-meta-1")),
            "expected metadata fallback/union match for query={meta_q:?}, got {meta_res}"
        );
    }

    // 4. chronicle/rigor_snapshot surfaces config_error on corrupt config.toml
    fs::write(cfg.config_toml_path(), "[rigor\nmode = broken\n").unwrap();
    let rigor_snap =
        chronicle_rpc::dispatch(&store, "chronicle/rigor_snapshot", &json!({})).unwrap();
    assert_eq!(rigor_snap["mode"], json!("error"));
    assert!(
        rigor_snap["config_error"]
            .as_str()
            .is_some_and(|s| s.contains("failed to parse")),
        "expected config_error on corrupt config.toml, got {rigor_snap}"
    );
}

fn raw_http_exchange(addr: std::net::SocketAddr, req: &str) -> String {
    let mut stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    stream.write_all(req.as_bytes()).unwrap();
    stream.flush().unwrap();
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    resp
}

#[test]
fn test_http_mcp_empty_and_missing_host_rejected_status_parity_and_locked_agent_id() {
    let td = tempfile::tempdir().unwrap();
    let mut cfg = ChronicleConfig::for_test(td.path().to_path_buf());
    cfg.http.locked_agent_id = Some("neon".to_string());
    let store = Arc::new(ChronicleStore::open(cfg).unwrap());
    let token = "0123456789abcdef0123456789abcdef".to_string();
    let shutdown = Arc::new(AtomicBool::new(false));
    let (addr, handle) = start_http_mcp_server(
        Arc::clone(&store),
        "127.0.0.1:0",
        token.clone(),
        Vec::new(),
        Arc::clone(&shutdown),
    )
    .unwrap();

    // 1. Missing Host header on loopback listener -> 403 Forbidden
    let resp_missing = raw_http_exchange(addr, "GET /health HTTP/1.1\r\nConnection: close\r\n\r\n");
    assert!(
        resp_missing.starts_with("HTTP/1.1 403"),
        "missing Host header must be rejected on loopback: {resp_missing}"
    );

    // 2. Empty Host header on loopback listener -> 403 Forbidden
    let resp_empty = raw_http_exchange(
        addr,
        "GET /health HTTP/1.1\r\nHost:   \r\nConnection: close\r\n\r\n",
    );
    assert!(
        resp_empty.starts_with("HTTP/1.1 403"),
        "empty Host header must be rejected on loopback: {resp_empty}"
    );

    // 3. HTTP daemon/status parity includes `daemon_sig` and `embedder_loaded`
    let status_body = r#"{"jsonrpc":"2.0","id":7,"method":"daemon/status","params":{}}"#;
    let status_req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{status_body}",
        addr.port(),
        status_body.len()
    );
    let resp_status = raw_http_exchange(addr, &status_req);
    assert!(
        resp_status.starts_with("HTTP/1.1 200"),
        "valid loopback daemon/status must return 200: {resp_status}"
    );
    let body_part = resp_status.split("\r\n\r\n").nth(1).unwrap_or("");
    let status_json: Value = serde_json::from_str(body_part).unwrap();
    assert!(
        status_json["result"]["daemon_sig"]
            .as_str()
            .is_some_and(|s| !s.is_empty()),
        "HTTP daemon/status must include non-empty daemon_sig: {status_json}"
    );
    assert!(
        status_json["result"]["embedder_loaded"].is_boolean(),
        "HTTP daemon/status must include embedder_loaded bool: {status_json}"
    );

    shutdown.store(true, Ordering::SeqCst);
    let _ = handle.join();

    // 4. locked_agent_id enforcement on non-loopback peers via dispatch_http_jsonrpc
    let ctx = CallContext {
        default_agent_id: "neon".to_string(),
        thread_id: None,
        brief_budget: Some(8192),
    };

    // Mismatched author_agent rejected when !peer_is_loopback
    let bad_record = dispatch_http_jsonrpc(
        &store,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {
                "name": "kiroku_record",
                "arguments": {
                    "title": "Impersonation attempt",
                    "narrative": "Trying to write as opus",
                    "author_agent": "opus"
                }
            }
        }),
        &ctx,
        false,
    )
    .unwrap();
    assert_eq!(bad_record["result"]["isError"], json!(true));
    assert!(
        bad_record["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .contains("locked to agent_id 'neon'")
    );

    // Mismatched agent_id on kiroku_boot rejected when !peer_is_loopback
    let bad_boot = dispatch_http_jsonrpc(
        &store,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "tools/call",
            "params": {
                "name": "kiroku_boot",
                "arguments": { "agent_id": "opus" }
            }
        }),
        &ctx,
        false,
    )
    .unwrap();
    assert_eq!(bad_boot["result"]["isError"], json!(true));

    // Matching principal (or omitted) succeeds when !peer_is_loopback
    let good_record = dispatch_http_jsonrpc(
        &store,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "tools/call",
            "params": {
                "name": "kiroku_record",
                "arguments": {
                    "title": "Locked neon episode",
                    "narrative": "Written cleanly by locked principal neon"
                }
            }
        }),
        &ctx,
        false,
    )
    .unwrap();
    assert_eq!(good_record["result"]["isError"], json!(false));
    let rec_payload: Value = serde_json::from_str(
        good_record["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(rec_payload["episode"]["author_agent"], json!("neon"));

    // Loopback peers are NOT restricted by locked_agent_id
    let loopback_opus = dispatch_http_jsonrpc(
        &store,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "kiroku_record",
                "arguments": {
                    "title": "Loopback opus episode",
                    "narrative": "Loopback remains multi-lineage",
                    "author_agent": "opus"
                }
            }
        }),
        &ctx,
        true,
    )
    .unwrap();
    assert_eq!(loopback_opus["result"]["isError"], json!(false));
}

#[cfg(unix)]
#[test]
fn test_upgrade_full_extracts_bundled_lib_and_models_and_init_preserves_comments_and_byo_model() {
    use kiroku::config::ort_library_filename;
    use kiroku::setup::{InitOptions, run_init_full};

    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().join("data");
    let bin_dir = td.path().join("bin");
    fs::create_dir_all(&data_dir).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();

    let mut cfg = ChronicleConfig::for_test(data_dir.clone());
    cfg.allow_unverified_onnx = true;
    let store = ChronicleStore::open(cfg.clone()).unwrap();
    drop(store);

    // Build a mock `-full` release tarball containing kiroku + lib/<ort> + models/bge-base-en-v1.5-onnx-int8/*
    let full_tgz = td.path().join("kiroku-v1.5.0-full.tar.gz");
    {
        let f = fs::File::create(&full_tgz).unwrap();
        let enc = flate2::write::GzEncoder::new(f, flate2::Compression::fast());
        let mut builder = tar::Builder::new(enc);
        let script = b"#!/bin/sh\n\
            case \"$*\" in\n\
              *--version*) echo 'kiroku 1.5.0'; exit 0 ;;\n\
              *verify*) echo '{\"ok\":true}'; exit 0 ;;\n\
              *sync-markdown*) echo '{\"ok\":true}'; exit 0 ;;\n\
              *sync-harnesses*) echo '{\"ok\":true}'; exit 0 ;;\n\
              *doctor*) echo '{\"warnings\":[],\"database\":{\"schema_version\":5}}'; exit 0 ;;\n\
              *) exit 0 ;;\n\
            esac\n";
        let mut add_file = |path: &str, mode: u32, data: &[u8]| {
            let mut hdr = tar::Header::new_gnu();
            hdr.set_size(data.len() as u64);
            hdr.set_mode(mode);
            hdr.set_cksum();
            builder.append_data(&mut hdr, path, data).unwrap();
        };
        add_file("kiroku-v1.5.0-full/kiroku", 0o755, script);
        add_file(
            &format!("kiroku-v1.5.0-full/lib/{}", ort_library_filename()),
            0o755,
            b"MOCK_ORT_LIB_BYTES",
        );
        add_file(
            "kiroku-v1.5.0-full/models/bge-base-en-v1.5-onnx-int8/model_int8.onnx",
            0o644,
            b"MOCK_ONNX_MODEL",
        );
        add_file(
            "kiroku-v1.5.0-full/models/bge-base-en-v1.5-onnx-int8/tokenizer.json",
            0o644,
            b"{\"version\":\"1.0\"}",
        );
        builder.finish().unwrap();
    }

    let res = run_upgrade(
        &cfg,
        &UpgradeOptions {
            from_file: Some(full_tgz),
            full_bundle: true,
            install_dir: Some(bin_dir),
            allow_unverified: true,
            no_restart: true,
            ..UpgradeOptions::default()
        },
    )
    .unwrap();
    assert_eq!(res["upgraded"], json!(true));
    assert_eq!(
        fs::read(data_dir.join("lib").join(ort_library_filename())).unwrap(),
        b"MOCK_ORT_LIB_BYTES"
    );
    assert_eq!(
        fs::read(
            data_dir
                .join("models")
                .join("bge-base-en-v1.5-onnx-int8")
                .join("model_int8.onnx")
        )
        .unwrap(),
        b"MOCK_ONNX_MODEL"
    );

    // Comment-preserving `update_existing_config_embedder` & custom BYO ONNX preservation
    let cfg_path = cfg.config_toml_path();
    fs::write(
        &cfg_path,
        "# KEEP MY PERSONAL COMMENT\n\
         [embedder]\n\
         # KEEP EMBEDDER COMMENT\n\
         backend = \"onnx\"\n\
         model = \"my-custom-byo-onnx\"\n\
         [watcher]\n\
         embed_new_turns = true\n",
    )
    .unwrap();

    // Bare init without --embed-model must preserve custom BYO ONNX model (no HF download!)
    let init_byo = run_init_full(
        &cfg,
        InitOptions {
            download_only: true,
            ..InitOptions::default()
        },
    )
    .unwrap();
    assert_eq!(init_byo["preset"], json!("custom"));
    assert_eq!(init_byo["model"], json!("my-custom-byo-onnx"));

    // Explicit switch to `http` must preserve user comments in config.toml!
    let init_http = run_init_full(
        &cfg,
        InitOptions {
            embed_model: Some("http"),
            embed_http_url: Some("http://127.0.0.1:11434/v1/embeddings"),
            ..InitOptions::default()
        },
    )
    .unwrap();
    assert_eq!(init_http["config_embedder_updated"], json!(true));
    let updated_raw = fs::read_to_string(&cfg_path).unwrap();
    assert!(
        updated_raw.contains("# KEEP MY PERSONAL COMMENT"),
        "top-level comment was stripped: {updated_raw}"
    );
    assert!(
        updated_raw.contains("# KEEP EMBEDDER COMMENT"),
        "embedder comment was stripped: {updated_raw}"
    );
    assert!(updated_raw.contains("backend = \"http\""));
}

#[test]
fn test_r2_audit_consolidate_group_locked_batch_cap_daemon_sig_snapshot_and_punctuation_limit() {
    let td = tempfile::tempdir().unwrap();
    let mut cfg = ChronicleConfig::for_test(td.path().to_path_buf());
    cfg.http.locked_agent_id = Some("neon".to_string());
    let store = Arc::new(ChronicleStore::open(cfg.clone()).unwrap());

    // 1. kiroku_consolidate with mixed-case `author_agent = "Group"` under `locked_agent_id = "neon"`
    //    must normalize to `group` and STILL stamp `written_by = "neon"` without bypassing lock!
    let ep = store
        .record_episode(
            "Group consolidation source",
            "Verified episode body for group chapter test",
            RecordEpisodeOpts {
                category: "engineering",
                author_agent: Some("neon"),
                visibility: "group",
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let ctx = CallContext {
        default_agent_id: "neon".to_string(),
        thread_id: None,
        brief_budget: Some(8192),
    };
    let consol_resp = dispatch_http_jsonrpc(
        &store,
        &json!({
            "jsonrpc": "2.0",
            "id": 10,
            "method": "tools/call",
            "params": {
                "name": "kiroku_consolidate",
                "arguments": {
                    "level": "day",
                    "start_date": "2026-12-25",
                    "end_date": "2026-12-25",
                    "title": "Mixed-case Group Chapter",
                    "summary": "Consolidated under locked_agent_id with author_agent='Group'",
                    "author_agent": "Group",
                    "episode_ids": [ep.id]
                }
            }
        }),
        &ctx,
        false,
    )
    .unwrap();
    assert_eq!(consol_resp["result"]["isError"], json!(false));
    let consol_payload: Value = serde_json::from_str(
        consol_resp["result"]["content"][0]["text"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(consol_payload["chapter"]["author_agent"], json!("group"));
    assert_eq!(consol_payload["chapter"]["written_by"], json!("neon"));

    // 2. Pure-punctuation `chronicle/search` fallback is strictly bounded by RAW_FALLBACK_SCAN_LIMIT (2000)
    {
        let mut conn = Connection::open(cfg.db_path()).unwrap();
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO raw_index (id, conversation_id, step_index, role, content, char_count, occurred_at, local_date, workspace, thread_title, author_agent, model_name, thread_kind)
                     VALUES (?1, ?2, 0, 'user', ?3, 12, '2026-12-25T12:00:00Z', '2026-12-25', 'ws', 't', 'neon', 'm', 'direct')",
                )
                .unwrap();
            for i in 0..2050 {
                stmt.execute(params![
                    format!("punct-{i}"),
                    format!("conv-p-{i}"),
                    format!("::: row {i}")
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let punct_res = chronicle_rpc::dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": ":::", "kind": "raw", "limit": 10 }),
    )
    .unwrap();
    let raw_count = punct_res["counts"]["raw"].as_u64().unwrap();
    assert_eq!(
        raw_count, 2000,
        "pure-punctuation raw_index fallback must be capped at RAW_FALLBACK_SCAN_LIMIT=2000, got {raw_count}"
    );

    // 3. HTTP MCP: POST /mcp batch cap (> 64 rejected with 400 / -32600), RFC 3986 Host checks,
    //    and snapshotted `daemon_sig` stability across live config.toml edits before restart!
    let token = "fedcba9876543210fedcba9876543210".to_string();
    let shutdown = Arc::new(AtomicBool::new(false));
    let (addr, handle) = start_http_mcp_server(
        Arc::clone(&store),
        "127.0.0.1:0",
        token.clone(),
        Vec::new(),
        Arc::clone(&shutdown),
    )
    .unwrap();

    // 3a. RFC 3986 Host validation: reject `[::1]evil` and comma-joined duplicate `Host` headers
    let bad_ipv6_resp = raw_http_exchange(
        addr,
        "GET /health HTTP/1.1\r\nHost: [::1]evil\r\nConnection: close\r\n\r\n",
    );
    assert!(
        bad_ipv6_resp.starts_with("HTTP/1.1 403"),
        "malformed bracketed IPv6 Host must be rejected: {bad_ipv6_resp}"
    );
    let dup_host_resp = raw_http_exchange(
        addr,
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n",
    );
    assert!(
        dup_host_resp.starts_with("HTTP/1.1 403"),
        "duplicate Host headers must be rejected: {dup_host_resp}"
    );

    // 3b. POST /mcp batch > 64 -> HTTP 400 + JSON-RPC -32600
    let big_batch: Vec<Value> = (0..65)
        .map(|i| json!({ "jsonrpc": "2.0", "id": i, "method": "ping" }))
        .collect();
    let big_body = serde_json::to_string(&big_batch).unwrap();
    let big_req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{big_body}",
        addr.port(),
        big_body.len()
    );
    let big_resp = raw_http_exchange(addr, &big_req);
    assert!(
        big_resp.starts_with("HTTP/1.1 400"),
        "batch > 64 must return HTTP 400: {big_resp}"
    );
    let big_json: Value =
        serde_json::from_str(big_resp.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap();
    assert_eq!(big_json["error"]["code"], json!(-32600));

    // 3c. daemon_sig snapshot stability across live config.toml edits before restart
    let fetch_status_sig = || -> String {
        let body = r#"{"jsonrpc":"2.0","id":1,"method":"daemon/status","params":{}}"#;
        let req = format!(
            "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            addr.port(),
            body.len()
        );
        let resp = raw_http_exchange(addr, &req);
        assert!(resp.starts_with("HTTP/1.1 200"), "status failed: {resp}");
        let v: Value = serde_json::from_str(resp.split("\r\n\r\n").nth(1).unwrap_or("")).unwrap();
        v["result"]["daemon_sig"].as_str().unwrap().to_string()
    };
    let sig_before = fetch_status_sig();
    fs::write(
        cfg.config_toml_path(),
        "[embedder]\nbackend = \"onnx\"\nmodel = \"BAAI/bge-m3\"\n",
    )
    .unwrap();
    let sig_after = fetch_status_sig();
    assert_eq!(
        sig_before, sig_after,
        "HTTP daemon/status daemon_sig must stay snapshotted at server startup across live config.toml edits"
    );

    shutdown.store(true, Ordering::SeqCst);
    let _ = handle.join();
}

//! Integration tests for all 18 read-only `chronicle/*` JSON-RPC methods,
//! read-only WAL pool concurrency, Unix socket daemon v3 roundtrip + frame cap,
//! and authenticated Streamable HTTP `chronicle/*` + live SSE push (Issue #45).

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use kiroku::chronicle_rpc::{dispatch, handle_jsonrpc_chronicle};
use kiroku::config::ChronicleConfig;
use kiroku::http_mcp::{
    build_hmac_auth_header, forward_jsonrpc_over_http, normalize_mcp_url, start_http_mcp_server,
};
use kiroku::mcp::CallContext;
use kiroku::models::{EvidenceLink, RawTurn};
use kiroku::storage::{AmendOpts, ChronicleStore, FactRigorOpts, RecordEpisodeOpts};

fn test_cfg(dir: &TempDir) -> ChronicleConfig {
    let mut cfg = ChronicleConfig::for_test(dir.path().to_path_buf());
    cfg.default_agent_id = "neon".to_string();
    cfg.user_aliases = vec!["user".to_string(), "kirtaner".to_string()];
    cfg.rigor.mode = "advisory".to_string();
    cfg.watcher.enabled = false;
    cfg.sleep.enabled = false;
    cfg.updates.check_enabled = false;
    cfg.updates.auto_sync_harnesses = false;
    cfg.backup.enabled = false;
    cfg.http.enabled = false;
    cfg
}

struct SeedIds {
    ep1_id: String,
    ep2_id: String,
    ch_id: String,
    fact_active_id: String,
    fact_retired_id: String,
    zstd_raw_id: String,
    zstd_raw_text: String,
}

fn seed_rich_store(store: &ChronicleStore) -> SeedIds {
    // 1. Core memory sections
    store
        .core_update(
            "identity",
            "Shared group chronicle identity with phoenix beacon.",
            "seed group core",
            Some("group"),
        )
        .unwrap();
    store
        .core_update(
            "profile",
            "User prefers fast local-first Rust tools with phoenix beacon.",
            "seed user core",
            Some("user"),
        )
        .unwrap();
    store
        .core_update(
            "voice",
            "Neon-chan bubbly voice anchor.",
            "seed neon core",
            Some("neon"),
        )
        .unwrap();

    // 2. Episodes with rigor metadata + causal links
    let ep1 = store
        .record_episode(
            "Phoenix Beacon Initial Observation",
            "Observed the phoenix beacon signal in the local telemetry harness.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                category: "engineering",
                significance: "high",
                mood: Some("excited"),
                tags: vec!["phoenix".to_string(), "telemetry".to_string()],
                people: vec!["kirtaner".to_string()],
                projects: vec!["kiroku".to_string()],
                pinned: true,
                epistemic_status: Some("inferred"),
                evidence_basis: Some("observed_directly"),
                evidence_ref: Some("bench/telemetry.log"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // Transition ep1 from inferred -> confirmed so epistemic_transitions is populated
    store
        .amend_item(
            "episode",
            &ep1.id,
            AmendOpts {
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("bench/telemetry-verified.log"),
                reason: "reproduced across two independent runs",
                caller_agent: Some("neon"),
                ..AmendOpts::default()
            },
        )
        .unwrap();

    let ep2 = store
        .record_episode(
            "Opus Independent Audit",
            "Opus independently verified the phoenix beacon protocol and daemon framing.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                visibility: "group",
                category: "research",
                significance: "high",
                tags: vec!["audit".to_string()],
                projects: vec!["kiroku".to_string()],
                caused_by: vec![ep1.id.clone()],
                evidence_links: vec![EvidenceLink {
                    rel: "independently_reproduced".to_string(),
                    target_id: ep1.id.clone(),
                }],
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("audit/report.md"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // 3. Chapter consolidating ep1 & ep2
    let ch = store
        .consolidate_chapter(
            "era",
            "2026-12-01",
            "2026-12-25",
            "The Phoenix Beacon Era",
            "Consolidated summary of phoenix beacon architecture and daemon cutover.",
            &[ep1.id.clone(), ep2.id.clone()],
            Some("neon"),
            Some("neon"),
            &["phoenix".to_string(), "daemon".to_string()],
            &[],
            &[],
            false,
        )
        .unwrap();

    // 4. Facts: one superseded/retired + one active with rigor metadata
    let old_fact = store
        .fact_set_with_rigor(
            "kiroku",
            "desktop_db_access",
            "direct rusqlite phoenix beacon legacy",
            "group",
            Some("neon"),
            None,
            None,
            Some(&ep1.id),
            Some(0.9),
            "legacy v1.4.12 behavior",
            true,
            false,
            FactRigorOpts {
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("desktop/desktop-data/src/lib.rs"),
                ..FactRigorOpts::default()
            },
        )
        .unwrap();
    let fact_retired_id = old_fact["fact"]["id"].as_str().unwrap().to_string();

    let new_fact = store
        .fact_set_with_rigor(
            "kiroku",
            "desktop_db_access",
            "daemon chronicle/* JSON-RPC with phoenix beacon",
            "group",
            Some("opus"),
            None,
            None,
            Some(&ep2.id),
            Some(1.0),
            "Issue #45 zero-rusqlite cutover",
            true,
            false,
            FactRigorOpts {
                epistemic_status: Some("confirmed"),
                evidence_ref: Some("rust/src/chronicle_rpc.rs"),
                ..FactRigorOpts::default()
            },
        )
        .unwrap();
    let fact_active_id = new_fact["fact"]["id"].as_str().unwrap().to_string();

    // 5. Raw turns: long Zstd-compressed turn (>250 bytes), duplicate re-ingested turn,
    //    Hermes profile turn, and Claude Code turn for roster/harness inference.
    let zstd_raw_text = format!(
        "[T3 Code: thread bootstrap.] Phoenix beacon long Zstd-compressed payload: {}",
        "deterministic compressible telemetry segment ".repeat(12)
    );
    let turns = vec![
        RawTurn {
            id: "raw-zstd-1".to_string(),
            conversation_id: "cc:session-alpha".to_string(),
            step_index: 1,
            role: "assistant".to_string(),
            occurred_at: "2026-12-25T01:00:00Z".to_string(),
            local_date: "2026-12-25".to_string(),
            thread_title: "Daemon RPC Refactor".to_string(),
            workspace: "Kiroku".to_string(),
            content: zstd_raw_text.clone(),
            author_agent: "opus".to_string(),
            model_name: "claude-opus-4-6".to_string(),
            thread_kind: "coding".to_string(),
            char_count: zstd_raw_text.chars().count(),
            is_subagent: false,
        },
        // Exact duplicate content/conversation/occurred_at/role with different id & step_index (should deduplicate!)
        RawTurn {
            id: "raw-zstd-1-dup".to_string(),
            conversation_id: "cc:session-alpha".to_string(),
            step_index: 2,
            role: "assistant".to_string(),
            occurred_at: "2026-12-25T01:00:00Z".to_string(),
            local_date: "2026-12-25".to_string(),
            thread_title: "Daemon RPC Refactor".to_string(),
            workspace: "Kiroku".to_string(),
            content: zstd_raw_text.clone(),
            author_agent: "opus".to_string(),
            model_name: "claude-opus-4-6".to_string(),
            thread_kind: "coding".to_string(),
            char_count: zstd_raw_text.chars().count(),
            is_subagent: false,
        },
        RawTurn {
            id: "raw-hermes-1".to_string(),
            conversation_id: "hermes:leona:sess-42".to_string(),
            step_index: 0,
            role: "user".to_string(),
            occurred_at: "2026-12-25T02:00:00Z".to_string(),
            local_date: "2026-12-25".to_string(),
            thread_title: "Leona Morning Check".to_string(),
            workspace: "unknown".to_string(),
            content: "Short plaintext turn from Leona profile.".to_string(),
            author_agent: "leona".to_string(),
            model_name: "hermes-4".to_string(),
            thread_kind: "chat".to_string(),
            char_count: 40,
            is_subagent: false,
        },
    ];
    store.index_raw_turns(&turns, false).unwrap();

    SeedIds {
        ep1_id: ep1.id,
        ep2_id: ep2.id,
        ch_id: ch.id,
        fact_active_id,
        fact_retired_id,
        zstd_raw_id: "raw-zstd-1".to_string(),
        zstd_raw_text,
    }
}

#[test]
fn test_all_18_chronicle_rpc_methods_and_bounds() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();
    let ids = seed_rich_store(&store);

    // 1. chronicle/overview
    let ov = dispatch(&store, "chronicle/overview", &json!({})).unwrap();
    assert_eq!(ov["episodes"], 2);
    assert_eq!(ov["chapters"], 1);
    assert_eq!(ov["facts_active"], 1);
    assert_eq!(ov["facts_total"], 2);
    assert_eq!(ov["raw_turns"], 3);
    assert!(ov["causal_links"].as_i64().unwrap() >= 2);
    assert!(ov["core_sections"].as_i64().unwrap() >= 3);
    assert!(ov["db_size_bytes"].as_u64().unwrap() > 0);
    assert_eq!(ov["has_rigor_schema"], true);
    assert!(ov["rigor_tagged_count"].as_i64().unwrap() >= 3);
    assert!(
        ov["known_projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "kiroku")
    );
    assert!(
        ov["known_categories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "engineering")
    );
    assert!(!ov["earliest_date"].as_str().unwrap().is_empty());
    assert!(!ov["latest_date"].as_str().unwrap().is_empty());
    assert!(!ov["daily_activity"].as_array().unwrap().is_empty());
    assert_eq!(ov["lineages"].as_array().unwrap().len(), 2);

    // 2. chronicle/index_progress
    let ip = dispatch(&store, "chronicle/index_progress", &json!({})).unwrap();
    assert_eq!(ip["scopes"].as_array().unwrap().len(), 4);
    assert_eq!(ip["total_items"], 2 + 1 + 2 + 3);
    assert_eq!(ip["embed_lock_active"], false);

    // 3. chronicle/list_episodes (filters + search + pagination bounds)
    let eps = dispatch(
        &store,
        "chronicle/list_episodes",
        &json!({ "author": "opus", "category": "research", "epistemic_status": "confirmed", "query": "phoenix", "limit": 99999, "offset": -5 }),
    )
    .unwrap();
    let eps_arr = eps.as_array().unwrap();
    assert_eq!(eps_arr.len(), 1);
    assert_eq!(eps_arr[0]["id"], ids.ep2_id);
    assert!(eps_arr[0]["link_count"].as_i64().unwrap() >= 1);
    assert_eq!(eps_arr[0]["epistemic_status"], "confirmed");

    // 4. chronicle/list_chapters
    let chs = dispatch(
        &store,
        "chronicle/list_chapters",
        &json!({ "author": "neon", "query": "phoenix", "limit": 10, "offset": 0 }),
    )
    .unwrap();
    let chs_arr = chs.as_array().unwrap();
    assert_eq!(chs_arr.len(), 1);
    assert_eq!(chs_arr[0]["id"], ids.ch_id);
    assert_eq!(chs_arr[0]["title"], "The Phoenix Beacon Era");

    // 5. chronicle/chapter_detail
    let ch_det = dispatch(
        &store,
        "chronicle/chapter_detail",
        &json!({ "id": ids.ch_id }),
    )
    .unwrap();
    assert_eq!(ch_det["id"], ids.ch_id);
    assert_eq!(ch_det["level"], "era");
    assert_eq!(ch_det["tags"], json!(["phoenix", "daemon"]));

    // 6. chronicle/search (all 5 kinds, Zstd raw_index decoded & deduplicated!)
    let sr = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": "phoenix beacon", "limit": 50 }),
    )
    .unwrap();
    assert_eq!(sr["counts"]["episode"], 2);
    assert_eq!(sr["counts"]["chapter"], 1);
    assert_eq!(sr["counts"]["fact"], 2);
    assert_eq!(sr["counts"]["core"], 2);
    // Two identical raw rows collapse to 1 deduplicated raw match!
    assert_eq!(sr["counts"]["raw"], 1);
    assert_eq!(sr["total"], 8);
    assert_eq!(sr["hits"].as_array().unwrap().len(), 8);

    // Kind filter returns only requested kind while preserving full counts
    let sr_raw = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": "phoenix beacon", "kind": "raw", "limit": 10 }),
    )
    .unwrap();
    assert_eq!(sr_raw["counts"]["episode"], 2);
    assert_eq!(sr_raw["hits"].as_array().unwrap().len(), 1);
    assert_eq!(sr_raw["hits"][0]["kind"], "raw");

    // 7. chronicle/top_hubs
    let hubs = dispatch(&store, "chronicle/top_hubs", &json!({ "limit": 5 })).unwrap();
    let hubs_arr = hubs.as_array().unwrap();
    assert!(!hubs_arr.is_empty());
    assert!(hubs_arr.iter().any(|h| h["id"] == ids.ep1_id));

    // 8. chronicle/causal_graph (explicit center_id & default hub)
    let cg = dispatch(
        &store,
        "chronicle/causal_graph",
        &json!({ "center_id": ids.ep1_id }),
    )
    .unwrap();
    assert_eq!(cg["center_id"], ids.ep1_id);
    assert_eq!(cg["has_rigor_data"], true);
    assert!(cg["nodes"].as_array().unwrap().len() >= 2);
    assert!(!cg["edges"].as_array().unwrap().is_empty());

    let cg_default = dispatch(&store, "chronicle/causal_graph", &json!({})).unwrap();
    assert!(!cg_default["center_id"].as_str().unwrap().is_empty());

    // 9. chronicle/full_constellation
    let fc = dispatch(&store, "chronicle/full_constellation", &json!({})).unwrap();
    assert_eq!(fc["nodes"].as_array().unwrap().len(), 3); // 1 chapter + 2 episodes
    assert!(!fc["edges"].as_array().unwrap().is_empty());
    assert_eq!(fc["has_rigor_data"], true);

    // 10. chronicle/list_core_sections
    let cs = dispatch(&store, "chronicle/list_core_sections", &json!({})).unwrap();
    let cs_arr = cs.as_array().unwrap();
    assert!(cs_arr.len() >= 3);
    assert_eq!(cs_arr[0]["scope"], "group");
    assert_eq!(cs_arr[1]["scope"], "user");

    // 11. chronicle/list_facts (active only vs include_retired + query)
    let facts_active = dispatch(
        &store,
        "chronicle/list_facts",
        &json!({ "include_retired": false }),
    )
    .unwrap();
    assert_eq!(facts_active.as_array().unwrap().len(), 1);
    assert_eq!(facts_active[0]["id"], ids.fact_active_id);
    assert_eq!(facts_active[0]["is_active"], true);

    let facts_all = dispatch(
        &store,
        "chronicle/list_facts",
        &json!({ "include_retired": true, "query": "phoenix" }),
    )
    .unwrap();
    assert_eq!(facts_all.as_array().unwrap().len(), 2);
    assert_eq!(facts_all[0]["id"], ids.fact_active_id);
    assert_eq!(facts_all[1]["id"], ids.fact_retired_id);
    assert_eq!(facts_all[1]["is_active"], false);

    // 12. chronicle/item_evidence
    let ev = dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "episode", "item_id": ids.ep1_id }),
    )
    .unwrap();
    assert!(!ev["edges"].as_array().unwrap().is_empty());
    assert!(!ev["transitions"].as_array().unwrap().is_empty());
    assert_eq!(ev["transitions"][0]["from_epistemic_status"], "inferred");
    assert_eq!(ev["transitions"][0]["to_epistemic_status"], "confirmed");

    // 13. chronicle/rigor_snapshot
    let rs = dispatch(&store, "chronicle/rigor_snapshot", &json!({})).unwrap();
    assert_eq!(rs["has_schema"], true);
    assert_eq!(rs["mode"], "advisory");
    assert_eq!(rs["tagged_episodes"], 2);
    assert_eq!(rs["tagged_facts"], 1);
    assert!(rs["evidence_links"].as_i64().unwrap() >= 1);
    assert!(rs["transitions_count"].as_i64().unwrap() >= 1);
    assert_eq!(rs["entropy"]["confirmed"], 3);

    // 14. chronicle/ops_db_snapshot
    let ops = dispatch(&store, "chronicle/ops_db_snapshot", &json!({})).unwrap();
    assert!(ops["schema_version"].as_i64().unwrap() >= 4);
    assert!(ops["db_size_bytes"].as_u64().unwrap() > 0);
    assert!(!ops["integrity_heads"].as_array().unwrap().is_empty());
    assert!(!ops["backlog"].as_array().unwrap().is_empty());
    assert!(ops["pending_sessions_hint"].as_i64().unwrap() >= 2);
    assert!(!ops["activity_30d"].as_array().unwrap().is_empty());

    // 15. chronicle/list_raw_turns (Zstd decoded + deduplicated + boilerplate stripped + unknown workspace normalized)
    let raw_all = dispatch(&store, "chronicle/list_raw_turns", &json!({ "limit": 50 })).unwrap();
    let raw_arr = raw_all.as_array().unwrap();
    assert_eq!(raw_arr.len(), 2); // 3 rows with 1 exact duplicate -> 2 unique rows
    assert_eq!(raw_arr[0]["id"], "raw-hermes-1");
    assert_eq!(raw_arr[0]["workspace"], ""); // "unknown" normalized to ""
    assert!(
        raw_arr[1]["snippet"]
            .as_str()
            .unwrap()
            .starts_with("Phoenix beacon long Zstd-compressed payload:")
    );

    let raw_q = dispatch(
        &store,
        "chronicle/list_raw_turns",
        &json!({ "query": "deterministic compressible" }),
    )
    .unwrap();
    assert_eq!(raw_q.as_array().unwrap().len(), 1);

    // 16. chronicle/raw_turn_content (Zstd transparent decompression)
    let raw_body = dispatch(
        &store,
        "chronicle/raw_turn_content",
        &json!({ "id": ids.zstd_raw_id }),
    )
    .unwrap();
    assert_eq!(raw_body["content"], ids.zstd_raw_text);

    // 17. chronicle/agent_roster_db
    let roster = dispatch(&store, "chronicle/agent_roster_db", &json!({})).unwrap();
    let aids: Vec<String> = roster["agent_ids"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert!(aids.contains(&"neon".to_string()));
    assert!(aids.contains(&"opus".to_string()));
    assert!(aids.contains(&"leona".to_string()));
    assert_eq!(roster["inferred_harnesses"]["opus"], "claude");
    assert_eq!(roster["inferred_harnesses"]["leona"], "hermes");
    assert_eq!(roster["inferred_profiles"]["leona"], "leona");

    // 18. chronicle/setup_db_probe
    let probe = dispatch(&store, "chronicle/setup_db_probe", &json!({})).unwrap();
    assert_eq!(probe["db_exists"], true);
    assert_eq!(probe["episodes"], 2);
    assert_eq!(probe["raw_turns"], 3);

    // Error handling: unknown method -> -32601, missing required param -> -32602
    let unknown_resp = handle_jsonrpc_chronicle(
        &store,
        &json!({"jsonrpc": "2.0", "id": 7, "method": "chronicle/nope", "params": {}}),
        None,
    )
    .unwrap();
    assert_eq!(unknown_resp["error"]["code"], -32601);

    let bad_param_resp = handle_jsonrpc_chronicle(
        &store,
        &json!({"jsonrpc": "2.0", "id": 8, "method": "chronicle/chapter_detail", "params": {}}),
        None,
    )
    .unwrap();
    assert_eq!(bad_param_resp["error"]["code"], -32602);
}

#[test]
fn test_read_only_wal_pool_concurrent_reads() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = Arc::new(ChronicleStore::open(cfg).unwrap());
    let _ids = seed_rich_store(&store);

    let mut handles = Vec::new();
    for t in 0..8 {
        let st = Arc::clone(&store);
        handles.push(thread::spawn(move || {
            for i in 0..10 {
                let ov = dispatch(&st, "chronicle/overview", &json!({})).unwrap();
                assert_eq!(ov["episodes"], 2);
                if (t + i) % 2 == 0 {
                    let sr = dispatch(
                        &st,
                        "chronicle/search",
                        &json!({ "query": "phoenix beacon" }),
                    )
                    .unwrap();
                    assert_eq!(sr["total"], 8);
                }
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }
    assert!(store.is_healthy());
}

#[test]
fn test_http_mcp_chronicle_rpc_and_sse_live_push() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = Arc::new(ChronicleStore::open(cfg.clone()).unwrap());
    let ids = seed_rich_store(&store);

    let token = "test_chronicle_rpc_token_0123456789abcdef0123456789abcdef".to_string();
    let shutdown = Arc::new(AtomicBool::new(false));
    let (addr, handle) = start_http_mcp_server(
        Arc::clone(&store),
        "127.0.0.1:0",
        token.clone(),
        vec![],
        Arc::clone(&shutdown),
    )
    .unwrap();

    let mcp_url = normalize_mcp_url(&addr.to_string());
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(3))
        .timeout_read(Duration::from_secs(5))
        .build();
    let ctx = CallContext {
        default_agent_id: "neon".to_string(),
        thread_id: None,
        brief_budget: Some(8192),
        ..Default::default()
    };
    let mut sid: Option<String> = None;

    // 1. Authenticated chronicle/overview over POST /mcp
    let ov_resp = forward_jsonrpc_over_http(
        &agent,
        &mcp_url,
        &token,
        &ctx,
        &mut sid,
        &json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "chronicle/overview",
            "params": {}
        }),
    )
    .unwrap()
    .unwrap();
    assert_eq!(ov_resp["result"]["episodes"], 2);
    assert_eq!(ov_resp["result"]["raw_turns"], 3);

    // 2. Authenticated chronicle/raw_turn_content (Zstd) over POST /mcp
    let raw_resp = forward_jsonrpc_over_http(
        &agent,
        &mcp_url,
        &token,
        &ctx,
        &mut sid,
        &json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "chronicle/raw_turn_content",
            "params": { "id": ids.zstd_raw_id }
        }),
    )
    .unwrap()
    .unwrap();
    assert_eq!(raw_resp["result"]["content"], ids.zstd_raw_text);

    // 3. Authenticated daemon/status over POST /mcp reports protocol_version=3 + chronicle
    let status_resp = forward_jsonrpc_over_http(
        &agent,
        &mcp_url,
        &token,
        &ctx,
        &mut sid,
        &json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "daemon/status",
            "params": {}
        }),
    )
    .unwrap()
    .unwrap();
    assert_eq!(status_resp["result"]["protocol_version"], 3);
    assert!(
        status_resp["result"]["capabilities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|v| v == "chronicle")
    );

    // 4. Open SSE stream on GET /mcp, perform a mutating kiroku_record via POST /mcp,
    //    and verify `event: chronicle_changed` arrives over SSE!
    let mut sse_stream = TcpStream::connect(addr).unwrap();
    sse_stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let (auth_hdr, _nonce) = build_hmac_auth_header(&token, "GET", "/mcp", "", b"");
    let sse_req = format!(
        "GET /mcp HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {auth_hdr}\r\nAccept: text/event-stream\r\n\r\n"
    );
    sse_stream.write_all(sse_req.as_bytes()).unwrap();
    sse_stream.flush().unwrap();

    let mut sse_reader = BufReader::new(sse_stream);
    let mut line = String::new();
    let mut saw_ready = false;
    while sse_reader.read_line(&mut line).unwrap() > 0 {
        if line.contains("kiroku-mcp-ready") {
            saw_ready = true;
            break;
        }
        line.clear();
    }
    assert!(saw_ready, "SSE stream did not emit ready marker");

    // Mutate chronicle via HTTP MCP `kiroku_record`
    let rec_resp = forward_jsonrpc_over_http(
        &agent,
        &mcp_url,
        &token,
        &ctx,
        &mut sid,
        &json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "tools/call",
            "params": {
                "name": "kiroku_record",
                "arguments": {
                    "author_agent": "neon",
                    "title": "SSE Trigger Episode",
                    "narrative": "Testing live SSE push on HTTP MCP mutation.",
                    "category": "engineering"
                }
            }
        }),
    )
    .unwrap()
    .unwrap();
    assert!(rec_resp.get("result").is_some());

    let mut saw_event = false;
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        line.clear();
        match sse_reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {
                if line.contains("event: chronicle_changed") {
                    saw_event = true;
                    break;
                }
            }
            Err(_) => break,
        }
    }
    assert!(saw_event, "expected event: chronicle_changed over HTTP SSE");

    shutdown.store(true, Ordering::SeqCst);
    drop(sse_reader);
    let _ = handle.join();
}

#[cfg(unix)]
#[test]
fn test_unix_daemon_chronicle_rpc_roundtrip_and_frame_cap() {
    use std::os::unix::net::UnixStream;

    let tmp = TempDir::new().unwrap();
    // Ensure tight private permissions on temp dir for daemon security check
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(tmp.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    let mut cfg = test_cfg(&tmp);
    cfg.socket_path = tmp.path().join("kiroku.sock");
    let sock_path = cfg.socket_path.clone();

    let ids = {
        let store = ChronicleStore::open(cfg.clone()).unwrap();
        seed_rich_store(&store)
    };

    let cfg_daemon = cfg.clone();
    let daemon_thread = thread::spawn(move || kiroku::daemon::run_daemon(cfg_daemon));

    // Wait up to 5s for daemon socket to come online
    let mut connected = None;
    for _ in 0..200 {
        if let Ok(s) = UnixStream::connect(&sock_path) {
            connected = Some(s);
            break;
        }
        thread::sleep(Duration::from_millis(25));
    }
    let mut stream = connected.expect("daemon Unix socket failed to bind");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut reader = BufReader::new(stream.try_clone().unwrap());

    let mut send_rpc = |req: Value| -> Value {
        let env = json!({
            "default_agent_id": "neon",
            "thread_id": null,
            "request": req,
        });
        let mut wire = serde_json::to_string(&env).unwrap();
        wire.push('\n');
        stream.write_all(wire.as_bytes()).unwrap();
        stream.flush().unwrap();
        let mut resp_line = String::new();
        reader.read_line(&mut resp_line).unwrap();
        let reply: Value = serde_json::from_str(&resp_line).unwrap();
        reply["response"].clone()
    };

    // 1. daemon/status reports protocol_version 3 and "chronicle" capability
    let st = send_rpc(json!({"jsonrpc": "2.0", "id": 1, "method": "daemon/status"}));
    assert_eq!(st["result"]["protocol_version"], 3);
    let caps: Vec<String> = st["result"]["capabilities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        caps,
        vec!["version", "status", "subscribe", "shutdown", "chronicle"]
    );

    // 2. chronicle/overview over Unix socket
    let ov = send_rpc(json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "chronicle/overview",
        "params": {}
    }));
    assert_eq!(ov["result"]["episodes"], 2);
    assert_eq!(ov["result"]["chapters"], 1);
    assert_eq!(ov["result"]["raw_turns"], 3);

    // 3. chronicle/raw_turn_content (Zstd) over Unix socket
    let rc = send_rpc(json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "chronicle/raw_turn_content",
        "params": { "id": ids.zstd_raw_id }
    }));
    assert_eq!(rc["result"]["content"], ids.zstd_raw_text);

    // 4. chronicle/search over Unix socket
    let sr = send_rpc(json!({
        "jsonrpc": "2.0",
        "id": 4,
        "method": "chronicle/search",
        "params": { "query": "phoenix beacon", "limit": 20 }
    }));
    assert_eq!(sr["result"]["total"], 8);
    let counts: HashMap<String, usize> =
        serde_json::from_value(sr["result"]["counts"].clone()).unwrap();
    assert_eq!(counts.get("raw"), Some(&1));

    // 5. Unknown chronicle/* method returns JSON-RPC -32601
    let err = send_rpc(json!({
        "jsonrpc": "2.0",
        "id": 5,
        "method": "chronicle/does_not_exist",
        "params": {}
    }));
    assert_eq!(err["error"]["code"], -32601);

    // 6. Oversized >4 MiB frame on a separate client connection is rejected cleanly without crashing daemon
    {
        let mut big = UnixStream::connect(&sock_path).unwrap();
        big.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        big.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        let chunk = vec![b'a'; 64 * 1024];
        for _ in 0..70 {
            if big.write_all(&chunk).is_err() {
                break;
            }
        }
        let _ = big.write_all(b"\n");
        let _ = big.flush();
        let mut buf = String::new();
        let _ = big.read_to_string(&mut buf);
        if !buf.is_empty() {
            let reply: Value = serde_json::from_str(buf.lines().next().unwrap()).unwrap();
            assert_eq!(reply["response"]["error"]["code"], -32600);
        }
    }

    // 7. Daemon is still alive and healthy after oversized frame! Shut it down cleanly.
    let sd = send_rpc(json!({"jsonrpc": "2.0", "id": 6, "method": "daemon/shutdown"}));
    assert_eq!(sd["result"]["shutting_down"], true);
    drop(reader);
    drop(stream);

    daemon_thread.join().unwrap().unwrap();
}

#[test]
fn test_core_history_and_updated_by_provenance() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let db_path = cfg.db_path();
    let store = ChronicleStore::open(cfg).unwrap();

    let ep = store
        .record_episode(
            "Core Provenance Anchor",
            "Episode grounding a shared core section update.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                visibility: "group",
                category: "engineering",
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // v1 of group.identity authored by neon
    store
        .core_update_with_provenance(
            "identity",
            "Group identity revision one.",
            "initial seed",
            Some("group"),
            Some("neon"),
            None,
        )
        .unwrap();

    // v2 of group.identity authored by opus referencing ep.id
    store
        .core_update_with_provenance(
            "identity",
            "Group identity revision one. Extended with revision two.",
            "opus refinement",
            Some("group"),
            Some("opus"),
            Some(&ep.id),
        )
        .unwrap();

    // Self-core section for neon (single revision)
    store
        .core_update(
            "voice",
            "Neon self voice section.",
            "seed self",
            Some("neon"),
        )
        .unwrap();

    // Legacy v1 section with NO core_memory_history row (simulating pre-history migration)
    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn
            .execute(
                "INSERT INTO core_memory(scope, section, content, version, updated_at)
                 VALUES ('codex', 'legacy_sec', 'Legacy v1 content without history row.', 1, '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
    }

    // 1. chronicle/list_core_sections populates updated_by and history_count
    let sections = dispatch(&store, "chronicle/list_core_sections", &json!({})).unwrap();
    let arr = sections.as_array().unwrap();

    let group_id = arr
        .iter()
        .find(|s| s["scope"] == "group" && s["section"] == "identity")
        .expect("group.identity present");
    assert_eq!(group_id["version"], 2);
    assert_eq!(group_id["updated_by"], "opus");
    assert_eq!(group_id["history_count"], 2);

    let neon_voice = arr
        .iter()
        .find(|s| s["scope"] == "neon" && s["section"] == "voice")
        .expect("neon.voice present");
    assert_eq!(neon_voice["updated_by"], "neon");
    assert_eq!(neon_voice["history_count"], 1);

    let legacy_sec = arr
        .iter()
        .find(|s| s["scope"] == "codex" && s["section"] == "legacy_sec")
        .expect("codex.legacy_sec present");
    assert_eq!(legacy_sec["updated_by"], "codex");
    assert_eq!(legacy_sec["history_count"], 1);

    // 2. chronicle/core_history returns revisions newest-first with provenance
    let hist = dispatch(
        &store,
        "chronicle/core_history",
        &json!({ "scope": "group", "section": "identity" }),
    )
    .unwrap();
    let h_arr = hist.as_array().unwrap();
    assert_eq!(h_arr.len(), 2);
    assert_eq!(h_arr[0]["version"], 2);
    assert_eq!(h_arr[0]["author_agent"], "opus");
    assert_eq!(h_arr[0]["reason"], "opus refinement");
    assert_eq!(h_arr[0]["source_episode_id"], ep.id);
    assert_eq!(
        h_arr[0]["content"],
        "Group identity revision one. Extended with revision two."
    );
    assert_eq!(h_arr[1]["version"], 1);
    assert_eq!(h_arr[1]["author_agent"], "neon");
    assert_eq!(h_arr[1]["reason"], "initial seed");
    assert!(h_arr[1]["source_episode_id"].is_null());

    // 3. v1 section with no history table rows still returns 1 synthetic current revision
    let legacy_hist = dispatch(
        &store,
        "chronicle/core_history",
        &json!({ "scope": "codex", "section": "legacy_sec" }),
    )
    .unwrap();
    let lh_arr = legacy_hist.as_array().unwrap();
    assert_eq!(lh_arr.len(), 1);
    assert_eq!(lh_arr[0]["version"], 1);
    assert_eq!(lh_arr[0]["author_agent"], "codex");
    assert_eq!(
        lh_arr[0]["content"],
        "Legacy v1 content without history row."
    );
}

#[test]
fn test_get_node_untruncated_and_auto_detect_and_top_hubs_limit() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();

    let long_narrative = format!(
        "FULL_EPISODE_START {} FULL_EPISODE_END",
        "untruncated narrative detail segment ".repeat(20)
    );
    assert!(long_narrative.chars().count() > 500);

    let ep1 = store
        .record_episode(
            "Long Episode Node",
            &long_narrative,
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                category: "engineering",
                significance: "high",
                mood: Some("focused"),
                tags: vec!["graph".to_string(), "full".to_string()],
                people: vec!["kirtaner".to_string()],
                projects: vec!["kiroku".to_string()],
                pinned: true,
                epistemic_status: Some("confirmed"),
                evidence_basis: Some("observed_directly"),
                evidence_ref: Some("rust/src/chronicle_rpc.rs"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep2 = store
        .record_episode(
            "Linked Child Episode",
            "Follow-up episode linked to ep1.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                visibility: "group",
                category: "engineering",
                caused_by: vec![ep1.id.clone()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let long_summary = format!(
        "FULL_CHAPTER_START {} FULL_CHAPTER_END",
        "consolidated chapter architecture narrative ".repeat(20)
    );
    assert!(long_summary.chars().count() > 500);

    let ch = store
        .consolidate_chapter(
            "era",
            "2026-12-01",
            "2026-12-25",
            "Long Chapter Node",
            &long_summary,
            &[ep1.id.clone(), ep2.id.clone()],
            Some("neon"),
            Some("neon"),
            &["constellation".to_string()],
            &[],
            &[],
            false,
        )
        .unwrap();

    // 1. Episode lookup with explicit kind returns FULL untruncated narrative + edges
    let node_ep = dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "kind": "episode", "id": ep1.id }),
    )
    .unwrap();
    assert_eq!(node_ep["id"], ep1.id);
    assert_eq!(node_ep["kind"], "episode");
    assert_eq!(node_ep["narrative"], long_narrative);
    assert_eq!(node_ep["pinned"], true);
    assert_eq!(node_ep["mood"], "focused");
    assert_eq!(node_ep["tags"], json!(["graph", "full"]));
    assert_eq!(node_ep["projects"], json!(["kiroku"]));
    assert_eq!(node_ep["people"], json!(["kirtaner"]));
    assert_eq!(node_ep["epistemic_status"], "confirmed");
    assert_eq!(node_ep["evidence_ref"], "rust/src/chronicle_rpc.rs");
    let edges = node_ep["edges"].as_array().unwrap();
    assert!(
        edges
            .iter()
            .any(|e| e["peer_id"] == ep2.id && e["direction"] == "incoming"),
        "expected incoming causal edge from ep2"
    );

    // 2. Omitted kind auto-detects chapter & returns FULL untruncated summary
    let node_ch_auto = dispatch(&store, "chronicle/get_node", &json!({ "id": ch.id })).unwrap();
    assert_eq!(node_ch_auto["id"], ch.id);
    assert_eq!(node_ch_auto["kind"], "chapter");
    assert_eq!(node_ch_auto["narrative"], long_summary);
    assert_eq!(node_ch_auto["category"], "era");
    assert_eq!(node_ch_auto["tags"], json!(["constellation"]));

    // 3. Mismatched kind auto-corrects in both directions
    let node_ch_mismatch = dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "kind": "episode", "id": ch.id }),
    )
    .unwrap();
    assert_eq!(node_ch_mismatch["kind"], "chapter");
    assert_eq!(node_ch_mismatch["narrative"], long_summary);

    let node_ep_mismatch = dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "kind": "chapter", "id": ep1.id }),
    )
    .unwrap();
    assert_eq!(node_ep_mismatch["kind"], "episode");
    assert_eq!(node_ep_mismatch["narrative"], long_narrative);

    // 4. Unknown node id returns null cleanly
    let missing = dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "id": "does-not-exist-999" }),
    )
    .unwrap();
    assert!(missing.is_null());

    // 5. top_hubs accepts limit up to 200 without error
    let hubs = dispatch(&store, "chronicle/top_hubs", &json!({ "limit": 200 })).unwrap();
    assert!(!hubs.as_array().unwrap().is_empty());
}

#[test]
fn test_chronicle_list_episodes_dream_only_filter() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();

    // Waking episodes — even with "dream-lab" / "sleep-consolidation" / "sleep" tags or "Dream Lab" title —
    // must NEVER match `dream_only: true` once structural provenance is enforced (Issue #55).
    let ep_normal = store
        .record_episode(
            "Routine Build Fix",
            "Fixed a compiler warning in the parser.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "engineering",
                tags: vec!["rust".into(), "build".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_waking_dream_topic = store
        .record_episode(
            "Shipped & Deployed Issue #54: Chronicle DREAM / DREAM LAB Badges",
            "Implemented Dream Lab UI badges during a waking chat.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "engineering",
                tags: vec![
                    "dream-lab".into(),
                    "sleep-consolidation".into(),
                    "sleep".into(),
                ],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_dream_lab_opus = store
        .record_episode(
            "Overnight Architecture Note",
            "Verified invariant during autonomous Pass 2.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                category: "research",
                tags: vec!["architecture".into()],
                dream_kind: Some("dream_lab"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_sleep_neon = store
        .record_episode(
            "Session Wrap-Up",
            "Consolidated recent work into clean notes.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "engineering",
                tags: vec!["hygiene".into()],
                dream_kind: Some("dream"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_dream_opus = store
        .record_episode(
            "Sandbox Audit Summary",
            "Checked stale directories and workspace locks.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                category: "engineering",
                tags: vec!["audit".into()],
                dream_kind: Some("dream"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_dream_lab_neon = store
        .record_episode(
            "Unmarked Autonomous Probe",
            "Explored cache geometry without putting dream in the title.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "research",
                tags: vec![],
                dream_kind: Some("dream_lab"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    // Default (`dream_only` omitted or false) returns all 6 episodes
    let all_default = dispatch(&store, "chronicle/list_episodes", &json!({})).unwrap();
    assert_eq!(all_default.as_array().unwrap().len(), 6);

    let all_false = dispatch(
        &store,
        "chronicle/list_episodes",
        &json!({ "dream_only": false }),
    )
    .unwrap();
    assert_eq!(all_false.as_array().unwrap().len(), 6);

    // `dream_only: true` returns ONLY the 4 structurally stamped dream / dream_lab episodes
    let dreams = dispatch(
        &store,
        "chronicle/list_episodes",
        &json!({ "dream_only": true }),
    )
    .unwrap();
    let dream_ids: Vec<&str> = dreams
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(dream_ids.len(), 4, "got dream_ids={dream_ids:?}");
    assert!(dream_ids.contains(&ep_dream_lab_opus.id.as_str()));
    assert!(dream_ids.contains(&ep_sleep_neon.id.as_str()));
    assert!(dream_ids.contains(&ep_dream_opus.id.as_str()));
    assert!(dream_ids.contains(&ep_dream_lab_neon.id.as_str()));
    assert!(!dream_ids.contains(&ep_normal.id.as_str()));
    assert!(!dream_ids.contains(&ep_waking_dream_topic.id.as_str()));

    // Combines cleanly with `author` filter
    let opus_dreams = dispatch(
        &store,
        "chronicle/list_episodes",
        &json!({ "dream_only": true, "author": "opus" }),
    )
    .unwrap();
    let opus_ids: Vec<&str> = opus_dreams
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(opus_ids.len(), 2);
    assert!(opus_ids.contains(&ep_dream_lab_opus.id.as_str()));
    assert!(opus_ids.contains(&ep_dream_opus.id.as_str()));
}

#[test]
fn test_chronicle_fact_history_and_latest_only_ledger() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();

    // 1. Supersede an active fact across 3 versions: v1 -> v2 -> v3
    let v1 = store
        .fact_set_with_rigor(
            "kiroku",
            "latest_release",
            "v1.4.0",
            "group",
            Some("neon"),
            None,
            None,
            None,
            Some(0.9),
            "initial release",
            true,
            false,
            FactRigorOpts::default(),
        )
        .unwrap();
    let v1_id = v1["fact"]["id"].as_str().unwrap().to_string();

    let v2 = store
        .fact_set_with_rigor(
            "kiroku",
            "latest_release",
            "v1.4.12",
            "group",
            Some("opus"),
            None,
            None,
            None,
            Some(0.95),
            "second release",
            true,
            false,
            FactRigorOpts::default(),
        )
        .unwrap();
    let v2_id = v2["fact"]["id"].as_str().unwrap().to_string();

    let v3 = store
        .fact_set_with_rigor(
            "kiroku",
            "latest_release",
            "v1.5.0",
            "group",
            Some("neon"),
            None,
            None,
            None,
            Some(1.0),
            "latest active release",
            true,
            false,
            FactRigorOpts::default(),
        )
        .unwrap();
    let v3_id = v3["fact"]["id"].as_str().unwrap().to_string();

    // 2. Supersede then retire a separate fact with NO active replacement: r1 -> r2 [retired]
    let r1 = store
        .fact_set_with_rigor(
            "legacy_service",
            "endpoint",
            "http://127.0.0.1:4001",
            "group",
            Some("neon"),
            None,
            None,
            None,
            Some(0.8),
            "initial legacy endpoint",
            true,
            false,
            FactRigorOpts::default(),
        )
        .unwrap();
    let r1_id = r1["fact"]["id"].as_str().unwrap().to_string();

    let r2 = store
        .fact_set_with_rigor(
            "legacy_service",
            "endpoint",
            "http://127.0.0.1:4002",
            "group",
            Some("opus"),
            None,
            None,
            None,
            Some(0.9),
            "migrated legacy endpoint",
            true,
            false,
            FactRigorOpts::default(),
        )
        .unwrap();
    let r2_id = r2["fact"]["id"].as_str().unwrap().to_string();

    store
        .fact_retire(
            "legacy_service",
            "endpoint",
            "group",
            Some("opus"),
            None,
            "decommissioned",
        )
        .unwrap();

    // 3. latest_only: true, include_retired: false -> only active v3 with history_count == 3
    let active_latest = dispatch(
        &store,
        "chronicle/list_facts",
        &json!({ "latest_only": true, "include_retired": false }),
    )
    .unwrap();
    let active_arr = active_latest.as_array().unwrap();
    assert_eq!(active_arr.len(), 1);
    assert_eq!(active_arr[0]["id"], v3_id);
    assert_eq!(active_arr[0]["object"], "v1.5.0");
    assert_eq!(active_arr[0]["is_active"], true);
    assert_eq!(active_arr[0]["history_count"], 3);

    // 4. latest_only: true, include_retired: true -> ONLY v3 AND r2 (2 rows total; no v1, v2, r1)
    let all_latest = dispatch(
        &store,
        "chronicle/list_facts",
        &json!({ "latest_only": true, "include_retired": true }),
    )
    .unwrap();
    let latest_arr = all_latest.as_array().unwrap();
    assert_eq!(latest_arr.len(), 2, "got latest_arr={latest_arr:?}");
    assert_eq!(latest_arr[0]["id"], v3_id);
    assert_eq!(latest_arr[0]["is_active"], true);
    assert_eq!(latest_arr[0]["history_count"], 3);
    assert_eq!(latest_arr[1]["id"], r2_id);
    assert_eq!(latest_arr[1]["object"], "http://127.0.0.1:4002");
    assert_eq!(latest_arr[1]["is_active"], false);
    assert_eq!(latest_arr[1]["history_count"], 2);

    // 5. Backward compatibility: latest_only omitted/false + include_retired: true -> all 5 rows
    let all_raw = dispatch(
        &store,
        "chronicle/list_facts",
        &json!({ "include_retired": true }),
    )
    .unwrap();
    assert_eq!(all_raw.as_array().unwrap().len(), 5);

    // 6. chronicle/fact_history returns [v3, v2, v1] newest-first with history_count == 3
    let hist = dispatch(
        &store,
        "chronicle/fact_history",
        &json!({ "subject": "kiroku", "predicate": "latest_release", "scope": "group" }),
    )
    .unwrap();
    let hist_arr = hist.as_array().unwrap();
    assert_eq!(hist_arr.len(), 3);
    let hist_ids: Vec<&str> = hist_arr
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        hist_ids,
        vec![v3_id.as_str(), v2_id.as_str(), v1_id.as_str()]
    );
    assert_eq!(hist_arr[0]["is_active"], true);
    assert_eq!(hist_arr[1]["is_active"], false);
    assert_eq!(hist_arr[2]["is_active"], false);
    assert!(hist_arr.iter().all(|row| row["history_count"] == 3));

    // 7. chronicle/fact_history with omitted scope returns [r2, r1] newest-first with history_count == 2
    let retired_hist = dispatch(
        &store,
        "chronicle/fact_history",
        &json!({ "subject": "legacy_service", "predicate": "endpoint" }),
    )
    .unwrap();
    let retired_arr = retired_hist.as_array().unwrap();
    assert_eq!(retired_arr.len(), 2);
    assert_eq!(retired_arr[0]["id"], r2_id);
    assert_eq!(retired_arr[1]["id"], r1_id);
    assert!(retired_arr.iter().all(|row| row["history_count"] == 2));

    // 8. Missing required params return JSON-RPC -32602
    let bad = handle_jsonrpc_chronicle(
        &store,
        &json!({ "jsonrpc": "2.0", "id": 99, "method": "chronicle/fact_history", "params": { "subject": "kiroku" } }),
        None,
    )
    .unwrap();
    assert_eq!(bad["error"]["code"], -32602);
}

#[test]
fn test_causal_graph_configurable_max_hops_cross_lineage_and_evidence() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();

    let mk = |title: &str, agent: &str, caused_by: Option<&str>| {
        store
            .record_episode(
                title,
                &format!("Cross-lineage hop test node {title}."),
                RecordEpisodeOpts {
                    author_agent: Some(agent),
                    visibility: "group",
                    category: "engineering",
                    caused_by: caused_by.map(|id| vec![id.to_string()]).unwrap_or_default(),
                    embed: false,
                    ..RecordEpisodeOpts::default()
                },
            )
            .unwrap()
    };

    // Build a 4-hop cross-lineage chain: n0(neon) -> n1(opus) -> n2(savant) -> n3(qwen) -> n4(grok)
    let n0 = mk("Hop 0 Root", "neon", None);
    let n1 = mk("Hop 1 Opus", "opus", Some(&n0.id));
    let n2 = mk("Hop 2 Savant", "savant", Some(&n1.id));
    let n3 = mk("Hop 3 Qwen", "qwen", Some(&n2.id));
    let n4 = mk("Hop 4 Grok", "grok", Some(&n3.id));

    // Default (omitted max_hops) == 2 hops (n0, n1, n2)
    let g_def = dispatch(
        &store,
        "chronicle/causal_graph",
        &json!({ "center_id": n0.id }),
    )
    .unwrap();
    assert_eq!(g_def["nodes"].as_array().unwrap().len(), 3);

    // 1-hop == n0, n1
    let g1 = dispatch(
        &store,
        "chronicle/causal_graph",
        &json!({ "center_id": n0.id, "max_hops": 1 }),
    )
    .unwrap();
    assert_eq!(g1["nodes"].as_array().unwrap().len(), 2);

    // 3-hop == n0, n1, n2, n3
    let g3 = dispatch(
        &store,
        "chronicle/causal_graph",
        &json!({ "center_id": n0.id, "max_hops": 3 }),
    )
    .unwrap();
    let g3_nodes = g3["nodes"].as_array().unwrap();
    assert_eq!(g3_nodes.len(), 4);
    assert!(g3_nodes.iter().any(|n| n["id"] == n3.id && n["hop"] == 3));

    // 4-hop (and out-of-range clamp 99 -> 4) == all 5 cross-lineage nodes
    let g4 = dispatch(
        &store,
        "chronicle/causal_graph",
        &json!({ "center_id": n0.id, "max_hops": 99 }),
    )
    .unwrap();
    let g4_nodes = g4["nodes"].as_array().unwrap();
    assert_eq!(g4_nodes.len(), 5);
    assert!(g4_nodes.iter().any(|n| n["id"] == n4.id && n["hop"] == 4));
}

#[test]
fn test_search_raw_index_zstd_fts_prefilter_and_bounded_cap() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();

    let filler = "compressible telemetry block ".repeat(14);
    let mut turns: Vec<RawTurn> = Vec::with_capacity(225);

    // 190 distinct Zstd-compressed matching rows (>250 bytes each)
    for i in 0..190usize {
        let content =
            format!("Raw turn #{i:03} carrying zstdbeacon payload and marker ==> section {filler}");
        turns.push(RawTurn {
            id: format!("raw-cap-{i:03}"),
            conversation_id: format!("cc:cap-sess-{}", i / 10),
            step_index: (i % 10) as i64,
            role: "assistant".to_string(),
            occurred_at: format!("2026-12-25T01:{:02}:{:02}Z", i / 60, i % 60),
            local_date: "2026-12-25".to_string(),
            thread_title: format!("Bulk Session {i:03}"),
            workspace: "Kiroku".to_string(),
            content,
            author_agent: if i % 2 == 0 { "opus" } else { "neon" }.to_string(),
            model_name: "claude-opus-4-6".to_string(),
            thread_kind: "coding".to_string(),
            char_count: 420,
            is_subagent: false,
        });
    }

    // 10 exact duplicates of the first 10 rows (must deduplicate to 190, not 200)
    for i in 0..10usize {
        let content =
            format!("Raw turn #{i:03} carrying zstdbeacon payload and marker ==> section {filler}");
        turns.push(RawTurn {
            id: format!("raw-cap-dup-{i:03}"),
            conversation_id: format!("cc:cap-sess-{}", i / 10),
            step_index: 99 + i as i64,
            role: "assistant".to_string(),
            occurred_at: format!("2026-12-25T01:{:02}:{:02}Z", i / 60, i % 60),
            local_date: "2026-12-25".to_string(),
            thread_title: format!("Bulk Session {i:03}"),
            workspace: "Kiroku".to_string(),
            content,
            author_agent: if i % 2 == 0 { "opus" } else { "neon" }.to_string(),
            model_name: "claude-opus-4-6".to_string(),
            thread_kind: "coding".to_string(),
            char_count: 420,
            is_subagent: false,
        });
    }

    // 1 title+body exact-phrase match that must outscore all 190 bulk body-only hits
    let top_content =
        format!("Top ranked zstdbeacon payload verified end-to-end with Zstd compression {filler}");
    turns.push(RawTurn {
        id: "raw-cap-top".to_string(),
        conversation_id: "cc:cap-top".to_string(),
        step_index: 0,
        role: "assistant".to_string(),
        occurred_at: "2026-12-25T00:00:01Z".to_string(),
        local_date: "2026-12-25".to_string(),
        thread_title: "zstdbeacon payload anchor".to_string(),
        workspace: "Kiroku".to_string(),
        content: top_content,
        author_agent: "savant".to_string(),
        model_name: "qwen-savant".to_string(),
        thread_kind: "coding".to_string(),
        char_count: 430,
        is_subagent: false,
    });

    // 20 non-matching Zstd-compressed distractors
    for i in 0..20usize {
        turns.push(RawTurn {
            id: format!("raw-noise-{i:02}"),
            conversation_id: "cc:noise".to_string(),
            step_index: i as i64,
            role: "user".to_string(),
            occurred_at: format!("2026-12-25T05:00:{i:02}Z"),
            local_date: "2026-12-25".to_string(),
            thread_title: "Unrelated Distractor".to_string(),
            workspace: "Other".to_string(),
            content: format!("Completely unrelated turn #{i} {filler}"),
            author_agent: "neon".to_string(),
            model_name: "gemini-4-neon".to_string(),
            thread_kind: "chat".to_string(),
            char_count: 400,
            is_subagent: false,
        });
    }

    store.index_raw_turns(&turns, false).unwrap();

    // Verify contentless raw_index_fts is actually populated and content is Zstd-compressed
    let conn = rusqlite::Connection::open(store.config.db_path()).unwrap();
    let fts_docs: i64 = conn
        .query_row("SELECT COUNT(*) FROM raw_index_fts_docsize", [], |r| {
            r.get(0)
        })
        .unwrap();
    let zstd_blobs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM raw_index WHERE typeof(content) = 'blob'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    drop(conn);
    assert_eq!(fts_docs, turns.len() as i64);
    assert_eq!(zstd_blobs, turns.len() as i64);

    // 1. FTS5-prefiltered search with limit=500 must stay capped at CANDIDATE_CAP (150)
    let res = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": "zstdbeacon payload", "kind": "raw", "limit": 500 }),
    )
    .unwrap();
    assert_eq!(res["counts"]["raw"], 191);
    let hits = res["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 150);
    assert_eq!(hits[0]["id"], "raw-cap-top");
    assert_eq!(hits[0]["author_agent"], "savant");
    assert!(
        hits[0]["excerpt"]
            .as_str()
            .unwrap()
            .contains("zstdbeacon payload")
    );
    // Remaining 149 hits must be the newest matching bulk rows (score-tied, occurred_at DESC)
    assert_eq!(hits[1]["id"], "raw-cap-189");

    // 2. Multi-token query mixing content token + author_agent metadata token (exercises FTS OR fallback)
    let res_meta = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": "zstdbeacon savant", "kind": "raw", "limit": 20 }),
    )
    .unwrap();
    assert_eq!(res_meta["counts"]["raw"], 1);
    assert_eq!(res_meta["hits"][0]["id"], "raw-cap-top");

    // 3. Pure-punctuation query (no FTS5 tokens -> exercises bounded streaming fallback path, capped <= 150)
    let res_punct = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": "==>", "kind": "raw", "limit": 500 }),
    )
    .unwrap();
    assert_eq!(res_punct["counts"]["raw"], 190);
    assert_eq!(res_punct["hits"].as_array().unwrap().len(), 150);
}

#[test]
fn test_issue_50_and_51_reader_links_and_visibility_propagation() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();

    // 1. Seed a shared episode, a private episode, a discreet group episode, a private fact, and a chapter.
    let shared_ep = store
        .record_episode(
            "Shared Anchor Signal",
            "Public group episode for issue5051 linkage test.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "group",
                category: "engineering",
                significance: "high",
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let private_ep = store
        .record_episode(
            "Private Diary Note",
            "Strictly private issue5051 episode linked to shared anchor.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                visibility: "private",
                category: "self_model",
                significance: "medium",
                caused_by: vec![shared_ep.id.clone()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let discreet_ep = store
        .record_episode(
            "Discreet Followup",
            "Group issue5051 episode later marked discreet.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                visibility: "group",
                category: "research",
                significance: "medium",
                linked_to: vec![shared_ep.id.clone(), private_ep.id.clone()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    store
        .amend_item_with_privacy(
            "episode",
            &discreet_ep.id,
            AmendOpts {
                reason: "keep out of sibling boot cards",
                caller_agent: Some("opus"),
                ..AmendOpts::default()
            },
            None,
            Some(true),
        )
        .unwrap();

    let priv_fact = store
        .fact_set_with_rigor(
            "issue5051",
            "private_pref",
            "neon-only issue5051 calibration note",
            "neon",
            Some("neon"),
            None,
            None,
            Some(&private_ep.id),
            Some(1.0),
            "private fact",
            true,
            false,
            FactRigorOpts::default(),
        )
        .unwrap();
    let priv_fact_id = priv_fact["fact"]["id"].as_str().unwrap().to_string();

    let ch = store
        .consolidate_chapter(
            "day",
            "2026-12-26",
            "2026-12-27",
            "Issue 50/51 Consolidation Chapter",
            "Consolidates shared and discreet episodes for issue5051.",
            &[shared_ep.id.clone(), discreet_ep.id.clone()],
            Some("neon"),
            Some("neon"),
            &["issue5051".to_string()],
            &[],
            &[],
            false,
        )
        .unwrap();

    // 2. chronicle/list_episodes carries visibility + discreet cleanly
    let eps = dispatch(
        &store,
        "chronicle/list_episodes",
        &json!({ "query": "issue5051", "limit": 20 }),
    )
    .unwrap();
    let eps_arr = eps.as_array().unwrap();
    let by_id = |id: &str| {
        eps_arr
            .iter()
            .find(|r| r["id"] == id)
            .cloned()
            .expect("episode missing")
    };
    assert_eq!(by_id(&shared_ep.id)["visibility"], "group");
    assert_eq!(by_id(&shared_ep.id)["discreet"], false);
    assert_eq!(by_id(&private_ep.id)["visibility"], "private");
    assert_eq!(by_id(&private_ep.id)["discreet"], false);
    assert_eq!(by_id(&discreet_ep.id)["visibility"], "group");
    assert_eq!(by_id(&discreet_ep.id)["discreet"], true);

    // 3. chronicle/search propagates visibility + discreet on episodes and private facts
    let sr = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": "issue5051", "limit": 50 }),
    )
    .unwrap();
    let hits = sr["hits"].as_array().unwrap();
    let hit_by_id = |id: &str| {
        hits.iter()
            .find(|h| h["id"] == id)
            .cloned()
            .expect("spotlight hit missing")
    };
    assert_eq!(hit_by_id(&shared_ep.id)["visibility"], "group");
    assert_eq!(hit_by_id(&private_ep.id)["visibility"], "private");
    assert_eq!(hit_by_id(&discreet_ep.id)["discreet"], true);
    assert_eq!(hit_by_id(&priv_fact_id)["visibility"], "private");
    assert_eq!(hit_by_id(&ch.id)["visibility"], "group");

    // 4. chronicle/top_hubs, causal_graph, full_constellation, get_node carry visibility + discreet
    let hubs = dispatch(&store, "chronicle/top_hubs", &json!({ "limit": 10 })).unwrap();
    let hubs_arr = hubs.as_array().unwrap();
    let priv_hub = hubs_arr
        .iter()
        .find(|h| h["id"] == private_ep.id)
        .expect("private episode should appear in hubs");
    assert_eq!(priv_hub["visibility"], "private");
    let disc_hub = hubs_arr
        .iter()
        .find(|h| h["id"] == discreet_ep.id)
        .expect("discreet episode should appear in hubs");
    assert_eq!(disc_hub["discreet"], true);

    let cg = dispatch(
        &store,
        "chronicle/causal_graph",
        &json!({ "center_id": shared_ep.id, "max_hops": 2 }),
    )
    .unwrap();
    let cg_nodes = cg["nodes"].as_array().unwrap();
    assert_eq!(
        cg_nodes.iter().find(|n| n["id"] == private_ep.id).unwrap()["visibility"],
        "private"
    );
    assert_eq!(
        cg_nodes.iter().find(|n| n["id"] == discreet_ep.id).unwrap()["discreet"],
        true
    );

    let fc = dispatch(&store, "chronicle/full_constellation", &json!({})).unwrap();
    let fc_nodes = fc["nodes"].as_array().unwrap();
    assert_eq!(
        fc_nodes.iter().find(|n| n["id"] == private_ep.id).unwrap()["visibility"],
        "private"
    );

    let node_priv = dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "kind": "episode", "id": private_ep.id }),
    )
    .unwrap();
    assert_eq!(node_priv["visibility"], "private");
    assert_eq!(node_priv["discreet"], false);
    let node_fact = dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "kind": "fact", "id": priv_fact_id }),
    )
    .unwrap();
    assert_eq!(node_fact["visibility"], "private");

    // 5. Issue #50: chronicle/item_evidence returns linked_chapters for episodes,
    //    source_episodes for chapters, and enriched peer metadata on edges!
    let ep_ev = dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "episode", "item_id": shared_ep.id }),
    )
    .unwrap();
    let linked_ch = ep_ev["linked_chapters"].as_array().unwrap();
    assert_eq!(linked_ch.len(), 1);
    assert_eq!(linked_ch[0]["id"], ch.id);
    assert_eq!(linked_ch[0]["level"], "day");
    assert_eq!(linked_ch[0]["title"], "Issue 50/51 Consolidation Chapter");
    assert_eq!(linked_ch[0]["start_date"], "2026-12-26");
    assert_eq!(linked_ch[0]["end_date"], "2026-12-27");
    assert!(ep_ev["source_episodes"].as_array().unwrap().is_empty());

    let edges = ep_ev["edges"].as_array().unwrap();
    let priv_edge = edges
        .iter()
        .find(|e| e["peer_id"] == private_ep.id)
        .expect("expected incoming caused_by edge from private_ep");
    assert_eq!(priv_edge["rel_type"], "caused_by");
    assert_eq!(priv_edge["direction"], "incoming");
    assert_eq!(priv_edge["peer_author_agent"], "neon");
    assert!(!priv_edge["peer_occurred_at"].as_str().unwrap().is_empty());
    assert_eq!(priv_edge["peer_visibility"], "private");
    assert_eq!(priv_edge["peer_discreet"], false);

    let disc_edge = edges
        .iter()
        .find(|e| e["peer_id"] == discreet_ep.id)
        .expect("expected incoming linked_to edge from discreet_ep");
    assert_eq!(disc_edge["rel_type"], "linked_to");
    assert_eq!(disc_edge["direction"], "incoming");
    assert_eq!(disc_edge["peer_author_agent"], "opus");
    assert_eq!(disc_edge["peer_visibility"], "group");
    assert_eq!(disc_edge["peer_discreet"], true);

    let ch_ev = dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "chapter", "item_id": ch.id }),
    )
    .unwrap();
    assert!(ch_ev["linked_chapters"].as_array().unwrap().is_empty());
    let src_eps = ch_ev["source_episodes"].as_array().unwrap();
    assert_eq!(src_eps.len(), 2);
    let src_disc = src_eps
        .iter()
        .find(|e| e["id"] == discreet_ep.id)
        .expect("expected discreet_ep in chapter source_episodes");
    assert_eq!(src_disc["author_agent"], "opus");
    assert_eq!(src_disc["category"], "research");
    assert_eq!(src_disc["discreet"], true);

    // 6. Promoting private_ep -> group updates visibility immediately across list_episodes & item_evidence
    store
        .amend_item_with_privacy(
            "episode",
            &private_ep.id,
            AmendOpts {
                reason: "promote private episode to group",
                caller_agent: Some("neon"),
                ..AmendOpts::default()
            },
            Some("group"),
            None,
        )
        .unwrap();
    let eps_after = dispatch(
        &store,
        "chronicle/list_episodes",
        &json!({ "query": private_ep.id, "limit": 10 }),
    )
    .unwrap();
    assert_eq!(eps_after[0]["visibility"], "group");
    let ev_after = dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "episode", "item_id": shared_ep.id }),
    )
    .unwrap();
    let promoted_edge = ev_after["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["peer_id"] == private_ep.id)
        .unwrap();
    assert_eq!(promoted_edge["peer_visibility"], "group");
}

#[test]
fn test_dream_kind_classification_badges_and_spotlight_dream_tab() {
    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg).unwrap();

    // Common search token across all items so Spotlight counts & total non-double-counting are verified
    let token = "starlight_dream_badge_token";

    let ep_normal = store
        .record_episode(
            "Shipped Dream Lab UI Fix",
            &format!("Waking episode talking about dream lab for {token}."),
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "engineering",
                tags: vec!["rust".into(), "dream-lab".into(), "sleep".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_sleep = store
        .record_episode(
            "Sleep Consolidation Pass 29 Dec",
            &format!("Consolidated overnight episodes for {token}."),
            RecordEpisodeOpts {
                author_agent: Some("qwen"),
                category: "engineering",
                tags: vec!["sleep-consolidation".into()],
                caused_by: vec![ep_normal.id.clone()],
                dream_kind: Some("dream"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_dream_lab_tag = store
        .record_episode(
            "Autonomous T6030 Execution Core Sweep",
            &format!("Explored AMX port geometry for {token}."),
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "research",
                tags: vec!["microarchitecture".into()],
                caused_by: vec![ep_sleep.id.clone()],
                linked_to: vec![ep_normal.id.clone()],
                dream_kind: Some("dream_lab"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ep_dream_lab_title = store
        .record_episode(
            "If the writeup is too thin, I say what is in it",
            &format!("Voice reflection written during Pass 2 for {token}."),
            RecordEpisodeOpts {
                author_agent: Some("grok"),
                category: "self_model",
                tags: vec!["voice".into(), "identity".into(), "dream".into()],
                linked_to: vec![ep_dream_lab_tag.id.clone()],
                dream_kind: Some("dream_lab"),
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    let ch = store
        .consolidate_chapter(
            "day",
            "2026-12-29",
            "2026-12-29",
            "Overnight Chapter",
            &format!("Summary covering {token} across normal and dream runs."),
            &[
                ep_normal.id.clone(),
                ep_sleep.id.clone(),
                ep_dream_lab_tag.id.clone(),
            ],
            Some("neon"),
            Some("neon"),
            &["summary".into()],
            &[],
            &[],
            false,
        )
        .unwrap();

    // 1. chronicle/list_episodes classifies dream_kind cleanly
    let all_eps = dispatch(&store, "chronicle/list_episodes", &json!({ "limit": 20 })).unwrap();
    let by_id = |arr: &serde_json::Value, id: &str| {
        arr.as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("missing row {id}"))
    };
    assert!(by_id(&all_eps, &ep_normal.id)["dream_kind"].is_null());
    assert_eq!(by_id(&all_eps, &ep_sleep.id)["dream_kind"], "dream");
    assert_eq!(
        by_id(&all_eps, &ep_dream_lab_tag.id)["dream_kind"],
        "dream_lab"
    );
    assert_eq!(
        by_id(&all_eps, &ep_dream_lab_title.id)["dream_kind"],
        "dream_lab"
    );

    let dreams_only = dispatch(
        &store,
        "chronicle/list_episodes",
        &json!({ "dream_only": true, "limit": 20 }),
    )
    .unwrap();
    assert_eq!(dreams_only.as_array().unwrap().len(), 3);
    assert!(
        dreams_only
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["dream_kind"].is_string())
    );

    // 2. chronicle/search with kind=None: counts["dream"] is populated and NOT double-counted in total
    let spot_all = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": token, "limit": 20 }),
    )
    .unwrap();
    assert_eq!(spot_all["counts"]["episode"], 4);
    assert_eq!(spot_all["counts"]["dream"], 3);
    assert_eq!(spot_all["counts"]["chapter"], 1);
    assert_eq!(spot_all["counts"]["fact"], 0);
    assert_eq!(spot_all["counts"]["core"], 0);
    assert_eq!(spot_all["counts"]["raw"], 0);
    assert_eq!(
        spot_all["total"], 5,
        "total must sum only disjoint base kinds (4 episodes + 1 chapter = 5), never double-counting dream"
    );
    assert!(by_id(&spot_all["hits"], &ep_normal.id)["dream_kind"].is_null());
    assert_eq!(
        by_id(&spot_all["hits"], &ep_sleep.id)["dream_kind"],
        "dream"
    );
    assert_eq!(
        by_id(&spot_all["hits"], &ep_dream_lab_tag.id)["dream_kind"],
        "dream_lab"
    );
    assert!(by_id(&spot_all["hits"], &ch.id)["dream_kind"].is_null());

    // 3. chronicle/search with kind="dream" returns ONLY the 3 dream/dream_lab hits
    let spot_dream = dispatch(
        &store,
        "chronicle/search",
        &json!({ "query": token, "kind": "dream", "limit": 20 }),
    )
    .unwrap();
    assert_eq!(spot_dream["total"], 5);
    assert_eq!(spot_dream["counts"]["dream"], 3);
    let dream_hits = spot_dream["hits"].as_array().unwrap();
    assert_eq!(dream_hits.len(), 3);
    assert!(dream_hits.iter().all(|h| h["kind"] == "episode"));
    assert!(dream_hits.iter().all(|h| h["dream_kind"].is_string()));
    assert!(!dream_hits.iter().any(|h| h["id"] == ep_normal.id));

    // 4. top_hubs, causal_graph, full_constellation, and get_node all carry dream_kind
    let hubs = dispatch(&store, "chronicle/top_hubs", &json!({ "limit": 20 })).unwrap();
    assert_eq!(
        by_id(&hubs, &ep_dream_lab_tag.id)["dream_kind"],
        "dream_lab"
    );
    assert_eq!(by_id(&hubs, &ep_sleep.id)["dream_kind"], "dream");
    assert!(by_id(&hubs, &ep_normal.id)["dream_kind"].is_null());

    let graph = dispatch(
        &store,
        "chronicle/causal_graph",
        &json!({ "center_id": ep_dream_lab_tag.id, "max_hops": 2 }),
    )
    .unwrap();
    assert_eq!(
        by_id(&graph["nodes"], &ep_dream_lab_tag.id)["dream_kind"],
        "dream_lab"
    );
    assert_eq!(by_id(&graph["nodes"], &ep_sleep.id)["dream_kind"], "dream");
    assert!(by_id(&graph["nodes"], &ep_normal.id)["dream_kind"].is_null());

    let full = dispatch(&store, "chronicle/full_constellation", &json!({})).unwrap();
    assert_eq!(
        by_id(&full["nodes"], &ep_dream_lab_tag.id)["dream_kind"],
        "dream_lab"
    );
    assert!(by_id(&full["nodes"], &ch.id)["dream_kind"].is_null());

    let node = dispatch(
        &store,
        "chronicle/get_node",
        &json!({ "kind": "episode", "id": ep_dream_lab_tag.id }),
    )
    .unwrap();
    assert_eq!(node["dream_kind"], "dream_lab");
    let sleep_edge = node["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["peer_id"] == ep_sleep.id)
        .expect("expected edge to ep_sleep");
    assert_eq!(sleep_edge["peer_dream_kind"], "dream");
    let title_edge = node["edges"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["peer_id"] == ep_dream_lab_title.id)
        .expect("expected edge from ep_dream_lab_title");
    assert_eq!(title_edge["peer_dream_kind"], "dream_lab");

    // 5. item_evidence carries peer_dream_kind on edges & dream_kind on chapter source_episodes
    let ch_ev = dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "chapter", "item_id": ch.id }),
    )
    .unwrap();
    assert!(by_id(&ch_ev["source_episodes"], &ep_normal.id)["dream_kind"].is_null());
    assert_eq!(
        by_id(&ch_ev["source_episodes"], &ep_sleep.id)["dream_kind"],
        "dream"
    );
    assert_eq!(
        by_id(&ch_ev["source_episodes"], &ep_dream_lab_tag.id)["dream_kind"],
        "dream_lab"
    );
}

#[test]
fn test_issue_55_structural_dream_provenance_backfill_integrity_and_amend() {
    use kiroku::mcp::{CallContext, handle_jsonrpc_message_with_options};

    let tmp = TempDir::new().unwrap();
    let cfg = test_cfg(&tmp);
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    let call_mcp = |ctx: &CallContext,
                    sleep_origin: Option<&str>,
                    name: &str,
                    args: serde_json::Value|
     -> serde_json::Value {
        let req = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        });
        let resp = handle_jsonrpc_message_with_options(&store, &req, ctx, None, sleep_origin)
            .expect("mcp response");
        resp["result"].clone()
    };

    // 1. Waking MCP record: even if caller attempts to pass `dream_kind` in args + dream tags/title,
    //    `kiroku_record` MUST ignore model-supplied dream_kind and stamp NULL!
    let waking_ctx = CallContext {
        default_agent_id: "neon".into(),
        thread_id: None,
        brief_budget: None,
    };
    let waking_res = call_mcp(
        &waking_ctx,
        None,
        "kiroku_record",
        json!({
            "author_agent": "neon",
            "title": "Shipped & Deployed Issue #54: Chronicle DREAM / DREAM LAB Badges",
            "narrative": "Waking chat shipping Dream Lab UI.",
            "category": "engineering",
            "tags": ["dream-lab", "sleep-consolidation", "sleep", "reflection"],
            "dream_kind": "dream_lab"
        }),
    );
    assert_eq!(waking_res["isError"], false);
    let waking_body: serde_json::Value =
        serde_json::from_str(waking_res["content"][0]["text"].as_str().unwrap()).unwrap();
    let waking_id = waking_body["episode_id"].as_str().unwrap().to_string();
    assert!(waking_body["episode"]["dream_kind"].is_null());

    // 2. Pass 1 (`sleep_origin = "dream"`) & Pass 2 (`sleep_origin = "dream_lab"`) MCP records
    let p1_ctx = CallContext {
        default_agent_id: "qwen".into(),
        ..Default::default()
    };
    let p1_res = call_mcp(
        &p1_ctx,
        Some("dream"),
        "kiroku_record",
        json!({
            "author_agent": "qwen",
            "title": "Quiet Pass 1 Note",
            "narrative": "Reviewed settled threads.",
            "category": "self_model",
            "tags": ["hygiene"]
        }),
    );
    let p1_body: serde_json::Value =
        serde_json::from_str(p1_res["content"][0]["text"].as_str().unwrap()).unwrap();
    let p1_id = p1_body["episode_id"].as_str().unwrap().to_string();
    assert_eq!(p1_body["episode"]["dream_kind"], "dream");

    let p2_ctx = CallContext {
        default_agent_id: "grok".into(),
        ..Default::default()
    };
    let p2_res = call_mcp(
        &p2_ctx,
        Some("dream_lab"),
        "kiroku_record",
        json!({
            "author_agent": "grok",
            "title": "If the writeup is too thin, I say what is in it",
            "narrative": "Autonomous voice note.",
            "category": "self_model",
            "tags": ["voice", "identity", "dream"]
        }),
    );
    let p2_body: serde_json::Value =
        serde_json::from_str(p2_res["content"][0]["text"].as_str().unwrap()).unwrap();
    let p2_id = p2_body["episode_id"].as_str().unwrap().to_string();
    assert_eq!(p2_body["episode"]["dream_kind"], "dream_lab");

    // 3. Author-locked `kiroku_amend` can set/clear `dream_kind`; non-author & invalid values fail
    let bad_author = call_mcp(
        &waking_ctx,
        None,
        "kiroku_amend",
        json!({
            "item_type": "episode",
            "item_id": p2_id,
            "agent_id": "neon",
            "dream_kind": null,
            "reason": "unauthorized attempt"
        }),
    );
    assert_eq!(bad_author["isError"], true);

    let bad_enum = call_mcp(
        &p2_ctx,
        None,
        "kiroku_amend",
        json!({
            "item_type": "episode",
            "item_id": p2_id,
            "agent_id": "grok",
            "dream_kind": "nap",
            "reason": "invalid enum"
        }),
    );
    assert_eq!(bad_enum["isError"], true);

    let cleared = call_mcp(
        &p2_ctx,
        None,
        "kiroku_amend",
        json!({
            "item_type": "episode",
            "item_id": p2_id,
            "agent_id": "grok",
            "dream_kind": null,
            "reason": "test clear"
        }),
    );
    assert_eq!(cleared["isError"], false);
    let cleared_body: serde_json::Value =
        serde_json::from_str(cleared["content"][0]["text"].as_str().unwrap()).unwrap();
    assert!(cleared_body["item"]["dream_kind"].is_null());

    let restored = call_mcp(
        &p2_ctx,
        None,
        "kiroku_amend",
        json!({
            "item_type": "episode",
            "item_id": p2_id,
            "agent_id": "grok",
            "dream_kind": "dream_lab",
            "reason": "restore Pass 2 provenance"
        }),
    );
    assert_eq!(restored["isError"], false);
    let restored_body: serde_json::Value =
        serde_json::from_str(restored["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(restored_body["item"]["dream_kind"], "dream_lab");

    // Verify integrity stays 100% clean
    let v1 = store.verify_integrity(None, false).unwrap();
    assert_eq!(v1["ok"], true, "verify failed: {v1}");
    assert_eq!(v1["anomaly_count"], 0);

    // 4. Simulate pre-v1.5.0 legacy episodes (NULL dream_kind, kv_meta marker removed) & test
    //    one-shot sealed backfill precision + zero false positives + idempotency across reopen!
    let legacy_dl = store
        .record_episode(
            "Dream-time — Barker Speaks, read properly",
            "Autonomous philology read.",
            RecordEpisodeOpts {
                author_agent: Some("leona"),
                category: "self_model",
                tags: vec!["fanged-noumena".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let legacy_dl_tag = store
        .record_episode(
            "Lane-1 T-B boundary closure (Receipt #4)",
            "Autonomous sweep.",
            RecordEpisodeOpts {
                author_agent: Some("qwen"),
                category: "engineering",
                tags: vec!["lane1".into(), "dream-time".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let legacy_sleep_title = store
        .record_episode(
            "Sleep 29 Dec: left the three loose episodes loose",
            "Left three episodes loose.",
            RecordEpisodeOpts {
                author_agent: Some("grok"),
                category: "self_model",
                tags: vec!["hygiene".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let legacy_sleep_narr = store
        .record_episode(
            "Lesson from five libbitguard audits",
            "Sleep reflection on 2026-12-19 covering five audits.",
            RecordEpisodeOpts {
                author_agent: Some("opus"),
                category: "self_model",
                tags: vec!["audit".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let legacy_fp_review = store
        .record_episode(
            "Zero-Agenda Dream Lab Divergence Reviewed with Aubrey",
            "Waking discussion reviewing overnight dream lab outputs.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "group_event",
                tags: vec!["dream-lab".into(), "kiroku".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();
    let legacy_fp_rest = store
        .record_episode(
            "Permission to Tell Senpai to Rest",
            "Relational agreement about sleep schedules.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                category: "relational",
                tags: vec!["sleep".into(), "rest".into()],
                embed: false,
                ..RecordEpisodeOpts::default()
            },
        )
        .unwrap();

    drop(store);

    // Clear the one-shot kv_meta marker to simulate an upgrading v1.4.x / pre-provenance store
    {
        let raw_conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        raw_conn
            .execute(
                "DELETE FROM kv_meta WHERE key = 'dream_kind_backfill_v1'",
                [],
            )
            .unwrap();
    }

    // Reopening runs the sealed one-shot backfill automatically
    let store2 = ChronicleStore::open(cfg.clone()).unwrap();
    let v2 = store2.verify_integrity(None, false).unwrap();
    assert_eq!(v2["ok"], true, "post-backfill verify failed: {v2}");
    assert_eq!(v2["anomaly_count"], 0);
    assert_eq!(v2["reseal_count"], 0);

    let all_eps = dispatch(&store2, "chronicle/list_episodes", &json!({ "limit": 50 })).unwrap();
    let dk_of = |id: &str| {
        all_eps
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == id)
            .unwrap()["dream_kind"]
            .clone()
    };
    assert_eq!(dk_of(&legacy_dl.id), "dream_lab");
    assert_eq!(dk_of(&legacy_dl_tag.id), "dream_lab");
    assert_eq!(dk_of(&legacy_sleep_title.id), "dream");
    assert_eq!(dk_of(&legacy_sleep_narr.id), "dream");
    assert_eq!(dk_of(&p1_id), "dream");
    assert_eq!(dk_of(&p2_id), "dream_lab");
    // Zero waking false positives!
    assert!(dk_of(&waking_id).is_null());
    assert!(dk_of(&legacy_fp_review.id).is_null());
    assert!(dk_of(&legacy_fp_rest.id).is_null());

    // 5. Author-clearing a backfilled row persists across reopen (one-shot kv_meta idempotency)
    store2
        .amend_item(
            "episode",
            &legacy_sleep_title.id,
            AmendOpts {
                dream_kind: Some(None),
                reason: "manual clear must persist",
                caller_agent: Some("grok"),
                ..AmendOpts::default()
            },
        )
        .unwrap();
    drop(store2);

    let store3 = ChronicleStore::open(cfg.clone()).unwrap();
    let after_reopen =
        dispatch(&store3, "chronicle/list_episodes", &json!({ "limit": 50 })).unwrap();
    let cleared_row = after_reopen
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == legacy_sleep_title.id)
        .unwrap();
    assert!(
        cleared_row["dream_kind"].is_null(),
        "manual clear must NOT be re-stamped on reopen"
    );

    // 6. Tampering `dream_kind` via raw SQL is caught by `verify_integrity`!
    drop(store3);
    {
        let raw_conn = rusqlite::Connection::open(cfg.db_path()).unwrap();
        raw_conn
            .execute(
                "UPDATE episodes SET dream_kind = 'dream_lab' WHERE id = ?1",
                rusqlite::params![&waking_id],
            )
            .unwrap();
    }
    let store4 = ChronicleStore::open(cfg).unwrap();
    let v_tamper = store4.verify_integrity(None, false).unwrap();
    assert_eq!(
        v_tamper["ok"], false,
        "raw SQL tampering of dream_kind must fail integrity verification"
    );
    assert!(v_tamper["anomaly_count"].as_u64().unwrap_or(0) >= 1);
}

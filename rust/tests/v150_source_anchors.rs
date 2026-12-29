use kiroku::chronicle_rpc::dispatch as chronicle_dispatch;
use kiroku::config::ChronicleConfig;
use kiroku::integrity::{
    RigorSealFields, audit_source_anchors_conn, digest_episode_with_privacy_rigor_and_dream,
    digest_episode_with_source_refs, digest_source_span, verify_integrity, verify_source_ref_conn,
};
use kiroku::mcp::{CallContext, handle_jsonrpc_message, list_tools_json_with_rigor};
use kiroku::models::{RawTurn, SourceRefInput};
use kiroku::setup::run_doctor;
use kiroku::storage::{AmendOpts, ChronicleStore, RecordEpisodeOpts};
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tempfile::TempDir;

fn test_cfg(td: &TempDir) -> ChronicleConfig {
    ChronicleConfig::for_test(td.path().join("data"))
}

fn make_turn(conv: &str, step: i64, role: &str, content: &str, title: &str) -> RawTurn {
    RawTurn {
        id: format!("{conv}:{step}"),
        conversation_id: conv.to_string(),
        step_index: step,
        role: role.to_string(),
        occurred_at: format!("2026-12-29T10:{:02}:00Z", step.clamp(0, 59)),
        local_date: "2026-12-29".to_string(),
        thread_title: title.to_string(),
        workspace: "/tmp/ws".to_string(),
        author_agent: "neon".to_string(),
        model_name: "gemini-4-neon".to_string(),
        thread_kind: "direct".to_string(),
        is_subagent: false,
        content: content.to_string(),
        char_count: content.chars().count(),
    }
}

fn mcp_call(store: &ChronicleStore, agent: &str, tool: &str, args: Value) -> (Value, bool) {
    let req = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": tool,
            "arguments": args,
        }
    });
    let ctx = CallContext {
        default_agent_id: agent.to_string(),
        thread_id: None,
        brief_budget: None,
    };
    let resp = handle_jsonrpc_message(store, &req, &ctx).expect("jsonrpc response");
    let is_err = resp["result"]["isError"].as_bool().unwrap_or(false);
    let txt = resp["result"]["content"][0]["text"]
        .as_str()
        .unwrap_or("")
        .to_string();
    let parsed = serde_json::from_str(&txt).unwrap_or_else(|_| Value::String(txt));
    (parsed, is_err)
}

#[test]
fn test_source_refs_span_hashing_zero_reseal_and_mcp_roundtrip() {
    // 1. Zero-reseal guarantee: empty/None/"[]" source_refs produce bit-identical digest.
    let rigor = RigorSealFields::default();
    let base = digest_episode_with_privacy_rigor_and_dream(
        "ep-1",
        "2026-12-29T12:00:00Z",
        "2026-12-29",
        "Title",
        "Body",
        "neon",
        "group",
        "engineering",
        1,
        0,
        0,
        0,
        None,
        None,
        None,
        None,
        None,
        "[]",
        "[]",
        "[]",
        "medium",
        Some("focused"),
        "2026-12-29T12:00:01Z",
        &rigor,
        None,
    );
    for empty_case in [None, Some(""), Some("[]"), Some("  []  ")] {
        let with_empty = digest_episode_with_source_refs(
            "ep-1",
            "2026-12-29T12:00:00Z",
            "2026-12-29",
            "Title",
            "Body",
            "neon",
            "group",
            "engineering",
            1,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
            None,
            "[]",
            "[]",
            "[]",
            "medium",
            Some("focused"),
            "2026-12-29T12:00:01Z",
            &rigor,
            None,
            empty_case,
        );
        assert_eq!(base, with_empty);
    }

    // 2. Domain-separated ordered span hash binds step_index + count + bounds.
    let d1 = digest_source_span("conv-a", 0, 5, &[(0, "aaa".into()), (5, "bbb".into())]);
    let d2 = digest_source_span("conv-a", 0, 5, &[(5, "bbb".into()), (0, "aaa".into())]);
    assert_eq!(d1, d2, "ordering should canonicalize by step_index");
    let d_shifted_step =
        digest_source_span("conv-a", 0, 5, &[(0, "aaa".into()), (4, "bbb".into())]);
    assert_ne!(
        d1, d_shifted_step,
        "sparse step gap shift must change span_digest"
    );
    let d_diff_conv = digest_source_span("conv-b", 0, 5, &[(0, "aaa".into()), (5, "bbb".into())]);
    assert_ne!(d1, d_diff_conv, "conversation_id must be bound");

    // 3. End-to-end MCP record, Zstd-compressed raw_index turn, read, amend, and chapter inheritance.
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    // Long turn >512 bytes exercises Zstd compression path in raw_index.content transparently.
    let long_body = "detailed debugging trace ".repeat(80);
    let turns = vec![
        make_turn(
            "conv-alpha",
            0,
            "user",
            "Check the anchor span.",
            "Anchor Spec Thread",
        ),
        make_turn(
            "conv-alpha",
            1,
            "assistant",
            &long_body,
            "Anchor Spec Thread",
        ),
        make_turn(
            "conv-alpha",
            4,
            "assistant",
            "Sparse step 4 verified.",
            "Anchor Spec Thread",
        ),
    ];
    store.index_raw_turns(&turns, false).unwrap();

    // Record via MCP using both string shorthand raw_id and explicit span object.
    let (rec, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_record",
        json!({
            "title": "Backfilled Anchor Spec Verification",
            "narrative": "Reconstructed cleanly from raw transcript steps 0..4.",
            "author_agent": "neon",
            "reconstructed": true,
            "source_refs": [
                "conv-alpha:0",
                { "conversation_id": "conv-alpha", "start_step": 0, "end_step": 4 }
            ]
        }),
    );
    assert!(!is_err, "kiroku_record failed: {rec}");
    let ep_id = rec["episode_id"].as_str().unwrap().to_string();
    let ep_refs = rec["episode"]["source_refs"].as_array().unwrap();
    assert_eq!(ep_refs.len(), 2);
    assert_eq!(ep_refs[0]["conversation_id"], "conv-alpha");
    assert_eq!(ep_refs[0]["start_step"], 0);
    assert_eq!(ep_refs[0]["end_step"], 0);
    assert_eq!(ep_refs[0]["count"], 1);
    assert_eq!(ep_refs[1]["start_step"], 0);
    assert_eq!(ep_refs[1]["end_step"], 4);
    assert_eq!(ep_refs[1]["count"], 3, "sparse steps 0, 1, 4 => count=3");
    assert_eq!(ep_refs[1]["span_digest"].as_str().unwrap().len(), 64);

    // kiroku_read returns live source_refs_status = verified.
    let (read_ep, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_read",
        json!({ "item_type": "episode", "item_id": ep_id }),
    );
    assert!(!is_err, "kiroku_read failed: {read_ep}");
    let statuses = read_ep["source_refs_status"].as_array().unwrap();
    assert_eq!(statuses.len(), 2);
    assert_eq!(statuses[0]["status"], "verified");
    assert_eq!(statuses[1]["status"], "verified");
    assert_eq!(statuses[1]["found_count"], 3);

    // Chapter inherits source_refs transitively via episode_ids (no duplication in chapters table).
    let ch = store
        .consolidate_chapter(
            "day",
            "2026-12-29",
            "2026-12-29",
            "Day Chapter With Inherited Anchors",
            "Consolidated from anchored episode.",
            std::slice::from_ref(&ep_id),
            Some("neon"),
            Some("neon"),
            &[],
            &[],
            &[],
            false,
        )
        .unwrap();
    let (read_ch, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_read",
        json!({ "item_type": "chapter", "item_id": ch.id }),
    );
    assert!(!is_err, "kiroku_read chapter failed: {read_ch}");
    assert_eq!(
        read_ch["inherited_source_refs"].as_array().unwrap().len(),
        2
    );
    assert_eq!(
        read_ch["inherited_source_refs_status"][1]["status"],
        "verified"
    );

    // Amending source_refs directly on a chapter is cleanly rejected.
    let (ch_amend_err, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_amend",
        json!({
            "item_type": "chapter",
            "item_id": ch.id,
            "source_refs": ["conv-alpha:0"],
            "reason": "should fail on chapters"
        }),
    );
    assert!(
        is_err,
        "chapter source_refs amend must fail: {ch_amend_err}"
    );

    // Chronicle RPC `chronicle/item_evidence` returns verified source_refs for episode & chapter.
    let ep_ev = chronicle_dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "episode", "item_id": ep_id }),
    )
    .unwrap();
    assert_eq!(ep_ev["source_refs"].as_array().unwrap().len(), 2);
    assert_eq!(ep_ev["source_refs"][1]["status"], "verified");
    assert_eq!(ep_ev["source_refs"][1]["first_raw_id"], "conv-alpha:0");
    assert_eq!(
        ep_ev["source_refs"][1]["thread_title"],
        "Anchor Spec Thread"
    );
    assert_eq!(ep_ev["source_refs"][1]["first_author_agent"], "neon");
    assert_eq!(ep_ev["source_refs"][1]["first_workspace"], "/tmp/ws");

    let ch_ev = chronicle_dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "chapter", "item_id": ch.id }),
    )
    .unwrap();
    assert_eq!(ch_ev["source_refs"].as_array().unwrap().len(), 2);
    assert_eq!(ch_ev["source_refs"][0]["status"], "verified");

    // Epistemic integrity remains 100% green after anchored write + chapter consolidation.
    let conn = Connection::open(cfg.db_path()).unwrap();
    let ver = verify_integrity(&conn, &cfg.data_dir, None, None, true).unwrap();
    assert_eq!(ver["ok"], json!(true), "integrity failed: {ver}");
}

#[test]
fn test_source_refs_three_state_doctor_tamper_and_hmac_portability() {
    let td = TempDir::new().unwrap();
    let mut cfg = test_cfg(&td);
    cfg.integrity_key = Some(b"super-secret-test-hmac-key-32bytes!!".to_vec());
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    let turns = vec![
        make_turn("conv-hmac", 0, "user", "First turn", "HMAC Thread"),
        make_turn("conv-hmac", 1, "assistant", "Second turn", "HMAC Thread"),
        make_turn("conv-hmac", 2, "user", "Third turn", "HMAC Thread"),
    ];
    store.index_raw_turns(&turns, false).unwrap();

    // Unanchored reconstructed episode + anchored reconstructed episode.
    let unanchored = store
        .record_episode(
            "Unanchored Reconstructed",
            "No anchors yet — should remain valid and never fail doctor.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                reconstructed: true,
                embed: false,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(unanchored.source_refs.is_empty());

    let anchored = store
        .record_episode(
            "Anchored Under HMAC",
            "Pinned across steps 0..=2 under HMAC-keyed raw_index.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                reconstructed: true,
                embed: false,
                source_refs: vec![SourceRefInput {
                    raw_id: None,
                    conversation_id: Some("conv-hmac".into()),
                    start_step: Some(0),
                    end_step: Some(2),
                }],
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(anchored.source_refs.len(), 1);
    let pinned = &anchored.source_refs[0];
    assert_eq!(pinned.count, 3);

    // Doctor reports informational coverage (50% of reconstructed episodes anchored, 1 verified).
    let doc = run_doctor(&cfg).unwrap();
    let sa = &doc["source_anchors"];
    assert_eq!(sa["episodes_total"], 2);
    assert_eq!(sa["episodes_anchored"], 1);
    assert_eq!(sa["reconstructed_total"], 2);
    assert_eq!(sa["reconstructed_anchored"], 1);
    assert_eq!(sa["reconstructed_anchored_pct"], 50.0);
    assert_eq!(sa["anchors_verified"], 1);
    assert_eq!(sa["anchors_partial_or_purged"], 0);
    assert_eq!(sa["anchors_mismatched"], 0);

    // Key-independent verification: even if raw_index.content_sha256 holds an HMAC string
    // (or gets rotated to another HMAC key), verify_source_ref_conn still returns "verified"!
    let conn = Connection::open(cfg.db_path()).unwrap();
    let stored_raw_sha: String = conn
        .query_row(
            "SELECT content_sha256 FROM raw_index WHERE id = 'conv-hmac:0'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        stored_raw_sha.starts_with("hmac:"),
        "expected hmac-keyed raw_index row, got {stored_raw_sha}"
    );
    let key_ref = cfg.integrity_key.as_deref();
    let chk_ok = verify_source_ref_conn(&conn, key_ref, pinned).unwrap();
    assert_eq!(chk_ok.status, "verified");
    // Also verify key-independent verification when no key is passed.
    let chk_ok_nokey = verify_source_ref_conn(&conn, None, pinned).unwrap();
    assert_eq!(chk_ok_nokey.status, "verified");

    // State 2: In-place content alteration (same row count = 3, digest disagrees) => "mismatched".
    conn.execute(
        "UPDATE raw_index SET content = 'Tampered turn 1' WHERE id = 'conv-hmac:1'",
        [],
    )
    .unwrap();
    let chk_mismatch = verify_source_ref_conn(&conn, key_ref, pinned).unwrap();
    assert_eq!(chk_mismatch.status, "mismatched");
    assert_eq!(chk_mismatch.found_count, 3);
    let audit_mis = audit_source_anchors_conn(&conn, key_ref).unwrap();
    assert_eq!(audit_mis["anchors_mismatched"], 1);
    assert_eq!(audit_mis["issues"][0]["status"], "mismatched");

    // Doctor MUST surface warning (ok=false) when anchors_mismatched > 0.
    let doc_mis = run_doctor(&cfg).unwrap();
    assert_eq!(doc_mis["ok"], json!(false));
    assert!(
        doc_mis["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("source_refs anchor")),
        "expected doctor warning on mismatched anchor, got: {}",
        doc_mis["warnings"]
    );

    // Restore turn 1 and partially purge turn 2 (operator purge: found_count < expected_count) => "partial_or_purged".
    conn.execute(
        "UPDATE raw_index SET content = 'Second turn' WHERE id = 'conv-hmac:1'",
        [],
    )
    .unwrap();
    conn.execute("DELETE FROM raw_index WHERE id = 'conv-hmac:2'", [])
        .unwrap();
    let chk_purged = verify_source_ref_conn(&conn, key_ref, pinned).unwrap();
    assert_eq!(chk_purged.status, "partial_or_purged");
    assert_eq!(chk_purged.found_count, 2);
    assert_eq!(chk_purged.expected_count, 3);
    let audit_purged = audit_source_anchors_conn(&conn, key_ref).unwrap();
    assert_eq!(audit_purged["anchors_partial_or_purged"], 1);
    assert_eq!(audit_purged["anchors_mismatched"], 0);
}

#[test]
fn test_source_refs_sql_tamper_caught_and_author_amend_clear() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    let turns = vec![
        make_turn("conv-amend", 0, "user", "Alpha", "Amend Thread"),
        make_turn("conv-amend", 1, "assistant", "Beta", "Amend Thread"),
    ];
    store.index_raw_turns(&turns, false).unwrap();

    let ep = store
        .record_episode(
            "Episode To Amend",
            "Initially unanchored.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                embed: false,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(ep.source_refs.is_empty());

    // Author attaches source_refs via amend.
    let amended = store
        .amend_item_with_privacy(
            "episode",
            &ep.id,
            AmendOpts {
                caller_agent: Some("neon"),
                reason: "attach transcript span",
                embed: false,
                source_refs: Some(vec![SourceRefInput {
                    raw_id: None,
                    conversation_id: Some("conv-amend".into()),
                    start_step: Some(0),
                    end_step: Some(1),
                }]),
                ..Default::default()
            },
            None,
            None,
        )
        .unwrap();
    assert_eq!(amended["item"]["source_refs"].as_array().unwrap().len(), 1);

    // Non-author sibling cannot amend source_refs.
    let sibling_err = store.amend_item_with_privacy(
        "episode",
        &ep.id,
        AmendOpts {
            caller_agent: Some("opus"),
            reason: "unauthorized hijack",
            embed: false,
            source_refs: Some(vec![]),
            ..Default::default()
        },
        None,
        None,
    );
    assert!(sibling_err.is_err());

    // Direct SQLite tampering of episodes.source_refs_json MUST break verify_integrity!
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        let before = verify_integrity(&conn, &cfg.data_dir, None, None, true).unwrap();
        assert_eq!(before["ok"], json!(true));

        let original_json: String = conn
            .query_row(
                "SELECT source_refs_json FROM episodes WHERE id = ?1",
                params![ep.id],
                |r| r.get(0),
            )
            .unwrap();
        conn.execute(
            "UPDATE episodes SET source_refs_json = '[]' WHERE id = ?1",
            params![ep.id],
        )
        .unwrap();
        let tampered = verify_integrity(&conn, &cfg.data_dir, None, None, true).unwrap();
        assert_eq!(
            tampered["ok"],
            json!(false),
            "stripping source_refs_json out-of-band MUST be caught by verify_integrity"
        );
        // Restore original JSON before testing legitimate author clear via amend.
        conn.execute(
            "UPDATE episodes SET source_refs_json = ?1 WHERE id = ?2",
            params![original_json, ep.id],
        )
        .unwrap();
    }

    // Legitimate author clear via amend keeps integrity 100% green.
    let cleared = store
        .amend_item_with_privacy(
            "episode",
            &ep.id,
            AmendOpts {
                caller_agent: Some("neon"),
                reason: "clear anchors",
                embed: false,
                source_refs: Some(vec![]),
                ..Default::default()
            },
            None,
            None,
        )
        .unwrap();
    assert!(cleared["item"].get("source_refs").is_none());

    let conn = Connection::open(cfg.db_path()).unwrap();
    let after = verify_integrity(&conn, &cfg.data_dir, None, None, true).unwrap();
    assert_eq!(
        after["ok"],
        json!(true),
        "after clear integrity failed: {after}"
    );
}

#[test]
fn test_source_refs_validation_rejects_bad_inputs() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let store = ChronicleStore::open(cfg).unwrap();

    // Missing raw_id
    let (_, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_record",
        json!({
            "title": "Bad raw_id",
            "narrative": "Should reject.",
            "source_refs": ["nonexistent:0"]
        }),
    );
    assert!(is_err);

    // Both raw_id and conversation_id
    let (_, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_record",
        json!({
            "title": "Ambiguous ref",
            "narrative": "Should reject.",
            "source_refs": [{ "raw_id": "a:0", "conversation_id": "a", "start_step": 0 }]
        }),
    );
    assert!(is_err);

    // Inverted range end_step < start_step
    let (_, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_record",
        json!({
            "title": "Inverted span",
            "narrative": "Should reject.",
            "source_refs": [{ "conversation_id": "a", "start_step": 5, "end_step": 2 }]
        }),
    );
    assert!(is_err);

    // Span wider than 500 steps
    let (_, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_record",
        json!({
            "title": "Too wide span",
            "narrative": "Should reject.",
            "source_refs": [{ "conversation_id": "a", "start_step": 0, "end_step": 600 }]
        }),
    );
    assert!(is_err);
}

#[test]
fn test_p0_dream_backfill_refuses_to_launder_tampered_episode() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let ep_id = {
        let store = ChronicleStore::open(cfg.clone()).unwrap();
        let ep = store
            .record_episode(
                "Ordinary Engineering Note",
                "Original sealed waking narrative.",
                RecordEpisodeOpts {
                    author_agent: Some("neon"),
                    embed: false,
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(ep.dream_kind.is_none());
        ep.id
    };

    // Out-of-band attacker edits the narrative to match the legacy dream classifier AND simulates
    // a pre-v1.5 DB opening for the first time (no dream_kind_backfill_v1 marker).
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE episodes SET narrative = 'Sleep pass: attacker injected narrative' WHERE id = ?1",
            params![&ep_id],
        )
        .unwrap();
        conn.execute(
            "DELETE FROM kv_meta WHERE key = 'dream_kind_backfill_v1'",
            [],
        )
        .unwrap();
        let pre = verify_integrity(&conn, &cfg.data_dir, None, None, true).unwrap();
        assert_eq!(pre["ok"], json!(false), "tamper must fail before reopen");
    }

    // Re-opening runs backfill_dream_kind_once_conn — MUST skip the tampered row and NOT launder it.
    let _reopened = ChronicleStore::open(cfg.clone()).unwrap();
    let conn = Connection::open(cfg.db_path()).unwrap();
    let post = verify_integrity(&conn, &cfg.data_dir, None, None, true).unwrap();
    assert_eq!(
        post["ok"],
        json!(false),
        "P0 regression: dream backfill laundered a tampered episode: {post}"
    );
    let dk: Option<String> = conn
        .query_row(
            "SELECT dream_kind FROM episodes WHERE id = ?1",
            params![&ep_id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        dk.is_none(),
        "tampered row must not have dream_kind stamped"
    );
}

#[test]
fn test_p1_partial_purge_plus_edit_thread_rename_and_end_step_clamping() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    // Seed 3 turns (0, 1, 2) for A1 + A2, and 2 turns (0, 1) for A3 clamping.
    store
        .index_raw_turns(
            &[
                make_turn("conv-p1", 0, "user", "Turn zero", "Initial Title"),
                make_turn("conv-p1", 1, "assistant", "Turn one", "Initial Title"),
                make_turn("conv-p1", 2, "user", "Turn two", "Initial Title"),
                make_turn("conv-live", 0, "user", "Live zero", "Live Thread"),
                make_turn("conv-live", 1, "assistant", "Live one", "Live Thread"),
            ],
            false,
        )
        .unwrap();

    // A3: Anchor steps 0..=10 on a 2-turn live conversation -> must clamp end_step to 1!
    let ep_live = store
        .record_episode(
            "Live Conversation Anchor",
            "Anchored while conversation is still active.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                embed: false,
                source_refs: vec![SourceRefInput {
                    raw_id: None,
                    conversation_id: Some("conv-live".into()),
                    start_step: Some(0),
                    end_step: Some(10),
                }],
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(ep_live.source_refs[0].start_step, 0);
    assert_eq!(ep_live.source_refs[0].end_step, 1);
    assert_eq!(ep_live.source_refs[0].count, 2);

    // Append step 2 normally -> clamped anchor 0..=1 MUST remain "verified"!
    store
        .index_raw_turns(
            &[make_turn(
                "conv-live",
                2,
                "user",
                "Live two appended later",
                "Live Thread",
            )],
            false,
        )
        .unwrap();
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        let chk = verify_source_ref_conn(&conn, None, &ep_live.source_refs[0]).unwrap();
        assert_eq!(chk.status, "verified");
    }

    // A2: Rename thread_title & update model_name via normal index_raw_turns -> MUST stay "verified"!
    let ep_p1 = store
        .record_episode(
            "P1 Span Test",
            "Pinned across 0..=2.",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                embed: false,
                source_refs: vec![SourceRefInput {
                    raw_id: None,
                    conversation_id: Some("conv-p1".into()),
                    start_step: Some(0),
                    end_step: Some(2),
                }],
                ..Default::default()
            },
        )
        .unwrap();
    let mut renamed = make_turn(
        "conv-p1",
        1,
        "assistant",
        "Turn one",
        "Renamed Thread Title",
    );
    renamed.model_name = "gemini-4-neon-updated".to_string();
    renamed.workspace = "/tmp/ws-moved".to_string();
    store.index_raw_turns(&[renamed], false).unwrap();
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        let chk = verify_source_ref_conn(&conn, None, &ep_p1.source_refs[0]).unwrap();
        assert_eq!(
            chk.status, "verified",
            "mutable metadata re-ingest must not break anchor"
        );
    }

    // A1: Delete turn 2 AND tamper turn 1 in place -> MUST report "mismatched", NOT "partial_or_purged"!
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute("DELETE FROM raw_index WHERE id = 'conv-p1:2'", [])
            .unwrap();
        conn.execute(
            "UPDATE raw_index SET content = 'Silently tampered survivor' WHERE id = 'conv-p1:1'",
            [],
        )
        .unwrap();
        let chk = verify_source_ref_conn(&conn, None, &ep_p1.source_refs[0]).unwrap();
        assert_eq!(
            chk.status, "mismatched",
            "partial purge + surviving turn alteration must report mismatched"
        );
    }
}

#[test]
fn test_p2_forged_anchor_unsealed_idempotency_after_purge_amend_reason_dedup_and_rigor_off() {
    let td = TempDir::new().unwrap();
    let cfg = test_cfg(&td);
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    store
        .index_raw_turns(
            &[
                make_turn("conv-p2", 0, "user", "First turn", "P2 Thread"),
                make_turn("conv-p2", 1, "assistant", "Second turn", "P2 Thread"),
            ],
            false,
        )
        .unwrap();

    // 1. rigor=off retains source_refs on kiroku_record and kiroku_amend.
    let tools_off = list_tools_json_with_rigor(false);
    for tname in ["kiroku_record", "kiroku_amend"] {
        let tool = tools_off["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == tname)
            .unwrap();
        assert!(
            tool["inputSchema"]["properties"]
                .get("source_refs")
                .is_some(),
            "{tname} must expose source_refs even when rigor is off"
        );
    }

    // 2. idempotency_key retry succeeds even after referenced raw turn is deleted.
    let (first_rec, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_record",
        json!({
            "title": "Idempotent Anchored Episode",
            "narrative": "Recorded with idempotency_key.",
            "idempotency_key": "idem-anchor-1",
            "source_refs": ["conv-p2:0"]
        }),
    );
    assert!(!is_err, "initial record failed: {first_rec}");
    let idem_ep_id = first_rec["episode_id"].as_str().unwrap().to_string();
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute("DELETE FROM raw_index WHERE id = 'conv-p2:0'", [])
            .unwrap();
    }
    let (retry_rec, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_record",
        json!({
            "title": "Idempotent Anchored Episode",
            "narrative": "Recorded with idempotency_key.",
            "idempotency_key": "idem-anchor-1",
            "source_refs": ["conv-p2:0"]
        }),
    );
    assert!(
        !is_err,
        "idempotency retry after purge must return committed episode: {retry_rec}"
    );
    assert_eq!(retry_rec["episode_id"], idem_ep_id);

    // 3. 120s dedup distinguishes dream_kind (must not collapse waking vs dream_lab).
    let ep_waking = store
        .record_episode(
            "Same Title Dedup",
            "Same Narrative Dedup",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                embed: false,
                dream_kind: None,
                ..Default::default()
            },
        )
        .unwrap();
    let ep_dream = store
        .record_episode(
            "Same Title Dedup",
            "Same Narrative Dedup",
            RecordEpisodeOpts {
                author_agent: Some("neon"),
                embed: false,
                dream_kind: Some("dream_lab"),
                ..Default::default()
            },
        )
        .unwrap();
    assert_ne!(
        ep_waking.id, ep_dream.id,
        "120s dedup must compare dream_kind"
    );

    // 4. Normal amend reason preserves `[source_refs: 0 -> 1]` in amendment_history.
    let (amend_ok, is_err) = mcp_call(
        &store,
        "neon",
        "kiroku_amend",
        json!({
            "item_type": "episode",
            "item_id": ep_waking.id,
            "source_refs": ["conv-p2:1"],
            "reason": "attach transcript"
        }),
    );
    assert!(!is_err, "amend failed: {amend_ok}");
    let (read_after_amend, _) = mcp_call(
        &store,
        "neon",
        "kiroku_read",
        json!({ "item_type": "episode", "item_id": ep_waking.id }),
    );
    let reason_logged = read_after_amend["amendment_history"][0]["reason"]
        .as_str()
        .unwrap_or("");
    assert!(
        reason_logged.contains("attach transcript")
            && reason_logged.contains("source_refs: 0 -> 1"),
        "expected reason + source_refs note, got: {reason_logged}"
    );

    // 5. challenge_discreet cannot be combined with source_refs.
    let (_, is_err) = mcp_call(
        &store,
        "opus",
        "kiroku_amend",
        json!({
            "item_type": "episode",
            "item_id": ep_waking.id,
            "challenge_discreet": "nope",
            "source_refs": ["conv-p2:1"]
        }),
    );
    assert!(is_err, "challenge_discreet + source_refs must be rejected");

    // 6. A5: Forged SQL anchor on an episode inside a chapter MUST report "unsealed_source"
    // in BOTH kiroku_read(chapter) AND chronicle/item_evidence(chapter) — NEVER "verified"!
    let ch = store
        .consolidate_chapter(
            "day",
            "2026-12-29",
            "2026-12-29",
            "Chapter For Forged Anchor Test",
            "Consolidated before SQL forgery.",
            std::slice::from_ref(&ep_dream.id),
            Some("neon"),
            Some("neon"),
            &[],
            &[],
            &[],
            false,
        )
        .unwrap();
    let valid_sref_json: String = {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.query_row(
            "SELECT source_refs_json FROM episodes WHERE id = ?1",
            params![&ep_waking.id],
            |r| r.get(0),
        )
        .unwrap()
    };
    {
        let conn = Connection::open(cfg.db_path()).unwrap();
        conn.execute(
            "UPDATE episodes SET source_refs_json = ?1 WHERE id = ?2",
            params![&valid_sref_json, &ep_dream.id],
        )
        .unwrap();
    }
    let (read_ch, is_err) = mcp_call(
        &store,
        "opus",
        "kiroku_read",
        json!({ "item_type": "chapter", "item_id": ch.id }),
    );
    assert!(!is_err);
    assert_eq!(
        read_ch["inherited_source_refs_status"][0]["status"], "unsealed_source",
        "forged SQL anchor on tampered episode must never show verified in chapter read"
    );
    let ch_ev = chronicle_dispatch(
        &store,
        "chronicle/item_evidence",
        &json!({ "item_type": "chapter", "item_id": ch.id }),
    )
    .unwrap();
    assert_eq!(
        ch_ev["source_refs"][0]["status"], "unsealed_source",
        "forged SQL anchor on tampered episode must never show verified in chronicle/item_evidence"
    );
}

//! Regression tests for the sleep/reflection overflow guard.
//!
//! `pending_consolidation` lists at most `limit_sessions` settled sessions, and every caller echoes
//! its `settled_before` back into `mark_reviewed(up_to=...)`. Before the guard, `settled_before` was
//! always the idle cutoff, so a lineage with more pending sessions than the limit advanced its
//! watermark past sessions nobody had been shown. These tests pin the fixed contract:
//! `settled_before` covers exactly the sessions listed, and the rest stay queued.

use tempfile::TempDir;

use kiroku::config::ChronicleConfig;
use kiroku::models::RawTurn;
use kiroku::storage::ChronicleStore;

fn open_store(dir: &TempDir) -> ChronicleStore {
    ChronicleStore::open(ChronicleConfig::for_test(dir.path().to_path_buf())).unwrap()
}

/// One settled two-turn session: user turn at `start`, assistant turn at `end`.
fn session(cid: &str, agent: &str, title: &str, start: &str, end: &str) -> Vec<RawTurn> {
    let turn = |step: i64, role: &str, at: &str| RawTurn {
        id: format!("{cid}:{step}"),
        conversation_id: cid.to_string(),
        step_index: step,
        role: role.to_string(),
        occurred_at: at.to_string(),
        local_date: at[..10].to_string(),
        thread_title: title.to_string(),
        workspace: "proj".to_string(),
        content: format!("{title}: a delegated audit turn with enough text to matter ({role})."),
        author_agent: agent.to_string(),
        model_name: agent.to_string(),
        thread_kind: "delegated".to_string(),
        is_subagent: false,
        char_count: 80,
    };
    vec![turn(0, "user", start), turn(1, "assistant", end)]
}

/// `n` sessions for `agent`, session `i` (1-based) ending at `2026-12-01T{i:02}:30:00Z`.
fn hourly_sessions(agent: &str, n: usize) -> Vec<RawTurn> {
    (1..=n)
        .flat_map(|i| {
            session(
                &format!("cc:{agent}-{i:02}"),
                agent,
                &format!("Overflow Session {i:02}"),
                &format!("2026-12-01T{i:02}:00:00Z"),
                &format!("2026-12-01T{i:02}:30:00Z"),
            )
        })
        .collect()
}

fn titles(pend: &serde_json::Value) -> Vec<String> {
    pend["pending_sessions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["thread_title"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn overflow_keeps_unshown_sessions_queued() {
    let tmp = TempDir::new().unwrap();
    let store = open_store(&tmp);
    store
        .index_raw_turns(&hourly_sessions("alpha", 15), false)
        .unwrap();

    // Pass 1: 15 pending, 12 shown. The safe bound is the 12th session's end, not the idle cutoff.
    let p1 = store
        .pending_consolidation(Some("alpha"), 15, 12, false)
        .unwrap();
    assert_eq!(p1["pending_sessions_count"], 15);
    assert_eq!(p1["pending_sessions_shown"], 12);
    assert_eq!(p1["pending_sessions_remaining"], 3);
    assert_eq!(p1["pending_sessions"].as_array().unwrap().len(), 12);
    assert_eq!(p1["settled_before"], "2026-12-01T12:30:00Z");
    assert_ne!(p1["settled_before"], p1["settled_cutoff"]);
    assert_eq!(titles(&p1).last().unwrap(), "Overflow Session 12");

    let prompt = ChronicleStore::render_reflection_prompt(&p1);
    assert!(prompt.contains("**12 oldest of 15 settled unreviewed session(s)**"));
    assert!(prompt.contains("## Settled Unreviewed Sessions (12 of 15)"));
    assert!(prompt.contains("up_to=\"2026-12-01T12:30:00Z\""));
    assert!(prompt.contains("The other 3 stay queued for the next pass"));
    assert!(prompt.contains("Overflow Session 12"));
    assert!(!prompt.contains("Overflow Session 13"));

    // The sleeper follows the prompt literally.
    let up_to = p1["settled_before"].as_str().unwrap().to_string();
    store
        .mark_reviewed(Some("alpha"), Some(&up_to), 15, "sleep pass 1")
        .unwrap();

    // Pass 2: exactly the three sessions that were never shown are still pending.
    let p2 = store
        .pending_consolidation(Some("alpha"), 15, 12, false)
        .unwrap();
    assert_eq!(p2["pending_sessions_count"], 3);
    assert_eq!(p2["pending_sessions_remaining"], 0);
    assert_eq!(
        titles(&p2),
        vec![
            "Overflow Session 13",
            "Overflow Session 14",
            "Overflow Session 15"
        ]
    );
    // Nothing overflowed, so the bound is the idle cutoff again.
    assert_eq!(p2["settled_before"], p2["settled_cutoff"]);

    let up_to2 = p2["settled_before"].as_str().unwrap().to_string();
    store
        .mark_reviewed(Some("alpha"), Some(&up_to2), 15, "sleep pass 2")
        .unwrap();
    let p3 = store
        .pending_consolidation(Some("alpha"), 15, 12, false)
        .unwrap();
    assert_eq!(p3["pending_sessions_count"], 0);
}

#[test]
fn sessions_sharing_the_boundary_timestamp_are_all_shown() {
    let tmp = TempDir::new().unwrap();
    let store = open_store(&tmp);
    let mut batch = hourly_sessions("beta", 12);
    // Session 13 ends at the same second as session 12; session 14 ends later.
    batch.extend(session(
        "cc:beta-13",
        "beta",
        "Overflow Session 13",
        "2026-12-01T12:10:00Z",
        "2026-12-01T12:30:00Z",
    ));
    batch.extend(session(
        "cc:beta-14",
        "beta",
        "Overflow Session 14",
        "2026-12-01T14:00:00Z",
        "2026-12-01T14:30:00Z",
    ));
    store.index_raw_turns(&batch, false).unwrap();

    let p1 = store
        .pending_consolidation(Some("beta"), 15, 12, false)
        .unwrap();
    assert_eq!(p1["pending_sessions_count"], 14);
    // The watermark comparison is a strict `>`, so a tie at the boundary must be shown too.
    assert_eq!(p1["pending_sessions_shown"], 13);
    assert_eq!(p1["pending_sessions_remaining"], 1);
    assert_eq!(p1["settled_before"], "2026-12-01T12:30:00Z");
    assert!(titles(&p1).contains(&"Overflow Session 13".to_string()));

    let up_to = p1["settled_before"].as_str().unwrap().to_string();
    store
        .mark_reviewed(Some("beta"), Some(&up_to), 15, "sleep pass 1")
        .unwrap();
    let p2 = store
        .pending_consolidation(Some("beta"), 15, 12, false)
        .unwrap();
    assert_eq!(titles(&p2), vec!["Overflow Session 14"]);
}

#[test]
fn limit_zero_never_yields_a_bound_that_skips_sessions() {
    let tmp = TempDir::new().unwrap();
    let store = open_store(&tmp);
    store
        .index_raw_turns(&hourly_sessions("gamma", 2), false)
        .unwrap();

    let p = store
        .pending_consolidation(Some("gamma"), 15, 0, false)
        .unwrap();
    assert_eq!(p["pending_sessions_count"], 2);
    assert_eq!(p["pending_sessions_shown"], 0);
    assert_eq!(p["pending_sessions_remaining"], 2);
    // No watermark yet: the bound sits strictly before the oldest pending session.
    assert_eq!(p["settled_before"], "2026-12-01T01:29:59Z");

    let up_to = p["settled_before"].as_str().unwrap().to_string();
    store
        .mark_reviewed(Some("gamma"), Some(&up_to), 15, "nothing reviewed")
        .unwrap();
    let after = store
        .pending_consolidation(Some("gamma"), 15, 12, false)
        .unwrap();
    assert_eq!(after["pending_sessions_count"], 2);
}

#[test]
fn no_overflow_keeps_the_original_prompt_wording() {
    let tmp = TempDir::new().unwrap();
    let store = open_store(&tmp);
    store
        .index_raw_turns(&hourly_sessions("delta", 3), false)
        .unwrap();

    let p = store
        .pending_consolidation(Some("delta"), 15, 12, false)
        .unwrap();
    assert_eq!(p["pending_sessions_shown"], 3);
    assert_eq!(p["pending_sessions_remaining"], 0);
    assert_eq!(p["settled_before"], p["settled_cutoff"]);

    let prompt = ChronicleStore::render_reflection_prompt(&p);
    assert!(prompt.contains("**3 settled unreviewed session(s)**"));
    assert!(prompt.contains("## Settled Unreviewed Sessions (3)"));
    assert!(!prompt.contains("stay queued for the next pass"));
}

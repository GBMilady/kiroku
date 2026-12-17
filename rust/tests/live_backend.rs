//! Opt-in live test against a real OpenAI-compatible embedding server.
//!
//! Ignored by default so the main suite stays hermetic. Run with:
//!
//! KIROKU_LIVE_EMBED_URL=http://127.0.0.1:8080/v1/embeddings \
//!     cargo test --test live_backend -- --ignored --nocapture
//!
//! Optional: KIROKU_LIVE_EMBED_MODEL (default "bge-m3"), KIROKU_LIVE_EMBED_KEY,
//! KIROKU_LIVE_MIN_SIMILARITY. The output doubles as a similarity calibration report.

use kiroku::config::ChronicleConfig;
use kiroku::embedder::min_similarity;
use kiroku::models::RawTurn;
use kiroku::storage::{ChronicleStore, SearchOpts, VALID_SCOPES};

fn env_nonempty(key: &str) -> Option<String> {
    std::env::var(key).ok().filter(|s| !s.trim().is_empty())
}

fn turn(n: usize, title: &str, content: String) -> RawTurn {
    RawTurn {
        id: format!("live:c{n}:1"),
        conversation_id: format!("live:c{n}"),
        step_index: 1,
        role: "assistant".into(),
        occurred_at: "2026-12-14T10:00:00Z".into(),
        local_date: "2026-12-14".into(),
        thread_title: title.into(),
        workspace: "Kiroku".into(),
        char_count: content.chars().count(),
        content,
        author_agent: "alpha".into(),
        model_name: "".into(),
        thread_kind: "direct".into(),
        is_subagent: false,
    }
}

/// Repeat sentences from pool until the text reaches target_chars.
fn filler(pool: &[&str], target_chars: usize) -> String {
    let mut out = String::new();
    let mut i = 0;
    while out.chars().count() < target_chars {
        out.push_str(pool[i % pool.len()]);
        out.push(' ');
        i += 1;
    }
    out
}

#[test]
#[ignore = "needs a live embedding server: set KIROKU_LIVE_EMBED_URL and pass --ignored"]
fn test_live_http_embedder_chunked_recall() {
    let Some(url) = env_nonempty("KIROKU_LIVE_EMBED_URL") else {
        eprintln!("skipping live backend test: KIROKU_LIVE_EMBED_URL is not set");
        return;
    };
    let model = env_nonempty("KIROKU_LIVE_EMBED_MODEL").unwrap_or_else(|| "bge-m3".into());

    let td = tempfile::tempdir().unwrap();
    let mut cfg = ChronicleConfig::for_test(td.path().join("data"));
    cfg.embedding_backend = "http".into();
    cfg.embedding_http_url = Some(url.clone());
    cfg.embedding_model = model.clone();
    cfg.embedding_http_api_key = env_nonempty("KIROKU_LIVE_EMBED_KEY");
    cfg.embedding_dims = None; // exercise auto-detection
    cfg.embedding_min_similarity = env_nonempty("KIROKU_LIVE_MIN_SIMILARITY").map(|s| {
        s.trim()
            .parse()
            .expect("KIROKU_LIVE_MIN_SIMILARITY must be a float")
    });
    let floor = min_similarity(&cfg, &model);
    let store = ChronicleStore::open(cfg.clone()).unwrap();

    // Synthetic corpus: 10 short unrelated turns, one long English needle turn, one Japanese turn
    let topics = [
        "Watered the tomato plants and tied the vines to new stakes.",
        "The espresso machine needs descaling every two months.",
        "Booked train tickets for the regional conference in spring.",
        "Our cat refuses the new brand of dry food.",
        "Practised the second movement of the piano sonata slowly.",
        "Swapped the bicycle chain and adjusted the rear derailleur.",
        "Tried a sourdough recipe with a longer cold proof.",
        "Sorted old photographs into albums by decade.",
        "Repainted the hallway a lighter shade of grey.",
        "Planned a hiking route along the northern ridge.",
    ];
    let mut turns: Vec<RawTurn> = topics
        .iter()
        .enumerate()
        .map(|(i, t)| turn(i, "Notes", (*t).to_string()))
        .collect();

    let en_pool = [
        "The nightly build finished and the dashboard stayed green.",
        "We reviewed the lint warnings and agreed to fix them gradually.",
        "Someone asked whether the staging cluster needs more memory.",
        "The release notes draft still lacks screenshots.",
        "Test flakiness on the integration runner was discussed again.",
    ];
    let en_needle = "DECISION: signing keys are rotated every 30 days, and the previous key is revoked after a 48-hour grace period.";
    let mut en_body = filler(&en_pool, 20_000);
    en_body.push_str(en_needle);
    en_body.push(' ');
    en_body.push_str(&filler(&en_pool, 6_000));
    let en_turn = turn(100, "Ops sync", en_body);
    let en_id = en_turn.id.clone();
    turns.push(en_turn);

    let ja_pool = [
        "今日は会議でビルドの進み具合について話し合いました。",
        "テスト環境のメモリ不足について質問がありました。",
        "リリースノートの下書きにはまだ画像がありません。",
        "統合テストが不安定な件をもう一度確認しました。",
    ];
    let ja_needle = "結論：データベースのバックアップは毎週金曜日の深夜に暗号化し、別のリージョンに保管することに決定した。";
    let mut ja_body = filler(&ja_pool, 5_000);
    ja_body.push_str(ja_needle);
    let ja_turn = turn(200, "定例会議", ja_body);
    let ja_id = ja_turn.id.clone();
    turns.push(ja_turn);
    let item_count = turns.len();

    store.index_raw_turns(&turns, false).unwrap();
    let report = store.embed_missing_report(VALID_SCOPES, 32).unwrap();
    println!("model={model} floor={floor:.3} report={report:?}");
    assert_eq!(report.failed, 0, "{report:?}");
    assert_eq!(report.embedded, item_count, "{report:?}");
    assert!(
        report.chunks > item_count,
        "long turns must be chunked: {report:?}"
    );

    let queries = [
        (
            "en",
            "how often do we change the signing keys and when is the old one disabled",
            &en_id,
        ),
        ("ja", "バックアップの保存方針はどう決まりましたか", &ja_id),
    ];
    println!("{:<4} {:<5} {:<12} item", "q", "rank", "similarity");
    for (label, q, want) in queries {
        let hits = store
            .search(
                q,
                SearchOpts {
                    caller_agent: Some("alpha"),
                    mode: "semantic",
                    limit: 5,
                    ..Default::default()
                },
            )
            .unwrap();
        for (rank, h) in hits.iter().enumerate() {
            let sim = h.vec_similarity.unwrap_or(f64::NAN);
            println!("{label:<4} {:<5} {sim:<12.4} {}", rank + 1, h.item_id);
            assert!(
                sim >= floor as f64 - 1e-4,
                "similarity {sim} below effective floor {floor}"
            );
        }
        assert!(!hits.is_empty(), "{label}: no semantic hits above {floor}");
        assert_eq!(
            &hits[0].item_id, want,
            "{label}: needle turn must rank first"
        );
    }
}

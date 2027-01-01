use std::fs;
use std::path::PathBuf;

use kiroku::config::ChronicleConfig;
use kiroku::setup::{
    PROTOCOL_MARKER_BEGIN, PROTOCOL_MARKER_END, canonical_protocol_block, run_install_mcp_full,
    run_sync_harnesses_in_home,
};
use kiroku::storage::ChronicleStore;
use serde_json::json;

fn make_store(data_dir: PathBuf) -> (ChronicleConfig, ChronicleStore) {
    let cfg = ChronicleConfig::for_test(data_dir);
    let store = ChronicleStore::open(cfg.clone()).unwrap();
    (cfg, store)
}

#[test]
fn test_v1413_canonical_protocol_block_is_hook_aware_and_zero_cold_thinking() {
    let block = canonical_protocol_block();
    assert!(
        block.contains("[KIROKU SESSION START]"),
        "protocol block must teach agents to recognize pre-injected SessionStart memory: {block}"
    );
    assert!(
        block.contains("do **NOT** redundantly re-call `kiroku_boot()` for Stage 1"),
        "protocol block must prevent redundant Stage 1 MCP round-trips when hook already booted: {block}"
    );
    assert!(
        block.contains("ZERO COLD THINKING"),
        "protocol block must reinforce zero cold thinking on cold Turn-1 / post-compaction: {block}"
    );
    assert!(
        block.contains("stage=\"context\""),
        "protocol block must preserve Stage 2 escalation guidance: {block}"
    );
}

#[test]
fn test_v1413_sync_harnesses_auto_wires_and_preserves_warm_boot_hooks_and_plugins() {
    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().join("store_a");
    let (cfg, _store) = make_store(data_dir.clone());
    let home = td.path().join("home");

    // 1. Claude Code configured with Kiroku (no hooks yet)
    let claude_settings = home.join(".claude/settings.json");
    fs::create_dir_all(claude_settings.parent().unwrap()).unwrap();
    fs::write(
        &claude_settings,
        serde_json::to_string_pretty(&json!({
            "permissions": { "allow": ["mcp__kiroku__*"] }
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        home.join(".claude.json"),
        serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "kiroku": {
                    "command": "kiroku",
                    "args": ["mcp"],
                    "env": { "KIROKU_DATA_DIR": data_dir.to_string_lossy() }
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // 2. Antigravity configured with Kiroku (no hooks.json yet)
    let agy_cfg_dir = home.join(".gemini/config");
    fs::create_dir_all(&agy_cfg_dir).unwrap();
    fs::write(
        agy_cfg_dir.join("mcp_config.json"),
        serde_json::to_string_pretty(&json!({
            "mcpServers": {
                "kiroku": {
                    "command": "kiroku",
                    "args": ["mcp"],
                    "env": { "KIROKU_DATA_DIR": data_dir.to_string_lossy() }
                }
            }
        }))
        .unwrap(),
    )
    .unwrap();

    // 3. Grok Build configured with Kiroku (no SubagentStart hook yet)
    let grok_cfg = home.join(".grok/config.toml");
    fs::create_dir_all(grok_cfg.parent().unwrap()).unwrap();
    fs::write(
        &grok_cfg,
        format!(
            "[mcp_servers.kiroku]\ncommand = \"kiroku\"\nargs = [\"mcp\"]\n\n[mcp_servers.kiroku.env]\nKIROKU_DATA_DIR = {:?}\n",
            data_dir.to_string_lossy()
        ),
    )
    .unwrap();

    // 4. OpenCode configured with Kiroku (no plugin installed yet)
    let oc_dir = home.join(".config/opencode");
    fs::create_dir_all(&oc_dir).unwrap();
    fs::write(
        oc_dir.join("opencode.jsonc"),
        format!(
            "{{\n  \"mcp\": {{\n    \"kiroku\": {{\n      \"environment\": {{ \"KIROKU_DATA_DIR\": {:?} }}\n    }}\n  }}\n}}\n",
            data_dir.to_string_lossy()
        ),
    )
    .unwrap();

    // 5. Pi & OMP configured with Kiroku (no extensions installed yet)
    for rel in [".pi/agent", ".omp/agent"] {
        let dir = home.join(rel);
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("mcp.json"),
            serde_json::to_string_pretty(&json!({
                "mcpServers": {
                    "kiroku": {
                        "command": "kiroku",
                        "args": ["mcp"],
                        "env": { "KIROKU_DATA_DIR": data_dir.to_string_lossy() }
                    }
                }
            }))
            .unwrap(),
        )
        .unwrap();
    }

    // 6. Fenced AGENTS.md with stale pre-1.4.13 protocol block
    let agents_md = oc_dir.join("AGENTS.md");
    fs::write(
        &agents_md,
        format!("# Custom Rules\n{PROTOCOL_MARKER_BEGIN}\nold block\n{PROTOCOL_MARKER_END}\n"),
    )
    .unwrap();

    // Dry-run detects all 8 outdated targets without mutating disk
    let dry = run_sync_harnesses_in_home(&cfg, &home, false, false, false).unwrap();
    assert_eq!(dry["applied"], false);
    assert_eq!(dry["outdated_count"], 8, "dry={dry:#?}");
    assert!(!agy_cfg_dir.join("hooks.json").exists());
    assert!(!oc_dir.join("plugins/kiroku/index.js").exists());
    assert!(!home.join(".pi/agent/extensions/kiroku/index.js").exists());
    assert!(!home.join(".omp/agent/extensions/kiroku/index.js").exists());

    // Apply installs all warm-boot hooks, OpenCode/Pi/OMP plugins, and refreshes AGENTS.md
    let applied = run_sync_harnesses_in_home(&cfg, &home, true, false, false).unwrap();
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["updated_count"], 8, "applied={applied:#?}");
    assert_eq!(applied["outdated_count"], 0, "applied={applied:#?}");

    let claude_doc: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&claude_settings).unwrap()).unwrap();
    let ss = claude_doc["hooks"]["SessionStart"].as_array().unwrap();
    assert!(ss.iter().any(|g| g["matcher"] == "compact"));
    assert!(ss.iter().any(|g| g["matcher"] == "startup"));

    let agy_doc: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(agy_cfg_dir.join("hooks.json")).unwrap()).unwrap();
    assert!(
        agy_doc["kiroku-session-start"]["SessionStart"][0]["command"]
            .as_str()
            .unwrap()
            .contains("hook session-start --harness agy")
    );

    let grok_after = fs::read_to_string(&grok_cfg).unwrap();
    assert!(grok_after.contains("[[hooks.SubagentStart]]"));
    assert!(grok_after.contains("hook session-start --harness grok"));

    assert!(oc_dir.join("plugins/kiroku/index.js").is_file());
    assert!(oc_dir.join("plugins/kiroku/config.json").is_file());
    assert!(home.join(".pi/agent/extensions/kiroku/index.js").is_file());
    assert!(home.join(".omp/agent/extensions/kiroku/index.js").is_file());

    let agents_after = fs::read_to_string(&agents_md).unwrap();
    assert!(agents_after.starts_with("# Custom Rules\n"));
    assert!(agents_after.contains("[KIROKU SESSION START]"));

    // Idempotent second dry-run reports 0 outdated, 8 up_to_date
    let post = run_sync_harnesses_in_home(&cfg, &home, false, false, false).unwrap();
    assert_eq!(post["outdated_count"], 0, "post={post:#?}");
    assert_eq!(post["up_to_date_count"], 8, "post={post:#?}");

    // Locally customizing OpenCode plugin index.js is preserved as `customized` (never clobbered)
    let custom_js = "// my custom opencode plugin tweak\n";
    fs::write(oc_dir.join("plugins/kiroku/index.js"), custom_js).unwrap();
    let after_custom = run_sync_harnesses_in_home(&cfg, &home, true, false, false).unwrap();
    let oc_target = after_custom["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["kind"] == "opencode_plugin")
        .unwrap();
    assert_eq!(oc_target["status"], "customized");
    assert_eq!(
        fs::read_to_string(oc_dir.join("plugins/kiroku/index.js")).unwrap(),
        custom_js
    );

    // Syncing from a DIFFERENT store (store_b) must preserve store_a's hooks as customized / untouched
    let store_b_dir = td.path().join("store_b");
    let (cfg_b, _store_b) = make_store(store_b_dir);
    let sync_b = run_sync_harnesses_in_home(&cfg_b, &home, true, false, false).unwrap();
    for kind in [
        "post_compact_hook",
        "session_start_hook",
        "subagent_start_hook",
    ] {
        let matching: Vec<_> = sync_b["targets"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|t| t["kind"] == kind)
            .collect();
        assert!(
            !matching.is_empty(),
            "expected target {kind} in {sync_b:#?}"
        );
        for t in matching {
            assert_eq!(
                t["status"], "customized",
                "store_b must preserve store_a's {kind}: {t:#?}"
            );
        }
    }
}

#[test]
fn test_v1413_install_mcp_dry_run_surfaces_session_start_hooks_and_plugin_hints() {
    let td = tempfile::tempdir().unwrap();
    let (cfg, _store) = make_store(td.path().join("data"));
    let res = run_install_mcp_full(&cfg, "all", "neon", false, None, None, false).unwrap();
    let harnesses = &res["harnesses"];
    assert!(
        harnesses["claude"]["session_start_hook"]["command"]
            .as_str()
            .unwrap()
            .contains("hook session-start --harness claude"),
        "claude install-mcp must surface session_start_hook: {}",
        harnesses["claude"]
    );
    assert!(
        harnesses["antigravity"]["session_start_hook"]["command"]
            .as_str()
            .unwrap()
            .contains("hook session-start --harness agy"),
        "antigravity install-mcp must surface session_start_hook: {}",
        harnesses["antigravity"]
    );
    assert!(
        harnesses["opencode"]["warm_boot_hint"]
            .as_str()
            .unwrap()
            .contains("install-opencode-plugin")
    );
    assert!(
        harnesses["pi"]["warm_boot_hint"]
            .as_str()
            .unwrap()
            .contains("install-pi-plugin")
    );
}

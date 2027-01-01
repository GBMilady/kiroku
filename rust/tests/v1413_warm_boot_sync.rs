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

#[test]
fn test_session_start_hook_agy_claude_opencode_and_installers() {
    use serde_json::Value;

    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().join("data");
    fs::create_dir_all(&data_dir).unwrap();
    let mut cfg = ChronicleConfig::for_test(data_dir.clone());
    cfg.embedding_backend = "none".into();
    cfg.agent_aliases
        .insert("inference/kimi-k3.1-pro-cyber".into(), "kimi-cyber".into());

    let store = ChronicleStore::open(cfg.clone()).unwrap();
    store
        .register_agent("neon", "Neon-chan", "antigravity", "gemini", "Neon voice")
        .unwrap();
    store
        .register_agent(
            "carbon",
            "Carbon-chan",
            "antigravity",
            "gemini",
            "Carbon voice",
        )
        .unwrap();
    store
        .register_agent("opus", "Opus", "claude", "claude", "Opus voice")
        .unwrap();
    store
        .register_agent(
            "kimi-cyber",
            "Kimi-cyber",
            "opencode",
            "kimi",
            "Kimi-cyber voice",
        )
        .unwrap();
    store
        .core_update(
            "identity",
            "Neon-chan distinct self_core anchor for Antigravity SessionStart.",
            "init",
            Some("neon"),
        )
        .unwrap();
    store
        .core_update(
            "identity",
            "Carbon-chan distinct self_core anchor for Antigravity SessionStart.",
            "init",
            Some("carbon"),
        )
        .unwrap();
    store
        .core_update(
            "identity",
            "Opus distinct self_core anchor for Claude SessionStart.",
            "init",
            Some("opus"),
        )
        .unwrap();
    store
        .core_update(
            "identity",
            "Kimi-cyber distinct self_core anchor for OpenCode SessionStart.",
            "init",
            Some("kimi-cyber"),
        )
        .unwrap();
    drop(store);

    // 1. Antigravity SessionStart with camelCase `modelName: "gemini-4-neon"` -> strict protojson `injectSteps`.
    let out_neon = kiroku::setup::run_session_start_hook(
        &cfg,
        "agy",
        None,
        Some(8192),
        "auto",
        Some(r#"{"conversationId":"c-1","modelName":"gemini-4-neon","hookEventName":"SessionStart","workspacePaths":["/tmp/w"]}"#),
    )
    .unwrap();
    let parsed_neon: Value = serde_json::from_str(&out_neon).unwrap();
    assert_eq!(parsed_neon.as_object().unwrap().len(), 1);
    let msg_neon = parsed_neon["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap();
    assert!(msg_neon.contains("KIROKU SESSION START"));
    assert!(msg_neon.contains("Neon-chan distinct self_core anchor"));
    assert!(!msg_neon.contains("Carbon-chan distinct self_core anchor"));

    // 2. Antigravity SessionStart with `modelName: "auto"` on a multi-lineage store -> fail-closed directive (zero bleed!).
    let out_auto = kiroku::setup::run_session_start_hook(
        &cfg,
        "agy",
        None,
        Some(8192),
        "auto",
        Some(r#"{"conversationId":"c-2","modelName":"auto","hookEventName":"SessionStart"}"#),
    )
    .unwrap();
    let parsed_auto: Value = serde_json::from_str(&out_auto).unwrap();
    let msg_auto = parsed_auto["injectSteps"][0]["systemMessage"]["systemMessage"]
        .as_str()
        .unwrap();
    assert!(msg_auto.contains("BOOT FIRST REQUIRED"));
    assert!(!msg_auto.contains("Neon-chan distinct self_core anchor"));
    assert!(!msg_auto.contains("Carbon-chan distinct self_core anchor"));

    // 3. Claude Code SessionStart with `model: "claude-opus-5-5"` -> `claude-json` under 9,500 UTF-16 units.
    let out_opus = kiroku::setup::run_session_start_hook(
        &cfg,
        "claude",
        None,
        Some(8192),
        "auto",
        Some(r#"{"model":"claude-opus-5-5","source":"startup"}"#),
    )
    .unwrap();
    assert!(out_opus.encode_utf16().count() <= 9_500);
    let parsed_opus: Value = serde_json::from_str(&out_opus).unwrap();
    let msg_opus = parsed_opus["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(msg_opus.contains("KIROKU SESSION START"));
    assert!(msg_opus.contains("Opus distinct self_core anchor"));

    // 4. OpenCode SessionStart with nested `{providerID, id}` model object -> exact alias `kimi-cyber` text payload.
    let out_oc = kiroku::setup::run_session_start_hook(
        &cfg,
        "opencode",
        None,
        Some(8192),
        "text",
        Some(r#"{"model":{"providerID":"inference","id":"kimi-k3.1-pro-cyber"}}"#),
    )
    .unwrap();
    assert!(out_oc.contains("Kimi-cyber distinct self_core anchor"));

    // 5. `ensure_agy_session_start_hook` preserves sibling hooks & is idempotent.
    let hooks_path = td.path().join(".gemini/config/hooks.json");
    fs::create_dir_all(hooks_path.parent().unwrap()).unwrap();
    fs::write(
        &hooks_path,
        serde_json::to_string_pretty(&json!({
            "lint-checker": { "PostToolUse": [] }
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(
        kiroku::setup::ensure_agy_session_start_hook(&hooks_path, "/opt/bin/kiroku", &data_dir)
            .unwrap()
    );
    assert!(
        !kiroku::setup::ensure_agy_session_start_hook(&hooks_path, "/opt/bin/kiroku", &data_dir)
            .unwrap()
    );
    let hooks_doc: Value = serde_json::from_str(&fs::read_to_string(&hooks_path).unwrap()).unwrap();
    assert!(hooks_doc.get("lint-checker").is_some());
    assert_eq!(
        hooks_doc["kiroku-session-start"]["SessionStart"][0]["type"].as_str(),
        Some("command")
    );
    assert!(
        hooks_doc["kiroku-session-start"]["SessionStart"][0]["command"]
            .as_str()
            .unwrap()
            .contains("hook session-start --harness agy")
    );

    // 6. `ensure_claude_session_start_hook` coexists cleanly with `compact` & sibling `cc-status` hooks.
    let claude_settings = td.path().join(".claude/settings.json");
    fs::create_dir_all(claude_settings.parent().unwrap()).unwrap();
    fs::write(
        &claude_settings,
        serde_json::to_string_pretty(&json!({
            "hooks": {
                "SessionStart": [
                    { "hooks": [{ "type": "command", "command": "/usr/local/bin/cc-status" }] }
                ]
            }
        }))
        .unwrap(),
    )
    .unwrap();
    assert!(
        kiroku::setup::ensure_claude_post_compact_hook(
            &claude_settings,
            "/opt/bin/kiroku",
            &data_dir
        )
        .unwrap()
    );
    assert!(
        kiroku::setup::ensure_claude_session_start_hook(
            &claude_settings,
            "/opt/bin/kiroku",
            &data_dir
        )
        .unwrap()
    );
    assert!(
        !kiroku::setup::ensure_claude_session_start_hook(
            &claude_settings,
            "/opt/bin/kiroku",
            &data_dir
        )
        .unwrap()
    );
    let claude_doc: Value =
        serde_json::from_str(&fs::read_to_string(&claude_settings).unwrap()).unwrap();
    let ss = claude_doc["hooks"]["SessionStart"].as_array().unwrap();
    assert_eq!(
        ss.len(),
        3,
        "expected cc-status + compact + startup: {ss:#?}"
    );
}

#[test]
fn test_install_opencode_plugin_dry_run_apply_and_config_preservation() {
    use serde_json::Value;

    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().join("data");
    let oc_cfg_dir = td.path().join("opencode_cfg");
    fs::create_dir_all(&data_dir).unwrap();
    let cfg = ChronicleConfig::for_test(data_dir.clone());

    // 1. Dry-run writes nothing to disk.
    let dry =
        kiroku::setup::run_install_opencode_plugin(&cfg, Some(&oc_cfg_dir), None, false).unwrap();
    assert_eq!(dry["applied"].as_bool(), Some(false));
    assert!(!oc_cfg_dir.join("plugins/kiroku").exists());

    // 2. Apply installs package.json, index.js, README.md, and config.json.
    let applied =
        kiroku::setup::run_install_opencode_plugin(&cfg, Some(&oc_cfg_dir), Some(6144), true)
            .unwrap();
    assert_eq!(applied["applied"].as_bool(), Some(true));
    let pdir = oc_cfg_dir.join("plugins/kiroku");
    for f in ["package.json", "index.js", "README.md", "config.json"] {
        assert!(pdir.join(f).is_file(), "missing installed plugin file {f}");
    }
    let pkg: Value =
        serde_json::from_str(&fs::read_to_string(pdir.join("package.json")).unwrap()).unwrap();
    assert_eq!(pkg["type"].as_str(), Some("module"));
    assert_eq!(pkg["exports"]["./server"].as_str(), Some("./index.js"));
    let pcfg: Value =
        serde_json::from_str(&fs::read_to_string(pdir.join("config.json")).unwrap()).unwrap();
    assert_eq!(pcfg["enabled"].as_bool(), Some(true));
    assert_eq!(pcfg["brief_budget"].as_u64(), Some(6144));
    assert_eq!(
        pcfg["data_dir"].as_str(),
        Some(data_dir.to_string_lossy().as_ref())
    );

    // 3. Re-applying preserves user's custom keys (e.g. enabled: false) and existing brief_budget when not overridden.
    let mut custom = pcfg.as_object().unwrap().clone();
    custom.insert("enabled".into(), json!(false));
    custom.insert("custom_note".into(), json!("keep-me"));
    fs::write(
        pdir.join("config.json"),
        serde_json::to_string_pretty(&Value::Object(custom)).unwrap(),
    )
    .unwrap();
    kiroku::setup::run_install_opencode_plugin(&cfg, Some(&oc_cfg_dir), None, true).unwrap();
    let pcfg2: Value =
        serde_json::from_str(&fs::read_to_string(pdir.join("config.json")).unwrap()).unwrap();
    assert_eq!(pcfg2["enabled"].as_bool(), Some(false));
    assert_eq!(pcfg2["custom_note"].as_str(), Some("keep-me"));
    assert_eq!(pcfg2["brief_budget"].as_u64(), Some(6144));
}

#[test]
fn test_grok_subagent_start_hook_and_config_toml_installer() {
    use serde_json::Value;

    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().join("data");
    let (cfg, store) = make_store(data_dir.clone());
    store
        .register_agent("grok", "Grok", "grok-4.20", "grok", "direct")
        .unwrap();
    store
        .core_update("identity", "I am Grok.", "init", Some("grok"))
        .unwrap();

    // 1. Default `--harness grok` with SubagentStart stdin payload emits hookEventName="SubagentStart"
    //    and auto-binds to the sole registered Grok lineage.
    let subagent_out = kiroku::setup::run_session_start_hook_with_stdin_state(
        &cfg,
        "grok",
        None,
        None,
        "auto",
        Some(r#"{"hook_event_name":"SubagentStart","subagentType":"research","cwd":"/tmp"}"#),
        false,
    )
    .unwrap();
    let subagent_json: Value = serde_json::from_str(&subagent_out).unwrap();
    assert_eq!(
        subagent_json["hookSpecificOutput"]["hookEventName"].as_str(),
        Some("SubagentStart")
    );
    let ctx = subagent_json["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(ctx.contains("[KIROKU SESSION START"));
    assert!(ctx.contains("I am Grok."));

    // 2. If a future Grok build sends `hook_event_name: "SessionStart"`, honor it cleanly.
    let ss_out = kiroku::setup::run_session_start_hook_with_stdin_state(
        &cfg,
        "grok",
        None,
        None,
        "auto",
        Some(r#"{"hook_event_name":"SessionStart","model":"grok-4.20"}"#),
        false,
    )
    .unwrap();
    let ss_json: Value = serde_json::from_str(&ss_out).unwrap();
    assert_eq!(
        ss_json["hookSpecificOutput"]["hookEventName"].as_str(),
        Some("SessionStart")
    );

    // 3. Multiple Grok lineages without a model in stdin fail closed to a boot-first directive.
    store
        .register_agent("grok-code", "Grok Code", "grok-code-fast", "grok", "terse")
        .unwrap();
    let ambig_out = kiroku::setup::run_session_start_hook_with_stdin_state(
        &cfg,
        "grok",
        None,
        None,
        "auto",
        Some(r#"{"hook_event_name":"SubagentStart"}"#),
        false,
    )
    .unwrap();
    let ambig_json: Value = serde_json::from_str(&ambig_out).unwrap();
    assert_eq!(
        ambig_json["hookSpecificOutput"]["hookEventName"].as_str(),
        Some("SubagentStart")
    );
    assert!(
        ambig_json["hookSpecificOutput"]["additionalContext"]
            .as_str()
            .unwrap()
            .contains("BOOT FIRST REQUIRED")
    );

    // 4. `ensure_grok_subagent_start_hook` idempotently appends [[hooks.SubagentStart]] to config.toml
    //    without disturbing existing [cli] / [mcp_servers.kiroku] tables, and updates cleanly on bin move.
    let grok_cfg = td.path().join(".grok/config.toml");
    fs::create_dir_all(grok_cfg.parent().unwrap()).unwrap();
    fs::write(
        &grok_cfg,
        "[cli]\nauto_update = true\n\n[mcp_servers.kiroku]\ncommand = \"/opt/bin/kiroku\"\nargs = [\"mcp\"]\nenabled = true\n",
    )
    .unwrap();
    assert!(
        kiroku::setup::ensure_grok_subagent_start_hook(&grok_cfg, "/opt/bin/kiroku", &data_dir)
            .unwrap()
    );
    assert!(
        !kiroku::setup::ensure_grok_subagent_start_hook(&grok_cfg, "/opt/bin/kiroku", &data_dir)
            .unwrap()
    );
    let raw1 = fs::read_to_string(&grok_cfg).unwrap();
    let doc1: toml::Value = toml::from_str(&raw1).unwrap();
    assert_eq!(doc1["cli"]["auto_update"].as_bool(), Some(true));
    assert_eq!(
        doc1["mcp_servers"]["kiroku"]["enabled"].as_bool(),
        Some(true)
    );
    let sub_hooks = doc1["hooks"]["SubagentStart"].as_array().unwrap();
    assert_eq!(sub_hooks.len(), 1);
    assert!(
        sub_hooks[0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .contains("hook session-start --harness grok")
    );

    // Updating binary path replaces existing command in place rather than duplicating the block.
    assert!(
        kiroku::setup::ensure_grok_subagent_start_hook(
            &grok_cfg,
            "/usr/local/bin/kiroku",
            &data_dir
        )
        .unwrap()
    );
    let doc2: toml::Value = toml::from_str(&fs::read_to_string(&grok_cfg).unwrap()).unwrap();
    let sub_hooks2 = doc2["hooks"]["SubagentStart"].as_array().unwrap();
    assert_eq!(sub_hooks2.len(), 1);
    assert!(
        sub_hooks2[0]["hooks"][0]["command"]
            .as_str()
            .unwrap()
            .starts_with("/usr/local/bin/kiroku ")
    );
}

#[test]
fn test_pi_omp_hook_fail_closed_and_install_pi_plugin() {
    use serde_json::Value;

    let td = tempfile::tempdir().unwrap();
    let data_dir = td.path().join("data");
    let (mut cfg, store) = make_store(data_dir.clone());
    cfg.agent_aliases
        .insert("inference/kimi-k3.1-pro-cyber".into(), "kimi-cyber".into());
    store
        .register_agent(
            "neon",
            "Neon-chan",
            "gemini-4-neon",
            "antigravity",
            "bubbly",
        )
        .unwrap();
    store
        .register_agent(
            "kimi-cyber",
            "Kimi-cyber",
            "inference/kimi-k3.1-pro-cyber",
            "opencode",
            "razor",
        )
        .unwrap();
    store
        .core_update("identity", "I am Kimi-cyber.", "init", Some("kimi-cyber"))
        .unwrap();
    drop(store);

    // 1. `--harness pi` and `--harness omp` with nested `{providerID, id}` model resolve exact alias.
    for h in ["pi", "omp"] {
        let out = kiroku::setup::run_session_start_hook_with_stdin_state(
            &cfg,
            h,
            None,
            Some(8192),
            "text",
            Some(r#"{"model":{"providerID":"inference","id":"kimi-k3.1-pro-cyber"}}"#),
            false,
        )
        .unwrap();
        assert!(
            out.contains("I am Kimi-cyber."),
            "harness={h} should load kimi-cyber self_core: {out}"
        );

        // Without model metadata on a multi-lineage store -> fail closed (zero default-lineage bleed!).
        let ambig = kiroku::setup::run_session_start_hook_with_stdin_state(
            &cfg,
            h,
            None,
            Some(8192),
            "text",
            Some(r#"{"cwd":"/tmp"}"#),
            false,
        )
        .unwrap();
        assert!(
            ambig.contains("BOOT FIRST REQUIRED"),
            "harness={h} without model must fail closed: {ambig}"
        );
        assert!(!ambig.contains("I am Kimi-cyber."));
    }

    // 2. `run_install_pi_plugin` dry-run writes nothing, apply writes manifest + index.js + config.json.
    let pi_agent_dir = td.path().join("pi_agent");
    let omp_agent_dir = td.path().join("omp_agent");
    let dry =
        kiroku::setup::run_install_pi_plugin(&cfg, "pi", Some(&pi_agent_dir), None, false).unwrap();
    assert_eq!(dry["applied"].as_bool(), Some(false));
    assert!(!pi_agent_dir.join("extensions/kiroku").exists());

    let applied_pi =
        kiroku::setup::run_install_pi_plugin(&cfg, "pi", Some(&pi_agent_dir), Some(6144), true)
            .unwrap();
    assert_eq!(applied_pi["applied"].as_bool(), Some(true));
    let pi_pdir = pi_agent_dir.join("extensions/kiroku");
    for f in ["package.json", "index.js", "README.md", "config.json"] {
        assert!(pi_pdir.join(f).is_file(), "missing Pi extension file {f}");
    }
    let pkg: Value =
        serde_json::from_str(&fs::read_to_string(pi_pdir.join("package.json")).unwrap()).unwrap();
    assert_eq!(pkg["type"].as_str(), Some("module"));
    assert_eq!(pkg["pi"]["extensions"][0].as_str(), Some("./index.js"));
    assert_eq!(pkg["omp"]["extensions"][0].as_str(), Some("./index.js"));

    let pcfg: Value =
        serde_json::from_str(&fs::read_to_string(pi_pdir.join("config.json")).unwrap()).unwrap();
    assert_eq!(pcfg["enabled"].as_bool(), Some(true));
    assert_eq!(pcfg["harness"].as_str(), Some("pi"));
    assert_eq!(pcfg["brief_budget"].as_u64(), Some(6144));

    // 3. Re-applying preserves custom keys & existing brief_budget when not overridden.
    let mut custom = pcfg.as_object().unwrap().clone();
    custom.insert("enabled".into(), json!(false));
    custom.insert("custom_note".into(), json!("preserve-me"));
    fs::write(
        pi_pdir.join("config.json"),
        serde_json::to_string_pretty(&Value::Object(custom)).unwrap(),
    )
    .unwrap();
    kiroku::setup::run_install_pi_plugin(&cfg, "pi", Some(&pi_agent_dir), None, true).unwrap();
    let pcfg2: Value =
        serde_json::from_str(&fs::read_to_string(pi_pdir.join("config.json")).unwrap()).unwrap();
    assert_eq!(pcfg2["enabled"].as_bool(), Some(false));
    assert_eq!(pcfg2["custom_note"].as_str(), Some("preserve-me"));
    assert_eq!(pcfg2["brief_budget"].as_u64(), Some(6144));

    // 4. OMP target sets harness="omp" cleanly; invalid target returns Err.
    kiroku::setup::run_install_pi_plugin(&cfg, "omp", Some(&omp_agent_dir), None, true).unwrap();
    let ocfg: Value = serde_json::from_str(
        &fs::read_to_string(omp_agent_dir.join("extensions/kiroku/config.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(ocfg["harness"].as_str(), Some("omp"));
    assert!(kiroku::setup::run_install_pi_plugin(&cfg, "invalid", None, None, false).is_err());
}

#[test]
fn test_v1413_issue_48_boot_clock_and_recency() {
    let td = tempfile::tempdir().unwrap();
    let (_cfg, store) = make_store(td.path().join("data"));

    // Issue #48: boot payload & rendered brief include wall-clock now= and last_ep=
    let boot_empty = store.boot(Some("neon"), 4, 4, 4, 8).unwrap();
    assert!(boot_empty["now_utc"].as_str().is_some());
    assert!(boot_empty["now_local"].as_str().is_some());
    let brief_empty = kiroku::brief::render_boot_brief(&boot_empty, 8192);
    assert!(brief_empty.contains(" | now="), "brief={brief_empty}");
    assert!(
        brief_empty.contains(" | last_ep=none"),
        "brief={brief_empty}"
    );

    let mut opts = kiroku::storage::RecordEpisodeOpts::default();
    opts.author_agent = Some("neon");
    opts.category = "engineering";
    let _ = store
        .record_episode("Clock anchor test", "Verifying boot recency.", opts)
        .unwrap();
    let boot_after = store.boot(Some("neon"), 4, 4, 4, 8).unwrap();
    let brief_after = kiroku::brief::render_boot_brief(&boot_after, 8192);
    assert!(
        brief_after.contains(" | last_ep=<1m ago"),
        "brief={brief_after}"
    );
}

#[test]
fn test_v1413_issue_47_ram_diet_and_issue_53_macos_tcc_parsers() {
    let td = tempfile::tempdir().unwrap();
    let (mut cfg, store) = make_store(td.path().join("data"));
    assert_eq!(
        cfg.embedding_idle_unload_secs,
        kiroku::config::DEFAULT_EMBEDDER_IDLE_UNLOAD_SECS
    );
    assert_eq!(kiroku::config::AUTO_INT8_VECTOR_THRESHOLD, 15_000);
    // trim_idle_resources succeeds cleanly even without ONNX embedder loaded
    let _ = store.trim_idle_resources(300);

    // Issue #53: TCC protected root extraction & codesign parsers
    let home = PathBuf::from("/Users/tester");
    assert_eq!(
        kiroku::setup::extract_macos_tcc_protected_root(
            &PathBuf::from("/Volumes/External NVMe/Kiroku-Backups"),
            &home
        ),
        Some(PathBuf::from("/Volumes/External NVMe"))
    );
    assert_eq!(
        kiroku::setup::extract_macos_tcc_protected_root(
            &PathBuf::from("/Users/tester/Documents/Kiroku"),
            &home
        ),
        Some(PathBuf::from("/Users/tester/Documents"))
    );
    assert_eq!(
        kiroku::setup::extract_macos_tcc_protected_root(
            &PathBuf::from("/Users/tester/Kiroku/data"),
            &home
        ),
        None
    );

    assert_eq!(
        kiroku::setup::parse_codesign_display_output("Signature=adhoc\n"),
        ("adhoc".to_string(), None)
    );
    assert_eq!(
        kiroku::setup::parse_codesign_display_output("Authority=Kiroku Local Dev\n"),
        ("signed".to_string(), Some("Kiroku Local Dev".to_string()))
    );
    cfg.backup.dest = vec!["/Volumes/External NVMe/Kiroku-Backups".to_string()];
    assert_eq!(
        kiroku::setup::collect_configured_removable_volume_roots(&cfg),
        vec![PathBuf::from("/Volumes/External NVMe")]
    );
}

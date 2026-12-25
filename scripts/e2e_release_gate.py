#!/usr/bin/env python3
"""Black-box End-to-End (E2E) Release Gate for Kiroku.

Runs automatically in `.github/workflows/release.yml` on `v*` version tags
(and locally before tagging) against the actual compiled `kiroku` binary in a
completely isolated temporary directory — never mutating any live user store.

Exercises:
  1. CLI `init --skip-model`, `doctor`, `verify`
  2. Live shared daemon (`kiroku daemon --http`) + Unix socket / HTTP health
  3. Real stdio MCP JSON-RPC 2.0 round-trip (`kiroku mcp` -> live daemon)
  4. Real Streamable HTTP MCP (`401` auth rejection, Bearer session, `budget=49152`)
     + `kiroku mcp --remote` stdio-to-HTTP bridge round-trip
  5. Hermes split-use multi-profile `--apply` guard + per-profile ctx auto-budgeting
  6. Real headless `kiroku sleep` subprocess spawn with a mock `hermes` binary
  7. Epistemic integrity `verify` + `backup` + clean daemon shutdown
  8. Optional `--real-db <chronicle.db>` Layer 4 real-workload staging latency gate
"""

import argparse
import json
import os
import re
import shutil
import signal
import socket
import sqlite3
import stat
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path


def pick_free_port():
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def run_cli(bin_path, data_dir, args, env=None, timeout=30):
    t0 = time.perf_counter()
    p = subprocess.run(
        [str(bin_path), "--data-dir", str(data_dir)] + args,
        capture_output=True,
        text=True,
        env=env,
        timeout=timeout,
    )
    dt_ms = (time.perf_counter() - t0) * 1000.0
    if p.returncode != 0:
        raise AssertionError(
            f"CLI failed (rc={p.returncode}): {' '.join(args)}\nSTDOUT:\n{p.stdout[:800]}\nSTDERR:\n{p.stderr[:800]}"
        )
    return p.stdout, dt_ms


def mcp_stdio_exchange(bin_path, data_dir, args, env, messages):
    """Send newline-delimited JSON-RPC messages over stdio and collect responses."""
    proc = subprocess.Popen(
        [str(bin_path), "--data-dir", str(data_dir)] + args,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        env=env,
    )
    payload = "\n".join(json.dumps(m) for m in messages) + "\n"
    out, err = proc.communicate(payload, timeout=30)
    if proc.returncode != 0:
        raise AssertionError(f"MCP stdio exited {proc.returncode}: {err[:600]}")
    responses = []
    for line in out.splitlines():
        line = line.strip()
        if not line:
            continue
        responses.append(json.loads(line))
    return responses


def http_post_json(url, body, headers=None):
    data = json.dumps(body).encode("utf-8")
    hdrs = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
    }
    if headers:
        hdrs.update(headers)
    req = urllib.request.Request(url, data=data, headers=hdrs, method="POST")
    try:
        with urllib.request.urlopen(req, timeout=15) as resp:
            raw = resp.read().decode("utf-8", errors="replace")
            return resp.status, dict(resp.headers.items()), raw
    except urllib.error.HTTPError as e:
        raw = e.read().decode("utf-8", errors="replace")
        return e.code, dict(e.headers.items()), raw


def wait_for_daemon(bin_path, data_dir, http_url, env, daemon_proc, daemon_log_path, timeout_s=15.0):
    deadline = time.time() + timeout_s
    health_url = http_url.rsplit("/mcp", 1)[0] + "/health"
    while time.time() < deadline:
        if daemon_proc.poll() is not None:
            log_txt = daemon_log_path.read_text(encoding="utf-8", errors="replace") if daemon_log_path.is_file() else ""
            raise AssertionError(f"Daemon exited early (rc={daemon_proc.returncode}):\n{log_txt[:1000]}")
        try:
            with urllib.request.urlopen(health_url, timeout=2) as resp:
                if resp.status == 200:
                    out, _ = run_cli(bin_path, data_dir, ["doctor"], env=env)
                    doc = json.loads(out)
                    if doc.get("daemon", {}).get("alive") and doc.get("daemon", {}).get("http", {}).get("alive"):
                        return doc
        except Exception:
            pass
        time.sleep(0.25)
    log_txt = daemon_log_path.read_text(encoding="utf-8", errors="replace") if daemon_log_path.is_file() else ""
    raise AssertionError(f"Timed out waiting for live kiroku daemon (socket + HTTP) to become healthy\nLOG:\n{log_txt[:1000]}")


def stop_daemon(proc):
    if proc is None or proc.poll() is not None:
        return
    try:
        if os.name == "nt":
            proc.terminate()
        else:
            proc.send_signal(signal.SIGTERM)
        proc.wait(timeout=8)
    except Exception:
        try:
            proc.kill()
            proc.wait(timeout=5)
        except Exception:
            pass


def run_blackbox_e2e(bin_path):
    bin_path = Path(bin_path).resolve()
    if not bin_path.is_file():
        raise AssertionError(f"Binary not found: {bin_path}")

    ver_out = subprocess.check_output([str(bin_path), "--version"], text=True).strip()
    print(f"[E2E] Target binary: {bin_path} ({ver_out})")

    with tempfile.TemporaryDirectory(prefix="kiroku-e2e-") as td_str:
        td = Path(td_str)
        data_dir = td / "data"
        fake_home = td / "home"
        hermes_home = td / "hermes-home"
        mock_bin = td / "mockbin"
        for d in (data_dir, fake_home, hermes_home, mock_bin):
            d.mkdir(parents=True, exist_ok=True)

        base_env = os.environ.copy()
        base_env["HOME"] = str(fake_home)
        base_env["HERMES_HOME"] = str(hermes_home)
        base_env["KIROKU_AGENT_ID"] = "neon"
        base_env["KIROKU_DATA_DIR"] = str(data_dir)
        base_env["KIROKU_EMBED_BACKEND"] = "hash"
        base_env["KIROKU_UPDATE_CHECK"] = "0"
        base_env["KIROKU_WATCHER_ENABLED"] = "0"

        # 1. init + doctor + verify
        out, dt = run_cli(bin_path, data_dir, ["init", "--skip-model", "--no-watcher"], env=base_env)
        init_res = json.loads(out)
        assert init_res.get("initialized") is True and init_res.get("config_created") is True, f"init failed: {init_res}"
        print(f"[E2E] 1/7 init --skip-model OK ({dt:.1f} ms)")

        # Verify init wrote a valid config.toml, then tailor it for isolated deterministic E2E
        port = pick_free_port()
        bind_addr = f"127.0.0.1:{port}"
        http_url = f"http://{bind_addr}/mcp"

        cfg_path = data_dir / "config.toml"
        assert cfg_path.is_file() and "[http]" in cfg_path.read_text(encoding="utf-8")
        cfg_path.write_text(
            f'''[defaults]
agent_id = "neon"
timezone = "UTC"

[embedder]
backend = "hash"

[watcher]
enabled = false

[updates]
check_enabled = false

[http]
enabled = true
bind = "{bind_addr}"

[sleep]
enabled = true
interval_hours = 12
idle_mins = 1
timeout_secs = 90

[[sleep.agents]]
agent_id = "opus"
harness = "hermes"
model = "claude-sonnet-4"
profile = "coder"
''',
            encoding="utf-8",
        )

        out, _ = run_cli(bin_path, data_dir, ["http-token"], env=base_env)
        http_token = json.loads(out)["token"]
        assert len(http_token) >= 32

        # 2. Spawn live shared daemon (Unix socket + Streamable HTTP)
        daemon_log_path = td / "daemon.log"
        daemon_log = open(daemon_log_path, "w", encoding="utf-8")
        daemon_proc = subprocess.Popen(
            [str(bin_path), "--data-dir", str(data_dir), "daemon", "--http", bind_addr],
            stdout=daemon_log,
            stderr=subprocess.STDOUT,
            env=base_env,
        )
        try:
            doc = wait_for_daemon(bin_path, data_dir, http_url, base_env, daemon_proc, daemon_log_path)
            assert doc["ok"] is True, f"doctor not ok: {doc}"
            print(f"[E2E] 2/7 live daemon healthy (pid={doc['daemon']['pid']}, http={bind_addr})")

            # 3. Real stdio MCP JSON-RPC round-trip through live daemon
            stdio_msgs = [
                {
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "initialize",
                    "params": {
                        "protocolVersion": "2025-03-26",
                        "capabilities": {},
                        "clientInfo": {"name": "kiroku-e2e", "version": "1.0"},
                    },
                },
                {"jsonrpc": "2.0", "method": "notifications/initialized"},
                {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
                {
                    "jsonrpc": "2.0",
                    "id": 3,
                    "method": "tools/call",
                    "params": {
                        "name": "kiroku_record",
                        "arguments": {
                            "author_agent": "neon",
                            "title": "E2E Release Gate Milestone",
                            "narrative": "Verified live daemon Unix socket, stdio MCP, and Streamable HTTP round-trip.",
                            "category": "engineering",
                            "pinned": True,
                        },
                    },
                },
                {
                    "jsonrpc": "2.0",
                    "id": 4,
                    "method": "tools/call",
                    "params": {
                        "name": "kiroku_fact_set",
                        "arguments": {
                            "author_agent": "neon",
                            "subject": "Kiroku",
                            "predicate": "e2e_status",
                            "object": "verified",
                        },
                    },
                },
                {
                    "jsonrpc": "2.0",
                    "id": 5,
                    "method": "tools/call",
                    "params": {
                        "name": "kiroku_boot",
                        "arguments": {"agent_id": "neon", "format": "brief"},
                    },
                },
                {
                    "jsonrpc": "2.0",
                    "id": 6,
                    "method": "tools/call",
                    "params": {
                        "name": "kiroku_search",
                        "arguments": {"query": "Release Gate Milestone", "agent_id": "neon", "mode": "hybrid"},
                    },
                },
            ]
            resps = mcp_stdio_exchange(bin_path, data_dir, ["mcp"], base_env, stdio_msgs)
            by_id = {r["id"]: r for r in resps if "id" in r}
            assert len(by_id[2]["result"]["tools"]) >= 11, "expected >= 11 MCP tools"
            assert not by_id[3]["result"].get("isError"), f"kiroku_record failed: {by_id[3]}"
            assert not by_id[4]["result"].get("isError"), f"kiroku_fact_set failed: {by_id[4]}"
            boot_text = by_id[5]["result"]["content"][0]["text"]
            assert "E2E Release Gate Milestone" in boot_text, f"boot missing recorded episode: {boot_text[:400]}"
            assert "e2e_status" in boot_text, f"boot missing fact: {boot_text[:400]}"
            search_text = by_id[6]["result"]["content"][0]["text"]
            assert "E2E Release Gate Milestone" in search_text, f"search missing episode: {search_text[:400]}"
            print("[E2E] 3/7 stdio MCP JSON-RPC round-trip OK (record -> fact -> boot -> hybrid search)")

            # 4. Real Streamable HTTP MCP + Bearer auth + 48 KiB budget + `--remote` stdio bridge
            code_unauth, _, _ = http_post_json(
                http_url,
                {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "unauth", "version": "1"}}},
            )
            assert code_unauth == 401, f"expected 401 without Bearer token, got {code_unauth}"

            auth_hdr = {"Authorization": f"Bearer {http_token}"}
            url_with_ctx = f"{http_url}?agent_id=neon&budget=49152"
            code_init, hdrs_init, _ = http_post_json(
                url_with_ctx,
                {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "http-e2e", "version": "1"}}},
                headers=auth_hdr,
            )
            assert code_init == 200, f"HTTP initialize failed: {code_init}"
            sess_id = next((v for k, v in hdrs_init.items() if k.lower() == "mcp-session-id"), None)
            assert sess_id, f"missing Mcp-Session-Id header: {hdrs_init}"

            code_boot, _, raw_boot = http_post_json(
                url_with_ctx,
                {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "kiroku_boot", "arguments": {"agent_id": "neon", "format": "brief"}}},
                headers={"Authorization": f"Bearer {http_token}", "Mcp-Session-Id": sess_id},
            )
            assert code_boot == 200 and "E2E Release Gate Milestone" in raw_boot, f"HTTP boot failed: {code_boot} {raw_boot[:300]}"

            bridge_env = base_env.copy()
            bridge_env["KIROKU_REMOTE_TOKEN"] = http_token
            bridge_env["KIROKU_BRIEF_BUDGET"] = "49152"
            bridge_resps = mcp_stdio_exchange(
                bin_path,
                data_dir,
                ["mcp", "--remote", http_url],
                bridge_env,
                [
                    {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "bridge-e2e", "version": "1"}}},
                    {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "kiroku_boot", "arguments": {"agent_id": "neon", "format": "brief"}}},
                ],
            )
            b_by_id = {r["id"]: r for r in bridge_resps if "id" in r}
            assert "E2E Release Gate Milestone" in b_by_id[2]["result"]["content"][0]["text"]
            print("[E2E] 4/7 Streamable HTTP MCP (401 guard + Bearer + 48 KiB budget) & --remote bridge OK")

            # 5. Hermes split-use multi-profile guard + ctx auto-sizing E2E
            coder_dir = hermes_home / "profiles" / "coder"
            private_dir = hermes_home / "profiles" / "private_other"
            coder_dir.mkdir(parents=True, exist_ok=True)
            private_dir.mkdir(parents=True, exist_ok=True)
            (hermes_home / "config.yaml").write_text("model:\n  default: local/q32k\n  context_length: 32768\n", encoding="utf-8")
            (coder_dir / "config.yaml").write_text("model:\n  default: custom/big\ntool_budget:\n  mcp_result_size_chars: 60000\n", encoding="utf-8")
            (coder_dir / "context_length_cache.yaml").write_text('context_lengths:\n  "https://x.test/v1|custom/big": 200000\n', encoding="utf-8")

            out_ref, _ = run_cli(bin_path, data_dir, ["install-mcp", "--harness", "hermes", "--apply"], env=base_env)
            hm_ref = json.loads(out_ref)["harnesses"]["hermes"]
            assert hm_ref["applied"] is False and hm_ref["requires_explicit_profile"] is True
            out_cod, _ = run_cli(bin_path, data_dir, ["install-mcp", "--harness", "hermes", "--profile", "coder"], env=base_env)
            hm_cod = json.loads(out_cod)["harnesses"]["hermes"]
            assert hm_cod["auto_budget"]["recommended_brief_budget"] == 49152
            assert "-p coder mcp add kiroku" in hm_cod["cli_command"]
            print("[E2E] 5/7 Hermes split-use --apply guard & 48 KiB ctx auto-budget OK")

            # 6. Real headless `kiroku sleep` subprocess spawn with mock `hermes` CLI (Unix)
            if os.name != "nt":
                # Seed a reflection-due session via generic import so pending_consolidation is true
                imp_file = td / "session.jsonl"
                old_ts = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() - 7200))
                imp_file.write_text(
                    json.dumps({"role": "user", "timestamp": old_ts, "content": "Let's verify end-to-end headless Hermes sleep consolidation with anti-loop kiroku_sleep tagging and profile targeting."}) + "\n" +
                    json.dumps({"role": "assistant", "timestamp": old_ts, "content": "Verified end-to-end Hermes sleep command construction, profile isolation, and automatic kiroku_sleep source exclusion."}) + "\n",
                    encoding="utf-8",
                )
                run_cli(bin_path, data_dir, ["import", str(imp_file), "--author", "opus"], env=base_env)

                argv_dump = td / "mock_hermes_argv.json"
                mock_hermes = mock_bin / "hermes"
                mock_hermes.write_text(
                    f"#!/usr/bin/env python3\nimport json, sys\nopen({str(argv_dump)!r}, 'w').write(json.dumps(sys.argv[1:]))\nprint('mock hermes sleep ok')\n",
                    encoding="utf-8",
                )
                mock_hermes.chmod(mock_hermes.stat().st_mode | stat.S_IEXEC)

                sleep_env = base_env.copy()
                sleep_env["PATH"] = f"{mock_bin}:{sleep_env.get('PATH', '')}"

                # Default soft timeout mode: timeout_secs (90) + soft_grace_secs (300) = 390
                out_slp, _ = run_cli(bin_path, data_dir, ["sleep", "--agent", "opus"], env=sleep_env)
                slp = json.loads(out_slp)
                assert slp["results"][0]["status"] == "ok", f"sleep (soft) failed: {slp}"
                got_argv_soft = json.loads(argv_dump.read_text(encoding="utf-8"))
                assert "--yolo" not in got_argv_soft, f"hermes sleep must never pass --yolo: {got_argv_soft}"
                assert "--source" not in got_argv_soft, f"hermes sleep must omit --source for Gateway compatibility: {got_argv_soft}"
                assert got_argv_soft[:12] == [
                    "-p", "coder", "chat", "--oneshot", "-Q", "--toolsets", "mcp-kiroku",
                    "--run-budget", "390",
                    "-m", "claude-sonnet-4", "-q",
                ], f"unexpected hermes sleep argv (soft mode): {got_argv_soft[:12]}"

                # Explicit hard timeout mode: strict timeout_secs (90)
                argv_dump.unlink()
                cfg_txt = cfg_path.read_text(encoding="utf-8")
                cfg_path.write_text(
                    cfg_txt.replace("timeout_secs = 90", 'timeout_secs = 90\ntimeout_mode = "hard"', 1),
                    encoding="utf-8",
                )
                out_slp_hard, _ = run_cli(bin_path, data_dir, ["sleep", "--agent", "opus"], env=sleep_env)
                slp_hard = json.loads(out_slp_hard)
                assert slp_hard["results"][0]["status"] == "ok", f"sleep (hard) failed: {slp_hard}"
                got_argv_hard = json.loads(argv_dump.read_text(encoding="utf-8"))
                assert "--yolo" not in got_argv_hard, f"hermes sleep must never pass --yolo: {got_argv_hard}"
                assert "--source" not in got_argv_hard, f"hermes sleep must omit --source for Gateway compatibility: {got_argv_hard}"
                assert got_argv_hard[:12] == [
                    "-p", "coder", "chat", "--oneshot", "-Q", "--toolsets", "mcp-kiroku",
                    "--run-budget", "90",
                    "-m", "claude-sonnet-4", "-q",
                ], f"unexpected hermes sleep argv (hard mode): {got_argv_hard[:12]}"
                print("[E2E] 6/7 live `kiroku sleep` -> mock `hermes` subprocess spawn OK (soft=390, hard=90)")
            else:
                print("[E2E] 6/7 skipped mock POSIX exec on Windows (covered by Rust integration tests)")

            # 7. Epistemic integrity verify + backup
            out_ver, _ = run_cli(bin_path, data_dir, ["verify"], env=base_env)
            assert json.loads(out_ver)["ok"] is True
            bkp_dir = td / "backups"
            out_bkp, _ = run_cli(bin_path, data_dir, ["backup", "--dest", str(bkp_dir)], env=base_env)
            assert json.loads(out_bkp).get("ok", True) is not False
            print("[E2E] 7/7 integrity `verify` + `backup` OK")
        finally:
            stop_daemon(daemon_proc)
            daemon_log.close()


def run_real_db_staging(bin_path, real_db_path, max_ms):
    real_db = Path(real_db_path).resolve()
    real_dir = real_db.parent
    if not real_db.is_file():
        raise AssertionError(f"--real-db not found: {real_db}")

    print(f"[STAGE] Layer 4 real-workload staging against copy of {real_db}")
    with tempfile.TemporaryDirectory(prefix="kiroku-stage-") as td_str:
        stage = Path(td_str)
        dst_db = stage / "chronicle.db"
        src_conn = sqlite3.connect(f"file:{real_db}?mode=ro", uri=True)
        dst_conn = sqlite3.connect(str(dst_db))
        try:
            src_conn.backup(dst_conn)
        finally:
            dst_conn.close()
            src_conn.close()

        for fname in ("config.toml", ".integrity_heads.json"):
            p = real_dir / fname
            if p.is_file():
                shutil.copy2(p, stage / fname)
        for dname in ("models", "lib"):
            p = real_dir / dname
            if p.is_dir():
                os.symlink(p, stage / dname)

        # Check if this release bumps SQLite schema version relative to the real DB copy.
        # If so, measure & verify the one-time pre-migration backup + schema upgrade separately
        # so steady-state `verify` latency is benchmarked honestly (not conflated with gzipping
        # a 300+ MiB pre-migration rollback snapshot).
        con_pre = sqlite3.connect(str(dst_db))
        ver_before = con_pre.execute("PRAGMA user_version").fetchone()[0]
        con_pre.close()
        out_warm, dt_warm = run_cli(bin_path, stage, ["verify"])
        assert json.loads(out_warm)["ok"] is True, "Initial verify/migration failed"
        con_post = sqlite3.connect(str(dst_db))
        ver_after = con_post.execute("PRAGMA user_version").fetchone()[0]
        con_post.close()
        if ver_after > ver_before:
            pre_mig_dir = stage / "backups" / "pre-migration"
            pre_snaps = sorted(os.listdir(pre_mig_dir)) if pre_mig_dir.is_dir() else []
            assert pre_snaps, f"Schema upgrade v{ver_before}->v{ver_after} must create a pre-migration backup!"
            print(f"[STAGE]   one-time migrate v{ver_before}->v{ver_after}    {dt_warm:7.1f} ms (pre-migration backup: {pre_snaps[-1]}) -> OK")

        checks = [
            ("verify", ["verify"], max_ms * 2),
            ("doctor", ["doctor"], max_ms * 3),
            ("boot (8K)", ["boot", "--format", "brief", "--budget", "8192"], max_ms),
            ("boot (16K)", ["boot", "--format", "brief", "--budget", "16384"], max_ms),
            ("boot (48K)", ["boot", "--format", "brief", "--budget", "49152"], max_ms),
            ("search hybrid", ["search", "architecture", "--mode", "hybrid", "--limit", "5"], max_ms),
            ("pending", ["pending"], max_ms),
            ("embed-missing raw_index", ["embed-missing", "--scopes", "raw_index"], max_ms),
        ]
        for label, args, limit in checks:
            _, dt = run_cli(bin_path, stage, args)
            status = "PASS" if dt <= limit else "SLOW"
            print(f"[STAGE]   {label:26s} {dt:7.1f} ms (budget {limit:.0f} ms) -> {status}")
            if dt > limit:
                raise AssertionError(f"Layer 4 latency budget exceeded on {label}: {dt:.1f} ms > {limit:.0f} ms")


def verify_release_hygiene(repo_root, expected_tag=None):
    """Enforce zero-lapse release hygiene across Cargo.toml, setup.rs, CHANGELOG.md, UPGRADING.md, and workflows."""
    root = Path(repo_root)
    cargo_txt = (root / "rust" / "Cargo.toml").read_text(encoding="utf-8")
    m_pkg = re.search(r'(?ms)^\[package\].*?^\s*version\s*=\s*"([^"]+)"', cargo_txt)
    assert m_pkg, "Could not parse [package].version from rust/Cargo.toml"
    pkg_ver = m_pkg.group(1)

    if expected_tag:
        tag_core = expected_tag.lstrip("vV").split("-", 1)[0]
        assert tag_core == pkg_ver, f"Release tag {expected_tag} does not match rust/Cargo.toml version {pkg_ver}"

    for desk_rel in ("desktop/desktop-data/Cargo.toml", "desktop/kiroku-desktop/Cargo.toml"):
        desk_path = root / desk_rel
        assert desk_path.is_file(), f"Missing desktop manifest: {desk_rel}"
        desk_txt = desk_path.read_text(encoding="utf-8")
        m_desk = re.search(r'(?ms)^\[package\].*?^\s*version\s*=\s*"([^"]+)"', desk_txt)
        assert m_desk, f"Could not parse [package].version from {desk_rel}"
        desk_ver = m_desk.group(1)
        assert desk_ver == pkg_ver, (
            f"{desk_rel} version ({desk_ver}) does not match rust/Cargo.toml ({pkg_ver})"
        )

    storage_txt = (root / "rust" / "src" / "storage.rs").read_text(encoding="utf-8")
    m_schema = re.search(r"pub const CURRENT_SCHEMA_VERSION:\s*i64\s*=\s*(\d+);", storage_txt)
    assert m_schema, "Could not parse CURRENT_SCHEMA_VERSION from rust/src/storage.rs"
    cur_schema = int(m_schema.group(1))

    setup_txt = (root / "rust" / "src" / "setup.rs").read_text(encoding="utf-8")
    m_table = re.search(
        r"pub const UPGRADE_MILESTONES:\s*&\[UpgradeMilestone\]\s*=\s*&\[(.*?)\];",
        setup_txt,
        re.DOTALL,
    )
    assert m_table, "Missing UPGRADE_MILESTONES table in rust/src/setup.rs"
    ms_rows = re.findall(
        r'UpgradeMilestone\s*\{\s*version:\s*"(\d+\.\d+\.\d+)",\s*schema_version:\s*(\d+),\s*highlights:\s*"([^"]+)"',
        m_table.group(1),
        re.DOTALL,
    )
    assert ms_rows, "UPGRADE_MILESTONES table is empty"
    last_ver, last_schema_s, last_hl = ms_rows[-1]
    cl_txt = (root / "CHANGELOG.md").read_text(encoding="utf-8")
    has_unreleased = bool(re.search(r"(?m)^## \[Unreleased\]", cl_txt))
    assert last_ver == pkg_ver, f"UPGRADE_MILESTONES last version ({last_ver}) != Cargo.toml ({pkg_ver})"
    if expected_tag or not has_unreleased:
        assert int(last_schema_s) == cur_schema, f"UPGRADE_MILESTONES last schema (v{last_schema_s}) != CURRENT_SCHEMA_VERSION (v{cur_schema})"
    else:
        assert int(last_schema_s) <= cur_schema, f"UPGRADE_MILESTONES last schema (v{last_schema_s}) > CURRENT_SCHEMA_VERSION (v{cur_schema})"
    assert len(last_hl) <= 280, f"Latest highlights exceed 280 chars ({len(last_hl)})"
    if len(ms_rows) >= 2:
        assert last_hl != ms_rows[-2][2], f"Latest highlights duplicate previous v{ms_rows[-2][0]} highlights"

    cl_versions = re.findall(r"(?m)^## \[(\d+\.\d+\.\d+)\]", cl_txt)
    assert cl_versions and cl_versions[0] == pkg_ver, (
        f"CHANGELOG.md topmost heading must be ## [{pkg_ver}], got {cl_versions[:1]}"
    )
    ms_versions = [v for v, _, _ in ms_rows]
    assert list(reversed(cl_versions)) == ms_versions, (
        f"CHANGELOG.md versions ({list(reversed(cl_versions))}) != UPGRADE_MILESTONES ({ms_versions})"
    )

    up_path = root / "UPGRADING.md"
    assert up_path.is_file(), "UPGRADING.md is missing"
    up_txt = up_path.read_text(encoding="utf-8")
    up_rows = [(v, int(s)) for v, s in re.findall(r"(?m)^\|\s*`v(\d+\.\d+\.\d+)`\s*\|\s*`v(\d+)`\s*\|", up_txt)]
    expected_up_rows = [(v, int(s)) for v, s, _ in ms_rows]
    assert up_rows == expected_up_rows, (
        f"UPGRADING.md matrix rows ({len(up_rows)}) do not match UPGRADE_MILESTONES ({len(expected_up_rows)})"
    )

    for wf_name in ("release.yml", "sync-release-docs.yml"):
        wf_txt = (root / ".github" / "workflows" / wf_name).read_text(encoding="utf-8")
        for doc in ("UPGRADING.md", "BOOTSTRAP.md", "SKILL.md"):
            assert doc in wf_txt, f"{wf_name} missing required doc reference: {doc}"

    rel_wf = (root / ".github" / "workflows" / "release.yml").read_text(encoding="utf-8")
    assert "tauri build" in rel_wf, "release.yml missing desktop `tauri build` step"
    assert "stage-sidecar" in rel_wf, "release.yml missing `stage-sidecar` step"
    assert "Kiroku-Chronicle_" in rel_wf, "release.yml missing space-free `Kiroku-Chronicle_` installer naming"
    m_archives = re.search(r"ARCHIVES=\(([^)]*)\)", rel_wf)
    assert m_archives, "release.yml missing ARCHIVES=(...) definition"
    m_sha_files = re.search(r"files=\(([^)]*)\)\s*\n\s*sha256sum", rel_wf)
    assert m_sha_files, "release.yml missing files=(...) before sha256sum for SHA256SUMS.txt"
    for ext in (".dmg", ".AppImage", ".deb", ".rpm", ".exe", ".msi"):
        assert f"*{ext}" in m_archives.group(1), f"release.yml ARCHIVES=() missing desktop extension *{ext}"
        assert f"*{ext}" in m_sha_files.group(1), (
            f"release.yml SHA256SUMS.txt files=() glob missing desktop extension *{ext}"
        )
    assert re.search(r"(?m)^  build-desktop:\s*$", rel_wf), "release.yml missing `build-desktop:` job"
    m_publish = re.search(r"(?ms)^  publish:\s*\n(.*?)(?=^  \S|\Z)", rel_wf)
    assert m_publish, "release.yml missing `publish:` job"
    m_needs = re.search(r"(?m)^\s*needs:\s*(.+)$", m_publish.group(1))
    assert m_needs and "build-desktop" in m_needs.group(1), (
        "release.yml `publish` job `needs:` must include `build-desktop`"
    )
    assert "merge-multiple: true" in rel_wf, "release.yml missing `merge-multiple: true` in artifact download"
    assert "--config tauri.bundle.conf.json" in rel_wf, (
        "release.yml missing `--config tauri.bundle.conf.json` in `cargo tauri build`"
    )
    assert "e2e_release_gate.py --hygiene-only" in rel_wf, (
        "release.yml missing `e2e_release_gate.py --hygiene-only` invocation"
    )
    assert re.search(r"e2e_release_gate\.py\s+--bin\b", rel_wf), (
        "release.yml missing `e2e_release_gate.py --bin` invocation"
    )

    print(
        f"[HYGIENE] OK: v{pkg_ver} (Schema v{cur_schema}) — {len(ms_rows)} milestones in 1:1:1 bijection across setup.rs, CHANGELOG.md & UPGRADING.md; desktop versions & release.yml installer packaging OK"
    )


def main():
    ap = argparse.ArgumentParser(description="Kiroku Black-Box E2E & Layer 4 Staging Release Gate")
    ap.add_argument("--bin", default=None, help="Path to compiled kiroku binary")
    ap.add_argument("--real-db", default=None, help="Optional path to real chronicle.db for isolated Layer 4 staging")
    ap.add_argument("--max-ms", type=float, default=500.0, help="Hot-path latency budget in ms for Layer 4 (default: 500)")
    ap.add_argument("--hygiene-only", action="store_true", help="Run only the fast zero-lapse release hygiene check (no binary required)")
    ap.add_argument("--tag", default=None, help="Optional expected release tag (e.g. v1.4.12) to verify against Cargo.toml")
    args = ap.parse_args()

    repo_root = Path(__file__).resolve().parent.parent
    verify_release_hygiene(repo_root, expected_tag=args.tag)
    if args.hygiene_only:
        return 0
    if not args.bin:
        ap.error("--bin is required unless --hygiene-only is passed")

    run_blackbox_e2e(args.bin)
    if args.real_db:
        run_real_db_staging(args.bin, args.real_db, args.max_ms)
    print("[E2E] ALL RELEASE GATE CHECKS PASSED!")
    return 0


if __name__ == "__main__":
    sys.exit(main())

# Security Policy

## Threat Model & Local Safety Guarantees

Kiroku is designed to run strictly locally on the user's machine (or inside their own Docker container / SSH host):

- **No telemetry or cloud memory sync.** Optional outbound requests occur only during explicit `kiroku init` model downloads (Hugging Face ONNX weights and GitHub Releases ONNX Runtime), the passive 24h GitHub Releases update check (disableable via `[updates] check_enabled = false` or `KIROKU_NO_UPDATE_CHECK=1` for airgapped setups), or when you configure a custom `[embedder] http_url`.
- **Filesystem & socket isolation:** On Unix systems, Kiroku restricts `<data_dir>` and internal subdirectories to `0700`, the database, `config.toml`, and pre-restore snapshots to `0600`, and the shared Unix domain socket to `0600` (owner read/write only). External `--dest` backup directories inherit your host umask, so keep external backup mounts private.
- **Local multi-lineage trust model:** Kiroku enforces voice isolation and privacy boundaries (`self_core` write scope, author-only `kiroku_amend`, private episode visibility, lineage-scoped fact filtering, and chapter consolidation checks) based on the caller's configured `KIROKU_AGENT_ID` / explicit `agent_id` argument. Because all MCP clients run locally under your OS user account without cryptographic per-agent auth, `agent_id` is cooperative rather than adversarial—it prevents accidental cross-lineage bleed between models on a trusted local machine.
- **Sleep consolidation prompt safety:** Unattended `kiroku sleep` (opt-in, off by default) wraps raw transcript snippets inside an escaped `<untrusted_transcript_data>` boundary. `claude` (`--allowedTools mcp__kiroku__*`) and `grok` (`--allow mcp__kiroku__*`) scope headless sleep runs strictly to Kiroku MCP tools; other harnesses (`agy`, `opencode run --auto`, `codex exec`, `omp`/`pi`, `cursor-agent`) run with their harness's configured permissions, so only enable `[[sleep.agents]]` for harnesses whose local permissions you trust.
- **Secrets hygiene:** Agents and users should never store plaintext credentials, API keys, tokens, or passwords inside Kiroku episodes, facts, or core memory. Transcript extraction redacts common token patterns (`sk-*`, `ghp_*`, `github_pat_*`, `AKIA*`, `xox*`, `Bearer *`), and you should keep your `data/` directory private and out of public repositories.

## Reporting a Vulnerability

If you discover a security issue (such as socket privilege escalation, path traversal, SQL injection, or backup/restore corruption), please **do not** open a public issue with exploit details. Instead, use GitHub's **Private Vulnerability Reporting** ("Report a vulnerability" under the repository's **Security** tab).

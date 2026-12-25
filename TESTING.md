# Testing Kiroku

Kiroku has four test layers. The first runs on every change, the second against real model servers, the third against real coding-harness transcripts, and the fourth against a throwaway staging copy of a large production store before tagging a release.

| Layer | What it proves | Network | How to run |
|---|---|---|---|
| **1. Hermetic suite** | Storage, integrity, MCP, extractors and embedder/reranker logic, against in-process mock servers | Loopback only | `cargo test --locked` |
| **2. Live backend check** | A real OpenAI-compatible embedding server: chunking, dimension detection, similarity calibration, multilingual recall | Your embedding server | `cargo test --locked --test live_backend -- --ignored` |
| **3. Dataset replay** | The extractors and backfill on real, third-party harness transcripts | Dataset download | See [Dataset replay](#3-dataset-replay) |
| **4. Real-workload staging gate** | Latency, SQLite query plans, migrations, and watcher behavior on a full-scale multi-thousand-turn store | None | See [Real-workload staging gate](#4-real-workload-staging-gate) |

CI runs layer 1 only. Layers 2 and 3 are opt-in for PRs touching the embedder, search, or extractors. **Layer 4 is mandatory before pushing any release tag** that touches schema, SQLite queries, migrations, embeddings, search, or the daemon.

---

## 1. Hermetic suite

```bash
cd rust
cargo fmt --check
cargo test --locked
cargo build --release --locked

# Kiroku Chronicle desktop workspace (when touching desktop/)
cd ../desktop
cargo fmt --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cd ..
node --check desktop/kiroku-desktop/frontend/app.js
```

- All tests use temp directories, and nothing reads the real `~/.claude`, `~/.codex`, `~/.hermes` or `<data_dir>`.
- Includes dedicated suites for Schema v5 Research Rigor & 4-condition A/B/C/D retrospective ablation (`cargo test --locked --test rigor_tests`) and reflection overflow watermark guards (`cargo test --locked --test reflection_overflow_tests`).
- When `<data_dir>/config.toml` exists on disk, the shared local daemon treats `[embedder]` in `config.toml` as authoritative and scrubs inherited client `KIROKU_EMBED*` env vars on spawn (preventing multi-harness ping-pong). In isolated daemon tests, either omit `config.toml` (`ChronicleConfig::for_test`) or write `[embedder]` directly into `<tmp>/data/config.toml`.
- HTTP embedders and rerankers are tested against small `std::net::TcpListener` mock servers bound to `127.0.0.1:0`. These reproduce real server behaviour, including responses in shuffled `index` order, wrong vector counts and dimensions, `5xx` retries, and llama.cpp's `input (N tokens) is too large to process` errors.
- Harness extractors are tested against fixture files and fixture SQLite databases built in the test, matching each harness's real schema.

**When running several checkouts at once, give each its own target dir** (`CARGO_TARGET_DIR`). Cargo's fingerprints for path packages don't include the checkout path, so a shared target dir can silently run a stale test binary from another checkout.

---

## 2. Live backend check

This test runs semantic recall against a real embedding server, using a synthetic corpus generated in code. The corpus contains short filler turns, a ~26,000-character English turn with one decision buried near the end, and a ~5,000-character Japanese turn with its decision in the last sentence.

```bash
export KIROKU_LIVE_EMBED_URL=http://<host>:<port>/v1/embeddings
export KIROKU_LIVE_EMBED_MODEL=bge-m3          # default
export KIROKU_LIVE_EMBED_KEY=...               # optional; never printed
export KIROKU_LIVE_MIN_SIMILARITY=0.35         # optional override
cargo test --locked --test live_backend -- --ignored --nocapture
```

**Pass criteria:**
- Embedding gives `failed == 0`, and there are more chunks than items, which proves long turns were chunked rather than truncated or rejected.
- A paraphrased English query and a Japanese query each return their needle turn at rank 1.
- No returned hit falls below the effective `min_similarity`.

The printed similarity table doubles as a **calibration report**. Use it to set `[embedder] min_similarity` for a new model. Similarity scales are model-specific: Kiroku defaults to `0.58` for `bge-base-en*`, `0.62` for `bge-small-en*` / `bge-large-en*`, `0.32` for `snowflake-arctic-embed*`, `0.38` for `embeddinggemma*`, `0.05` for `hash-*`, and `0.30` for `bge-m3` / other models.

To check the optional reranker by hand, run the same corpus with `[reranker]` enabled and `kiroku search --mode hybrid`. Each hit's `metadata.rerank` should be `"applied"` rather than `"fallback"`. For llama.cpp-based servers, CJK documents are about one token per character, so keep `max_doc_chars` under the server's physical batch size.

---

## 3. Dataset replay

Replay real, publicly licensed coding-agent transcripts through the extractors and backfill.

> **Run dataset replay only in a disposable VM or container.** These are third-party transcripts. They contain text that looks like instructions (exactly what Kiroku's untrusted-transcript boundary must withstand) and may still hold missed personal data despite upstream scrubbing. Never ingest them into a store that real agents boot from.

### Data sources

| Dataset | License | Contents | Format | Best for |
|---|---|---|---|---|
| [trace-commons/agent-traces](https://huggingface.co/datasets/trace-commons/agent-traces) | CC BY 4.0 | Volunteer-donated real sessions from public OSS repos, scrubbed (regex + TruffleHog) | **Raw native harness files** (`sessions/claude_code/*.jsonl`, `cursor`, `opencode`, …) | Extractor regression tests in native formats |
| [SALT-NLP/SWE-chat](https://huggingface.co/datasets/SALT-NLP/SWE-chat) | ODC-BY | ~5,850 real developer sessions with subagent transcripts, tool calls and commits | `transcripts*/<session>.jsonl` + Parquet | Search quality at scale, subagent handling, long sessions. **Gated: accept the terms on Hugging Face** |
| [OpenHands/openhands-feedback](https://huggingface.co/datasets/OpenHands/openhands-feedback) | MIT | 275 real sessions, each labelled with positive or negative user feedback | Parquet trajectories | `kiroku import` after conversion |
| [nvidia/Open-SWE-Traces](https://huggingface.co/datasets/nvidia/Open-SWE-Traces) | CC BY 4.0 | ~207k synthetic trajectories, including Claude Code harness runs driven by non-Claude models | Parquet | Volume tests; model-to-lineage fallback |
| [nebius/SWE-agent-trajectories](https://huggingface.co/datasets/nebius/SWE-agent-trajectories) | CC BY 4.0 | 80k synthetic SWE-agent trajectories | Parquet | Bulk import performance |
| [cfahlgren1/hf-coding-tools-traces](https://huggingface.co/datasets/cfahlgren1/hf-coding-tools-traces) | CC BY 4.0 | Claude Code traces split by model, effort and thinking setting | JSONL | Model-version and lineage mapping |

Licenses and attribution: CC BY 4.0 and ODC-BY require attribution. Cite the dataset in any report or derived fixture. Don't commit raw dataset files to this repository; add fixtures only as small, hand-reduced excerpts with attribution.

### Procedure: native-format replay (trace-commons)

```bash
# inside the disposable VM
mkdir -p ~/datasets/trace-commons && cd ~/datasets/trace-commons
curl -s https://huggingface.co/api/datasets/trace-commons/agent-traces \
  | python3 -c 'import sys,json;[print(f["rfilename"]) for f in json.load(sys.stdin)["siblings"] if f["rfilename"].startswith("sessions/") and not f["rfilename"].endswith(".gitkeep")]' \
  | while read -r f; do mkdir -p "$(dirname "$f")"; curl -sSfL -o "$f" "https://huggingface.co/datasets/trace-commons/agent-traces/resolve/main/$f"; done

# a fake HOME so the default harness paths point at the dataset
H=~/fakehome; mkdir -p $H/.claude/projects/trace-commons
cp sessions/claude_code/*.jsonl $H/.claude/projects/trace-commons/

HOME=$H KIROKU_NO_DAEMON=1 KIROKU_NO_UPDATE_CHECK=1 KIROKU_EMBEDDER=none \
  kiroku --data-dir ~/replay-db backfill-prepare --discover
```

**Expected** (snapshot of 2026-12-15): `harnesses.claude_code` = 2,950 turns across 28 sessions; `claude-sonnet-4-6` maps to `sonnet` and `claude-opus-4-8` to `opus`, with no `is_fallback` models. The dataset grows over time, so record the dataset revision with any numbers you report.

**What to check:**
- Lineage mapping: no unexpected `is_fallback: true`.
- Workspace grouping: one project should not appear under several spellings (for example Windows drive-letter case).
- Then run the full backfill with `--embed` against a live backend, and the layer 2 queries against real content.

### Procedure: gated datasets (SWE-chat)

1. Sign in at huggingface.co, open the dataset page, and accept its terms. Approval is automatic.
2. Create a **fine-grained, read-only** access token with *"Read access to contents of all public gated repos you can access"*.
3. Put it in the VM user's `~/.cache/huggingface/token` (mode `0600`). Never put it in the repo, the config, or a shell history.
4. Download with `Authorization: Bearer $(cat ~/.cache/huggingface/token)`.

---

## 4. Real-workload staging gate

Toy 10-row unit tests pass even when a SQLite join degrades to O(N × M) or a migration balloons runtime. For example, in `v1.3.0`, omitting `AND em.chunk_ix = 0` in `embed_missing`'s `LEFT JOIN embeddings` passed every hermetic test in milliseconds, but on a real 12,000-turn / 21,000-chunk store SQLite chose `idx_embeddings_type_model (item_type, model)` instead of the primary key—turning a 15 ms watcher check into a 20+ minute lock stall (`v1.3.2` hotfix).

Before tagging any release that touches SQLite schemas, queries, migrations, embeddings, search, or daemon loops, dogfood the candidate `--release` binary on a **disposable copy** of a real full-scale store (thousands of turns, tens of thousands of vectors):

```bash
# 1. Build candidate release binary
cd rust && cargo build --release --locked && cd ..
BIN=./rust/target/release/kiroku

# 2. Copy a real store into a throwaway staging directory (never test unverified migrations on live data!)
STAGE=/tmp/kiroku-staging-$(date +%s)
mkdir -p "$STAGE"
sqlite3 ~/Kiroku/data/chronicle.db ".backup '$STAGE/chronicle.db'"
cp ~/Kiroku/data/config.toml "$STAGE/config.toml" 2>/dev/null || true
cp ~/Kiroku/data/.integrity_heads.json "$STAGE/.integrity_heads.json" 2>/dev/null || true

# 3. Time every hot-path read, integrity, and maintenance command against the real-scale corpus
time "$BIN" --data-dir "$STAGE" verify
time "$BIN" --data-dir "$STAGE" doctor
time "$BIN" --data-dir "$STAGE" boot --format brief >/dev/null
time "$BIN" --data-dir "$STAGE" search "architecture" --mode hybrid >/dev/null
time "$BIN" --data-dir "$STAGE" pending >/dev/null
time "$BIN" --data-dir "$STAGE" embed-missing --scopes raw_index

# 4. Inspect EXPLAIN QUERY PLAN for any new or modified SQL joining `embeddings` / `raw_index` / `episodes`
# (replace `<active-model>` with your staging DB's active embedding model, e.g. `BAAI/bge-base-en-v1.5` or `BAAI/bge-small-en-v1.5`)
sqlite3 -readonly "$STAGE/chronicle.db" \
  "EXPLAIN QUERY PLAN SELECT r.id FROM raw_index r \
   LEFT JOIN embeddings em ON em.item_type='raw_index' AND em.item_id=r.id AND em.chunk_ix=0 AND em.model='<active-model>' \
   WHERE em.item_id IS NULL;"

# 5. Clean up staging copy
rm -rf "$STAGE"
```

**Automated release gate (`v*` version tags only):**
`.github/workflows/release.yml` runs [`scripts/e2e_release_gate.py`](scripts/e2e_release_gate.py) automatically before building or publishing any `v*` tag (skipped on regular PR/branch CI in `ci.yml`). It exercises the real compiled `kiroku` binary end-to-end in an isolated temp directory: live shared daemon (Unix socket + Streamable HTTP), stdio MCP JSON-RPC round-trip (`record -> fact -> boot -> hybrid search`), Bearer-authenticated Streamable HTTP + `--remote` bridge (`401` guard + `49152` B budget), Hermes split-use multi-profile `--apply` guard & ctx auto-budgeting, live `kiroku sleep` subprocess spawn against a mock `hermes` binary, and `verify` + `backup`.

Before tagging locally, run the same gate **with** `--real-db` to combine black-box E2E + Layer 4 real-workload staging in one command:

```bash
python3 scripts/e2e_release_gate.py \
  --bin rust/target/release/kiroku \
  --real-db ~/Kiroku/data/chronicle.db
```

**Pass criteria (hard pre-tag gates):**
- `verify`: `ok: true`, `anomaly_count: 0`, and pre-migration rollback backup created cleanly on any schema version bump.
- **Latency budget on a 10k+ turn / 20k+ vector store:** `boot`, `doctor`, `pending`, `search`, and no-op `embed-missing` must each complete in **< 500 ms** (typically 15–150 ms).
- **Query plans:** Every hot-path join against `embeddings` must hit `sqlite_autoindex_embeddings_1` (`PRIMARY KEY (item_type, item_id, chunk_ix)`) or a covering index—never an O(N × M) scan on a low-cardinality secondary index.
- **Daemon responsiveness:** When testing daemon/watcher changes, run the staging daemon through at least one watcher tick and confirm concurrent `boot` / `search` calls stay sub-second with zero CPU pinning.

---

## Reporting results

When a PR changes the embedder, search, chunking or an extractor, include in the description:
- the layer 1 summary (`N passed`);
- for layer 2, the model, the server type (llama.cpp, Ollama, TEI, …) and the similarity table;
- for layer 3, the dataset, its revision, and the `--discover` totals before and after the change.

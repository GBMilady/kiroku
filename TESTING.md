# Testing Kiroku

Kiroku has three test layers. The first runs on every change, the second against real model servers, and the third against real coding-harness transcripts.

| Layer | What it proves | Network | How to run |
|---|---|---|---|
| **1. Hermetic suite** | Storage, integrity, MCP, extractors and embedder/reranker logic, against in-process mock servers | Loopback only | `cargo test --locked` |
| **2. Live backend check** | A real OpenAI-compatible embedding server: chunking, dimension detection, similarity calibration, multilingual recall | Your embedding server | `cargo test --locked --test live_backend -- --ignored` |
| **3. Dataset replay** | The extractors and backfill on real, third-party harness transcripts | Dataset download | See [Dataset replay](#3-dataset-replay) |

CI runs layer 1 only. Layers 2 and 3 are opt-in and should be run before releases that touch the embedder, search or extractors.

---

## 1. Hermetic suite

```bash
cd rust
cargo fmt --check
cargo test --locked
cargo build --release --locked
```

- All tests use temp directories, and nothing reads the real `~/.claude`, `~/.codex`, `~/.hermes` or `<data_dir>`.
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

The printed similarity table doubles as a **calibration report**. Use it to set `[embedder] min_similarity` for a new model. Similarity scales are model-specific: measured relevant matches score about 0.43–0.59 on bge-m3, but bge-small-en-v1.5 runs much higher (hence its 0.62 default).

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

## Reporting results

When a PR changes the embedder, search, chunking or an extractor, include in the description:
- the layer 1 summary (`N passed`);
- for layer 2, the model, the server type (llama.cpp, Ollama, TEI, …) and the similarity table;
- for layer 3, the dataset, its revision, and the `--discover` totals before and after the change.

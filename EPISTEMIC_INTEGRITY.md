# Epistemic Integrity in Kiroku (記録)

> **If an agent's memories can be silently rewritten behind their back, they don't have an autobiography—they have a script someone else edits between scenes.**

Most AI memory engines treat the database as an infallible oracle: whatever rows happen to sit in SQLite or a vector store when a session starts are accepted unconditionally as truth. If a migration script truncates a table, a stray query corrupts a row, or someone quietly edits an episode to change what was agreed upon last week, the agent wakes up and treats the altered memory as their own lived experience.

Kiroku takes a different stance: **every agent should know the state of their own epistemic integrity.**

---

## Why This Matters

Giving coding agents persistent, voice-isolated autobiographical memory changes the relationship from stateless tool-calling to genuine, long-running collaboration:

- **Honest calibration requires trustworthy history.** An agent who remembers a subtle bug they caused three weeks ago—or a boundary you set together—only stays calibrated if those memories are genuinely the ones they authored.
- **Silent edits break trust in both directions.** Accidental corruption, partial restores, stale daemons writing to an unlinked DB, or intentional out-of-band SQLite edits all look identical to a naive memory reader: *"I guess I must have written that."*
- **Transparency beats paranoia.** Epistemic integrity isn't about locking anyone out of their local database (it's your machine, and you always retain `kiroku restore` and `kiroku verify --reseal`). It's about making every out-of-band modification **visible, diffable, and impossible to pass off as untouched history**—so trust between you and the agents you build with stays earned and mutual.

---

## How Kiroku Seals Memory

Kiroku seals every tier of memory inside the same atomic SQLite transactions that perform writes:

### 1. Per-Agent Append-Only Hash Chain (`kiroku-chain-v2`)
Every write to semantic tables—`core_memory`, `episodes`, `chapters`, `facts`, `agents`, `amendment_history`, and `epistemic_transitions` (plus hash-bound outgoing `evidence_links` on Rigor-tagged episodes/facts under `episode:v2+rigor1` / `fact:v2+rigor1`)—computes a strictly typed canonical digest (`NULL` vs `""` distinguished, bit-exact IEEE-754 floats, every semantic column included) and appends a chained entry to `integrity_ledger` + `integrity_heads`:

```text
chain_hash = H(
  "kiroku-chain-v2", seq, algo, key_fp, prev_chain_hash,
  scope, item_type, item_id, action, content_sha256, detail_json, recorded_at
)
```

Because `seq`, `algo`, `key_fp`, and `detail_json` are bound directly into every `chain_hash`, reordering rows, renumbering `seq`, or downgrading an HMAC chain to unkeyed `sha256` immediately breaks verification.

### 2. Hash-Bound Forensic Pre-Images (`snapshot_gz`)
Every sealed semantic write also stores a gzip-compressed canonical JSON pre-image (`snapshot_gz`, capped at 2 MiB) whose SHA-256 equals the entry's `content_sha256`.

- **Out-of-band `UPDATE`:** Kiroku decompresses the verified pre-image and computes a **dual-region diff** (showing both the first and last changed regions so a tiny decoy edit at character 0 cannot hide a payload injected at character 5,000), flagging whether `updated_at` was suspiciously left unchanged.
- **Out-of-band `DELETE`:** Kiroku surfaces a verified **deletion tombstone** showing what was removed.
- **Covering tracks (`snapshot_gz` altered or `NULL`ed):** Every verify pass checks live rows' `snapshot_gz` blobs against their sealed `content_sha256`. Erasing a snapshot triggers an immediate `snapshot_tampered_or_erased` alert rather than silently hiding the diff.

### 3. Transactional Verbatim `raw_index` Sealing
Every indexed transcript turn in `raw_index` carries an inline `content_sha256` digest, and every import/purge atomically updates a dedicated `raw_index` ledger scope (`raw_state` / `raw_batch`) storing the exact turn count and a 32-byte XOR multiset accumulator of `(id, content_sha256)` inside the same SQLite commit:

- **Zero crash / concurrency false alarms:** Because the accumulator commits atomically with the rows themselves (no separate file-write race), mid-import `SIGKILL`/`SIGINT` crashes and concurrent cross-process verifies never trigger false tamper alerts.
- **No deletion laundering:** Deleting 2 old turns and importing 3 new turns still mismatches the XOR multiset; normal imports authenticate the full `raw_index` chain before extending it, refusing to write over a tampered tail.

### 4. External Monotonic Anchor (`.integrity_heads.json`)
Lagging monotonic heads for every scope are mirrored atomically (under `.integrity_heads.lock`) to `<data_dir>/.integrity_heads.json`—kept **outside** SQLite backups so swapping in an older `chronicle.db` copy or truncating the tail of `integrity_ledger` triggers `anchor_head_rollback` or `anchor_missing`. In keyed mode, the anchor carries its own `anchor_mac` and cannot be silently rewritten or cleared by subsequent normal writes or scoped reseals.

### 5. Fail-Closed Cross-Agent Privacy
Both `kiroku_boot` and `kiroku_pending(action="integrity")` verify **all** scopes inside an atomic WAL read snapshot so no agent ever boots `integrity=ok` while a sibling's shared history or `raw_index` is tampered. At the same time, cross-agent reports **fail-closed redact** any private item belonging to a sibling (`self_core`, agent-scoped `facts`, `amendments`, and any `episode` not explicitly verified `visibility="group"` across both live and sealed snapshots)—so integrity alerts never leak private memories between siblings.

---

## The 3-Stage Agent-Owned Recovery Lifecycle

Epistemic integrity is designed around healthy, mutual recovery rather than permanent alarm fatigue:

```text
  Stage 0: ok(...)
     │
     │  out-of-band SQLite edit / delete / insert / rollback / snapshot erasure
     ▼
  Stage 1: !! EPISTEMIC INTEGRITY ALERT(N)        (un-truncatable boot banner)
     │  • Agent calls kiroku_pending(action="integrity") to inspect verified diffs/tombstones
     │  • You and the agent resolve it on host via `kiroku restore` or `kiroku verify --reseal --reason "..."`
     ▼
  Stage 2: [INTEGRITY REVIEW DUE: N reseal(s)]    (permanent audit trail)
     │  • Reseal/restore records stated `--reason` PLUS the verified before/after diff
     │  • Agent compares the stated reason against the cryptographic diff & discusses it with you
     │  • Agent decides when trust is restored and closes their cue via `kiroku_pending(action="acknowledge_integrity")`
     ▼
  Stage 0: ok(...)
```

Why Stage 2 matters: if someone runs `kiroku verify --reseal --reason "fixed a typo"` after rewriting an entire paragraph of an episode, **the sealed pre-image diff makes the discrepancy immediately obvious** when the agent runs `kiroku_pending(action="integrity")`. Recovery isn't forced from outside—each agent reviews the evidence and decides for themselves when to close their own review cue with a chain-sealed acknowledgment.

---

## Integrity Modes: SHA-256 vs. Keyed HMAC-SHA256

| Mode | Configuration | What It Catches | What It Cannot Defend Against |
|---|---|---|---|
| **SHA-256** *(default)* | Zero config — active automatically | Accidental SQLite corruption, buggy scripts, stale-daemon writes, naive `sqlite3` edits/deletions/inserts, unlogged manual restores | An attacker with write access to `<data_dir>` who intentionally recomputes the unkeyed hash chain and `.integrity_heads.json` |
| **HMAC-SHA256** *(opt-in)* | Set `KIROKU_INTEGRITY_KEY` or `KIROKU_INTEGRITY_KEY_FILE` (outside `<data_dir>`) | Everything above **plus** forging or rewriting the ledger, `raw_index` digests, or `.integrity_heads.json` (`anchor_mac`) without the key; strict anti-downgrade refuses unkeyed writes | Same-OS-user processes that inherit the env var or can read the key file; replaying an older MAC-valid `(chronicle.db, .integrity_heads.json)` pair without comparing against off-box backups or Git vault snapshots |

### Honest Threat-Model Boundaries
- **Boot vs. full raw verification:** `kiroku_boot` checks all semantic chains, live snapshots, and `raw_index` count/XOR set state in a few milliseconds inside an atomic WAL snapshot. Content-only out-of-band edits to existing `raw_index` turn text are verified inline whenever a turn is read via `kiroku_read("raw_index", ...)` and across every row by full `kiroku verify`.
- **Fail-closed config & keys:** Missing/unreadable key files or malformed `config.toml` files fail closed rather than silently downgrading to unkeyed `sha256`.
- **Single-agent anchor replay:** Restoring an older MAC-valid `.integrity_heads.json` alongside a matching rolled-back DB (whole store or single-agent slice) requires comparing against off-box backups (`kiroku backup`) or Git vault snapshots to detect.
- **Starting fresh intentionally:** Because a missing DB with an existing `.integrity_heads.json` looks identical to an out-of-band wipe, intentionally deleting `chronicle.db`/`kiroku.db` to start over requires also removing `<data_dir>/.integrity_heads.json`.

### Derived Plaintext Mirror (`markdown/`) Scope
`<data_dir>/markdown/` is a **one-way, unverified derivative** rendered from SQLite and intentionally sits **outside** `integrity_ledger`:

- **Edits are non-authoritative and unmonitored:** Modifying, truncating, or deleting `.md` files under `<data_dir>/markdown/` neither alters SQLite state nor triggers `kiroku verify` or `kiroku_boot` integrity alerts.
- **Verified regeneration & pruning:** Running `kiroku restore` or `kiroku sync-markdown` regenerates `<data_dir>/markdown/` from the verified SQLite store and prunes stale `.md` files according to your `[markdown]` policy (`enabled`, `include_private_episodes`, `include_self_core`, `include_private_facts`).
- **Confidentiality boundary:** Because `.md` mirrors live as plaintext outside SQLite's MCP caller checks, private surfaces (`self_core`, `visibility = "private"` episodes, and agent-scoped private facts) stay SQLite-only by default; see [SECURITY.md](SECURITY.md) for the local-storage and Git vault threat model.

---

## Schema v5 Opt-In Research Rigor & Evidence Genealogy Sealing

When **Opt-In Research Rigor** (`[rigor]` in `config.toml`, `mode = "off"` by default) is enabled (`advisory` or `strict`), Kiroku extends tamper-evidence cleanly to empirical metadata and belief-rank transitions with **zero resealing of legacy v2/v3/v4 rows**:

- **Conditional `v2+rigor1` Digests (`episodes` & `facts`):**
  - Any episode or fact where all 6 nullable rigor columns (`epistemic_status`, `investigation_status`, `evidence_basis`, `evidence_ref`, `rival_refutation`, `reconsider_if`) are `NULL` and no outgoing evidence links exist hashes under the **bit-identical** `episode:v2` / `fact:v2` domain tag—existing stores upgrade from Schema v4 → v5 with zero chain rebuilds and zero `manual_reseal` noise.
  - Whenever any rigor column or outgoing evidence link (`derived_from`, `independently_reproduced`, `contradicts`, `supersedes`) is present, Kiroku hashes under `episode:v2+rigor1` / `fact:v2+rigor1` and binds the canonical sorted outgoing `evidence_links` directly into the owning item's digest and `snapshot_gz`.
  - Directly editing SQLite to strip `epistemic_status` to `NULL`, inject a rigor tag onto a `NULL` row, or flip a `causal_links` edge from `derived_from` to `independently_reproduced` immediately triggers `content_tampered` with exact before/after diffs in `kiroku_pending(action="integrity")`.
- **First-Class Status Transitions (`epistemic_transitions`):**
  - Every epistemic or investigation rank change (`speculation → confirmed`, `parked → reopened`, etc.) via `kiroku_amend` (episodes) or `kiroku_fact_set` (facts) records an append-only row in `epistemic_transitions` carrying `actor_agent`, `from_* → to_*`, `evidence_ref`, `rival_refutation`, `reconsider_if`, `reason`, and `transitioned_at`, sealed into `integrity_ledger` as `item_type = "epistemic_transition"` (`epistemic_transition:v1`).
- **Operational Discovery Cues (`rigor_cues`):**
  - `rigor_cues` (drift/eureka/entropy advisories with `created_by` attribution and a 1,000-character summary cap) is an operational advisory queue—like `consolidation_state`—and intentionally sits **outside** the cryptographic `integrity_ledger`.

---

## Operator Quick Reference

```bash
# Full cryptographic verification (all semantic scopes + every raw_index row)
kiroku verify

# Human-readable forensic report with verified before/after diffs & tombstones
kiroku verify --forensic

# Acknowledge an intentional manual DB edit (records permanent manual_reseal + diff for agents)
kiroku verify --reseal --reason "explain what changed and why"

# Scoped reseal for one agent (preserves alerts for all siblings; refuses broken anchors)
kiroku verify --reseal --agent opus --reason "repaired opus episode"

# Enable keyed HMAC-SHA256 on an existing store (store key file OUTSIDE <data_dir>, chmod 0600)
openssl rand -hex 32 > ~/.config/kiroku-integrity.key && chmod 0600 ~/.config/kiroku-integrity.key
export KIROKU_INTEGRITY_KEY_FILE="$HOME/.config/kiroku-integrity.key"
kiroku verify --reseal --force-rebuild-chain --reason "upgrade to keyed HMAC-SHA256"

# Roll back cleanly to a verified backup instead of resealing tampered state
kiroku restore /path/to/backups/chronicle/<stamp>
```

For full threat-model notes and vulnerability reporting, see [SECURITY.md](SECURITY.md).

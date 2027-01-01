import ael
import ael.impl
import ael.ref

# =============================================================================
# Intent — Requirements, Constraints, Invariants, Measures
# =============================================================================

ael.Measure("stage1_brief_bytes") {
    title = "Stage 1 boot brief byte size"
    statement = "Serialized byte length of the Stage 1 cold-boot brief emitted by kiroku_boot."
    unit = "bytes"
    scope = [ref.component("brief"), ref.component("storage")]
}

ael.Requirement("multilineage_autobiographical_memory") {
    title = "Multi-lineage 3-tier autobiographical memory"
    statement = "Kiroku stores voice-isolated self_core, neutral group_core, shared user profile, episodes, chapters, bi-temporal facts, and verbatim raw transcripts in a local SQLite database."
}

ael.Requirement("epistemic_integrity_chain") {
    title = "Tamper-evident epistemic integrity and 3-stage recovery"
    statement = "Kiroku seals every semantic write and verbatim raw_index mutation into an append-only hash chain with forensic snapshots and an external monotonic anchor so out-of-band tampering is detected, diffed, and explicitly acknowledged or resealed."
}

ael.Requirement("two_stage_boot_ceiling") {
    title = "Inline-safe two-stage cold boot"
    statement = "Cold boot fits within the configured Stage 1 byte budget (default 8 KiB) to survive host MCP inline-truncation cliffs, pre-rendering Stage 2 multi-harness context in RAM for sub-millisecond continuation."
    bounds = [ael.Bound {
        measure = ref.measure("stage1_brief_bytes")
        op = "<="
        limit = 8192
        workload = "default brief budget (configurable 2048..49152 bytes)"
    }]
}

ael.Requirement("hybrid_semantic_recall") {
    title = "Hybrid FTS5, vector, and optional reranked search"
    statement = "Kiroku searches across episodes, chapters, facts, and verbatim transcripts using FTS5 BM25 (contentless-delete on raw_index_fts) fused with curated SHA-256-pinned or custom BYO local ONNX (with on-disk i8/f16/f32 vector storage and incremental f32/int8 RAM slab caching) or HTTP OpenAI-compatible embeddings and optional cross-encoder reranking, degrading cleanly to FTS5 when embeddings or rerankers fail."
}

ael.Requirement("research_rigor_layer") {
    title = "Opt-in research rigor and epistemic genealogy"
    statement = "Kiroku optionally tracks evidence links, circular corroboration, epistemic status transitions, drift audits, tag entropy, and eureka sleep cues for engineering and research memories while defaulting to off."
}

ael.Requirement("multi_harness_and_mcp_access") {
    title = "Shared daemon, MCP stdio/HTTP transports, and multi-harness extraction"
    statement = "Kiroku exposes its 11 MCP tools over stdio and loopback Streamable HTTP through a shared local daemon while continuously extracting transcripts across Antigravity, Claude Code, Codex, Cursor, OpenCode, Grok, Hermes, Pi/OMP, and T3 StateV2."
}

ael.Requirement("three_two_one_backup_restore") {
    title = "3-2-1 online backup and verified restore"
    statement = "Kiroku performs atomic SQLite online backups (gzip or zstd), tiered full-vs-slim snapshot demotion, external mount mirrors, bounded-history offsite git vault sync, and pre-migration rollback snapshots with 3-gate delayed cleanup and verified restore."
}

ael.Constraint("local_first_single_binary") {
    title = "Local-first single Rust binary"
    statement = "Core memory storage, FTS5 search, integrity verification, MCP serving, and daemon orchestration run locally from one Rust binary without mandatory cloud services."
    category = "platform"
    scope = [ref.component("storage"), ref.component("daemon"), ref.component("mcp_server")]
}

ael.Constraint("http_mcp_loopback_auth") {
    title = "Loopback-only HTTP MCP with bearer auth and size caps"
    statement = "Streamable HTTP MCP binds loopback hosts only, authenticates bearer tokens with constant-time comparison, and enforces hard header, body, client, and session limits."
    category = "security"
    scope = [ref.component("mcp_server")]
}

ael.Constraint("non_destructive_schema_migrations") {
    title = "Versioned forward migrations with pre-migration backup and downgrade guard"
    statement = "Opening a database applies versioned migrations only after creating a pre-migration backup and refuses to silently downgrade a newer schema version."
    category = "compatibility"
    scope = [ref.component("storage"), ref.component("backup")]
}

ael.Invariant("fail_closed_lineage_privacy") {
    title = "Fail-closed cross-lineage privacy isolation"
    statement = "Private sibling memories (self_core, agent-scoped facts, amendments, and non-group episodes) are never leaked across lineages via boot, search, fact hints, integrity reports, or external rerankers."
    category = "security"
    scope = [ref.component("storage"), ref.component("integrity"), ref.component("embedder"), ref.component("mcp_server")]
}

ael.Invariant("tamper_evident_chain_and_anchor") {
    title = "Hash-chain and external anchor tamper detection"
    statement = "Any out-of-band SQLite edit, deletion, seq renumbering, HMAC-to-SHA256 downgrade, snapshot erasure, or DB rollback breaks verification and cannot be silently laundered by subsequent normal writes."
    category = "security"
    scope = [ref.component("integrity"), ref.component("storage")]
}

ael.Invariant("v2_digest_preservation_on_v4") {
    title = "Conditional v2+rigor1 sealing preserves v2 and v1.4.3 privacy digests"
    statement = "Migrating from Schema v4 to v5 preserves existing v2 and v1.4.3 discreet privacy chain digests byte-for-byte; rigor fields enter the canonical hash only when non-empty and compose unambiguously with v1.4.3 privacy suffixes."
    category = "consistency"
    scope = [ref.component("integrity"), ref.component("storage"), ref.component("rigor")]
}

ael.Invariant("soul_boundary_exempt_from_rigor") {
    title = "Soul boundary exempts identity and relational memories from rigor gating by default"
    statement = "Even in strict rigor mode, self_model, relational, creative, group_event, user, and private identity/voice memories are exempt by default unless explicitly opted in via [rigor] configuration."
    category = "safety"
    scope = [ref.component("config"), ref.component("rigor"), ref.component("storage")]
}

ael.Invariant("transactional_consolidation_atomicity") {
    title = "Transactional chapter consolidation rollback"
    statement = "Chapter consolidation validates all source episodes and commits the chapter, episode links, and integrity seal atomically or rolls back cleanly on duplicate or invalid inputs."
    category = "consistency"
    scope = [ref.component("storage")]
}

ael.Invariant("brief_hard_inline_ceiling") {
    title = "Hard Stage 1 byte ceiling never exceeded"
    statement = "Rendered Stage 1 boot briefs stay at or below the active brief byte budget (clamped between 2048 and 49152 bytes) without dropping required Stage 2 continuation pointers."
    category = "budget"
    scope = [ref.component("brief"), ref.component("storage")]
}

# =============================================================================
# Reasoning — Decisions, Tradeoffs, Assumptions
# =============================================================================

ael.Decision("pure_foundation_leaves") {
    title = "Keep config, embedder, and brief free of storage and transport coupling"
    statement = "config/models, embedder/reranker, and brief renderer do not import storage, daemon, or MCP transports."
    rationale = "Keeping leaf primitives pure prevents circular layering, ensures rerankers never pull private rows directly from SQLite, and keeps brief rendering deterministic and unit-testable."
    governs = [ref.component("config"), ref.component("embedder"), ref.component("brief")]
    rejected_alternatives = {
        storage_inside_brief = "Would couple byte-budget formatting to SQLite locks and complicate Stage 2 RAM caching."
        db_access_in_reranker = "Would let external reranker HTTP clients accidentally read unfiltered private sibling records."
    }
}

ael.Decision("two_stage_ram_boot") {
    title = "Pre-render Stage 2 boot context in RAM behind an 8 KiB Stage 1 brief"
    statement = "Stage 1 boot renders within an 8 KiB default soft/hard ceiling and caches Stage 2 multi-harness context in memory keyed by generation signature."
    rationale = "Antigravity and Codex harnesses truncate inline MCP responses around 10 KiB; pre-rendering Stage 2 avoids a second SQLite read lock while preserving full multi-harness recall."
    governs = [ref.component("brief"), ref.component("storage")]
    rejected_alternatives = {
        single_unbounded_boot = "Clipped silently by host MCP inline output limits, losing active sessions and facts."
        recompute_stage2_from_db = "Doubles cold-boot SQLite lock pressure across concurrent agent invocations."
    }
}

ael.Decision("external_monotonic_anchor") {
    title = "Store monotonic integrity heads outside SQLite backups"
    statement = "Per-scope monotonic chain heads live in .integrity_heads.json outside chronicle.db and outside DB backup archives."
    rationale = "An attacker or stale restore replacing chronicle.db with an older self-consistent copy would otherwise pass in-DB chain verification."
    governs = [ref.component("integrity"), ref.component("backup")]
    rejected_alternatives = {
        in_db_only_heads = "Cannot detect full-file SQLite rollback to an older valid backup."
    }
}

ael.Decision("conditional_v2_rigor1_sealing") {
    title = "Conditionally append rigor fields only when populated"
    statement = "Schema v5 keeps canonical v2 and v1.4.3 discreet digests unchanged for rows with empty rigor fields and extends the digest payload with episode:v2+rigor1 only when rigor metadata is present."
    rationale = "Upgrading existing v1.3.x/v1.4.x databases to Schema v5 must not invalidate historical integrity chains or require a destructive reseal."
    governs = [ref.component("integrity"), ref.component("rigor"), ref.component("storage")]
    rejected_alternatives = {
        mandatory_v4_reseal = "Breaks continuity of historical seals and looks indistinguishable from mass tampering."
    }
}

ael.Decision("soul_boundary_exemption") {
    title = "Exempt personal identity and relational categories from rigor enforcement by default"
    statement = "Rigor enforcement applies to configured empirical/engineering/research claims and explicitly exempts self_model and relational memories by default."
    rationale = "Autobiographical memory carries subjective identity and bonding history that cannot and should not require falsification citations."
    governs = [ref.component("config"), ref.component("rigor")]
    rejected_alternatives = {
        uniform_strict_rigor = "Would reject personal milestones and break autobiographical voice continuity."
    }
}

ael.Decision("degrade_to_fts_on_ml_failure") {
    title = "Degrade gracefully to FTS5 when ONNX, HTTP embedder, or reranker fails"
    statement = "Checksum mismatch, missing ORT library, or HTTP embedder/reranker timeouts fall back to FTS5 or RRF ordering instead of failing memory recall."
    rationale = "An agent must never lose autobiographical recall because a local model file is absent or a remote endpoint timed out."
    governs = [ref.component("embedder"), ref.component("storage")]
    rejected_alternatives = {
        hard_fail_without_embeddings = "Bricks cold boot and search in offline or minimal environments."
    }
}

ael.Tradeoff("boot_density_vs_completeness") {
    title = "Stage 1 inline safety vs single-call completeness"
    statement = "Capping Stage 1 boot at 8 KiB prevents MCP host truncation at the cost of requiring an extra sub-millisecond Stage 2 continuation call on rich chronicles."
    rationale = "Preserving deterministic delivery beneath host MCP inline truncation cliffs outweighs saving one sub-millisecond RAM-cached continuation call."
    via = [ref.decision("two_stage_ram_boot")]
    sides = [
        ael.TradeoffSide {
            item = ref.requirement("two_stage_boot_ceiling")
            direction = "improves"
            explanation = "Guarantees Stage 1 never hits host 10 KiB inline truncation."
            measures = [ref.measure("stage1_brief_bytes")]
        }
        ael.TradeoffSide {
            item = ref.requirement("multilineage_autobiographical_memory")
            direction = "degrades"
            explanation = "Full crew summaries, overflow anchors, and 24h active sessions shift to Stage 2."
        }
    ]
}

ael.Assumption("local_filesystem_owner_trust") {
    title = "Local user OS account protects key and anchor file permissions"
    statement = "Kiroku assumes the local OS user controls filesystem permissions for the HMAC key, HTTP bearer token, and .integrity_heads.json; epistemic integrity provides tamper-evidence rather than hostile-root DRM."
    if_broken = "A process running as the same local user with access to both key material and anchor file could forge a reseal."
}

# =============================================================================
# Architecture — Interfaces, Components, States
# =============================================================================

ael.Interface("mcp_jsonrpc") {
    title = "Kiroku MCP JSON-RPC 2.0 tool interface"
    statement = "Exposes the 11 Kiroku MCP tools (boot, timeline, search, read, record, fact_set, consolidate, core_update, amend, agents, pending) over stdio and Streamable HTTP."
    mechanism = "wire"
    compatibility = "Additive optional parameters; explicit agent_id lineage guard required for multi-model harnesses."
    preserves = [ref.invariant("fail_closed_lineage_privacy")]
}

ael.Interface("http_mcp_wire") {
    title = "Streamable HTTP MCP endpoint"
    statement = "Loopback HTTP/1.1 JSON-RPC and session transport authenticated by bearer token."
    mechanism = "wire"
    compatibility = "MCP Streamable HTTP protocol versioned via MCP_PROTOCOL_VERSION."
}

ael.Interface("daemon_ipc") {
    title = "Local daemon Unix-socket IPC"
    statement = "Framing envelope between CLI/stdio proxy invocations and the shared single-writer local Kiroku daemon."
    mechanism = "wire"
    compatibility = "Build signature checked on connect; mismatched daemon binaries are restarted cleanly."
}

ael.Interface("sqlite_schema") {
    title = "Kiroku SQLite WAL schema (v1..v5)"
    statement = "Versioned SQLite database schema covering core_memory, episodes, chapters, facts, raw_index (with transparent Zstd content compression and contentless-delete raw_index_fts), chunked compact embeddings (i8/f16/f32), kv_meta, integrity_ledger, and v5 rigor tables."
    mechanism = "format"
    compatibility = "Forward-only versioned migrations with pre-migration backup and downgrade refusal."
    preserves = [ref.invariant("tamper_evident_chain_and_anchor"), ref.invariant("v2_digest_preservation_on_v4")]
}

ael.Interface("integrity_anchor_format") {
    title = "External monotonic integrity anchor JSON"
    statement = "Atomic lock-guarded .integrity_heads.json file storing per-scope monotonic chain heads and optional HMAC."
    mechanism = "format"
    preserves = [ref.invariant("tamper_evident_chain_and_anchor")]
}

ael.Component("config") {
    title = "Configuration and Domain Models"
    statement = "Owns ChronicleConfig, path/alias/timezone resolution, backup/sleep/search/rigor config sections, rigor soul-boundary predicates, and canonical memory data models."
    forbids = [
        ael.Forbid(ref.component("storage")) {per = [ref.decision("pure_foundation_leaves")]}
        ael.Forbid(ref.component("mcp_server")) {per = [ref.decision("pure_foundation_leaves")]}
        ael.Forbid(ref.component("daemon")) {per = [ref.decision("pure_foundation_leaves")]}
        ael.Forbid(ref.component("backup")) {per = [ref.decision("pure_foundation_leaves")]}
    ]
    preserves = [ref.invariant("soul_boundary_exempt_from_rigor")]
}

ael.Component("embedder") {
    title = "Embeddings and Reranker"
    statement = "Computes local ONNX (ort) or HTTP OpenAI-compatible chunk embeddings and optional cross-encoder reranking with retry and graceful degradation."
    uses = [ael.Use(ref.component("config")) {purpose = "Reads embedder/reranker config, prefixes, and ORT paths"}]
    forbids = [
        ael.Forbid(ref.component("storage")) {per = [ref.decision("pure_foundation_leaves")]}
        ael.Forbid(ref.component("mcp_server")) {per = [ref.decision("pure_foundation_leaves")]}
        ael.Forbid(ref.component("daemon")) {per = [ref.decision("pure_foundation_leaves")]}
    ]
    satisfies = [ref.requirement("hybrid_semantic_recall")]
    preserves = [ref.invariant("fail_closed_lineage_privacy")]
}

ael.Component("brief") {
    title = "Two-Stage Boot Brief Renderer"
    statement = "Formats Tier 1/2/3 cold-boot briefs, selects prioritized anchors under soft/hard byte budgets, and renders pre-cached Stage 2 multi-harness context."
    uses = [ael.Use(ref.component("config")) {purpose = "Reads default/min/max brief byte budgets"}]
    forbids = [
        ael.Forbid(ref.component("storage")) {per = [ref.decision("pure_foundation_leaves")]}
        ael.Forbid(ref.component("mcp_server")) {per = [ref.decision("pure_foundation_leaves")]}
        ael.Forbid(ref.component("daemon")) {per = [ref.decision("pure_foundation_leaves")]}
    ]
    satisfies = [ref.requirement("two_stage_boot_ceiling")]
    preserves = [ref.invariant("brief_hard_inline_ceiling")]
}

ael.Component("integrity") {
    title = "Epistemic Integrity Engine"
    statement = "Computes canonical v2 and conditional v2+rigor1 digests (composing cleanly with v1.4.3 privacy fields), seals append-only hash chains and raw_index XOR accumulators, manages external monotonic anchors, and diffs tamper evidence."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Reads integrity algorithm, key, and anchor paths"}
        ael.Use(ref.component("daemon")) {purpose = "Uses cross-process file locking for atomic anchor updates"}
    ]
    forbids = [
        ael.Forbid(ref.component("mcp_server")) {per = [ref.decision("external_monotonic_anchor")]}
        ael.Forbid(ref.component("extractor")) {per = [ref.decision("external_monotonic_anchor")]}
    ]
    implements = [ref.interface("integrity_anchor_format")]
    satisfies = [ref.requirement("epistemic_integrity_chain")]
    preserves = [
        ref.invariant("tamper_evident_chain_and_anchor")
        ref.invariant("v2_digest_preservation_on_v4")
        ref.invariant("fail_closed_lineage_privacy")
    ]
}

ael.Component("rigor") {
    title = "Research Rigor and Genealogy Engine"
    statement = "Validates epistemic metadata writes and transitions, detects circular corroboration in evidence graphs, audits drift and tag entropy, and generates taste-driven eureka sleep cues."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Checks rigor mode (off/advisory/strict) and soul-boundary rules"}
        ael.Use(ref.component("embedder")) {purpose = "Decodes stored chunk vectors for semantic eureka/drift similarity"}
        ael.Use(ref.component("integrity")) {purpose = "Seals epistemic transition records and checks promotion boundaries"}
    ]
    forbids = [
        ael.Forbid(ref.component("mcp_server")) {per = [ref.decision("soul_boundary_exemption")]}
        ael.Forbid(ref.component("daemon")) {per = [ref.decision("soul_boundary_exemption")]}
        ael.Forbid(ref.component("extractor")) {per = [ref.decision("soul_boundary_exemption")]}
    ]
    satisfies = [ref.requirement("research_rigor_layer")]
    preserves = [
        ref.invariant("soul_boundary_exempt_from_rigor")
        ref.invariant("v2_digest_preservation_on_v4")
        ref.invariant("fail_closed_lineage_privacy")
    ]
}

ael.Component("extractor") {
    title = "Multi-Harness Transcript Extractor"
    statement = "Parses and deduplicates verbatim session transcripts across Antigravity, Claude Code, Codex, Cursor, OpenCode, Grok, Hermes, Pi/OMP, and T3 StateV2, inferring lineage attribution."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Resolves harness paths, workspace aliases, and model-to-lineage rules"}
        ael.Use(ref.component("storage")) {purpose = "Normalizes timestamps and local dates consistently with SQLite"}
    ]
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
}

ael.Component("storage") {
    title = "Chronicle SQLite Storage Engine"
    statement = "Owns ChronicleStore, SQLite WAL connections, versioned v1..v5 migrations, FTS5 + f32/int8 vector + rerank search, bi-temporal facts, chapter consolidation, rigor wiring, and RAM-cached Two-Stage Boot slabs."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Reads DB paths, scopes, and runtime configuration"}
        ael.Use(ref.component("embedder")) {purpose = "Embeds chunks and runs optional privacy-filtered reranking"}
        ael.Use(ref.component("integrity")) {purpose = "Seals every semantic/raw write transactionally and verifies chains"}
        ael.Use(ref.component("rigor")) {purpose = "Validates opt-in rigor writes, genealogy, drift audits, and eureka cues"}
        ael.Use(ref.component("extractor")) {purpose = "Ingests extracted raw transcript turns"}
        ael.Use(ref.component("backup")) {purpose = "Creates pre-migration safety backups before schema upgrades"}
        ael.Use(ref.component("daemon")) {purpose = "Coordinates daemon lifecycle and build checks"}
        ael.Use(ref.component("cli_setup")) {purpose = "Checks update cache and post-upgrade advisories"}
    ]
    implements = [ref.interface("sqlite_schema")]
    satisfies = [
        ref.requirement("multilineage_autobiographical_memory")
        ref.requirement("hybrid_semantic_recall")
        ref.requirement("two_stage_boot_ceiling")
        ref.requirement("research_rigor_layer")
    ]
    preserves = [
        ref.invariant("fail_closed_lineage_privacy")
        ref.invariant("tamper_evident_chain_and_anchor")
        ref.invariant("v2_digest_preservation_on_v4")
        ref.invariant("soul_boundary_exempt_from_rigor")
        ref.invariant("transactional_consolidation_atomicity")
        ref.invariant("brief_hard_inline_ceiling")
    ]
}

ael.Component("backup") {
    title = "3-2-1 Backup and Verified Restore"
    statement = "Performs atomic SQLite online backups, slim snapshots, external NVMe/LaCie mirroring, offsite git vault sync, pre-migration backups, and integrity-verified restore."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Reads backup targets, mount roots, and vault settings"}
        ael.Use(ref.component("storage")) {purpose = "Opens SQLite online backup sources and verified restore stores"}
        ael.Use(ref.component("integrity")) {purpose = "Records restore checkpoints and verifies restored chains"}
        ael.Use(ref.component("extractor")) {purpose = "Backs up raw transcript replays"}
        ael.Use(ref.component("daemon")) {purpose = "Coordinates lock safety with running daemon"}
    ]
    satisfies = [ref.requirement("three_two_one_backup_restore")]
}

ael.Component("mcp_server") {
    title = "MCP JSON-RPC and Streamable HTTP Server"
    statement = "Dispatches the 11 Kiroku MCP tools with strict argument validation over stdio JSON-RPC and loopback bearer-authenticated Streamable HTTP."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Loads HTTP bind, bearer token path, and agent defaults"}
        ael.Use(ref.component("brief")) {purpose = "Clips responses and renders two-stage boot payloads"}
        ael.Use(ref.component("storage")) {purpose = "Executes memory reads, writes, searches, and integrity actions"}
    ]
    implements = [ref.interface("mcp_jsonrpc"), ref.interface("http_mcp_wire")]
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
    preserves = [ref.invariant("fail_closed_lineage_privacy")]
}

ael.Component("daemon") {
    title = "Shared Local Daemon and Scheduler"
    statement = "Runs the single-instance Unix-socket daemon, file lock, 60s transcript watcher tick, stale embedding refresh, autonomous sleep consolidation, and background workers."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Reads daemon socket, intervals, and harness settings"}
        ael.Use(ref.component("storage")) {purpose = "Maintains shared ChronicleStore and RAM boot cache"}
        ael.Use(ref.component("extractor")) {purpose = "Runs periodic multi-harness extraction"}
        ael.Use(ref.component("integrity")) {purpose = "Checks anchor/ledger integrity during daemon lifecycle"}
        ael.Use(ref.component("mcp_server")) {purpose = "Routes stdio/HTTP MCP JSON-RPC calls to shared store"}
        ael.Use(ref.component("cli_setup")) {purpose = "Builds harness sleep commands and checks setup state"}
    ]
    implements = [ref.interface("daemon_ipc")]
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
}

ael.Component("cli_setup") {
    title = "CLI, Setup, Doctor, and Library Root"
    statement = "Provides the clap CLI entrypoint, hardware-aware init & curated ONNX downloads, doctor diagnostics, Hermes MCP & MemoryProvider plugin installation, hermetic sleep runners, workspace aliases, and crate exports."
    uses = [
        ael.Use(ref.component("config")) {purpose = "Loads and writes config.toml and aliases"}
        ael.Use(ref.component("storage")) {purpose = "Runs CLI queries, migrations, and verification"}
        ael.Use(ref.component("brief")) {purpose = "Renders CLI boot briefs"}
        ael.Use(ref.component("embedder")) {purpose = "Probes and downloads curated ONNX model assets"}
        ael.Use(ref.component("integrity")) {purpose = "Runs CLI verify/acknowledge/reseal commands"}
        ael.Use(ref.component("rigor")) {purpose = "Reports tag-entropy and rigor diagnostics in doctor and sleep prompts"}
        ael.Use(ref.component("extractor")) {purpose = "Runs backfill preparation and lineage digests"}
        ael.Use(ref.component("backup")) {purpose = "Executes CLI backup, restore, and status commands"}
        ael.Use(ref.component("mcp_server")) {purpose = "Starts Streamable HTTP MCP server or HTTP bridge"}
        ael.Use(ref.component("daemon")) {purpose = "Starts, stops, and checks shared daemon status"}
        ael.Use(ref.component("hermes_plugin")) {purpose = "Embeds and installs the zero-dependency Hermes MemoryProvider plugin"}
    ]
}

ael.Component("hermes_plugin") {
    title = "Hermes Agent Native MemoryProvider Plugin"
    statement = "Zero-dependency Python stdlib MemoryProvider plugin exposing Kiroku natively in Hermes Desktop with Tier 1 boot injection, per-turn hybrid prefetch, and all 11 tools over Unix socket or HMAC Streamable HTTP."
    uses = [
        ael.Use(ref.component("daemon")) {purpose = "Connects directly to the shared Unix-socket daemon", via = [ref.interface("daemon_ipc")]}
        ael.Use(ref.component("mcp_server")) {purpose = "Calls Kiroku MCP tools over JSON-RPC or KirokuHMAC-SHA256 HTTP", via = [ref.interface("mcp_jsonrpc"), ref.interface("http_mcp_wire")]}
    ]
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
    preserves = [ref.invariant("fail_closed_lineage_privacy")]
}

ael.Component("release_gate") {
    title = "Black-Box E2E Release Gate"
    statement = "Exercises a freshly compiled kiroku binary end-to-end over CLI, stdio MCP, HTTP MCP, background daemon, and real-database staging latency budgets."
    uses = [
        ael.Use(ref.component("cli_setup")) {purpose = "Invokes compiled kiroku CLI binary as a black box"}
        ael.Use(ref.component("mcp_server")) {purpose = "Exercises stdio and HTTP MCP tool exchanges", via = [ref.interface("mcp_jsonrpc"), ref.interface("http_mcp_wire")]}
        ael.Use(ref.component("daemon")) {purpose = "Starts, waits for, and stops the live daemon"}
    ]
}

ael.Component("desktop_prototype") {
    title = "Kiroku Chronicle Desktop (Tauri v2)"
    statement = "Zero-SQLite Tauri v2 desktop companion communicating exclusively through the daemon's read-only chronicle/* JSON-RPC interface (peer-UID verified Unix socket or authenticated loopback HTTP) and redacted config.toml snapshots."
    uses = [
        ael.Use(ref.component("daemon")) {purpose = "Queries chronicle state exclusively over read-only daemon RPC without opening chronicle.db directly", via = [ref.interface("daemon_ipc")]}
    ]
}

# States

ael.State(ref.component("storage"), "chronicle_db") {
    title = "Chronicle SQLite WAL database"
    statement = "Primary durable store (kiroku.db / legacy chronicle.db) holding core memory, episodes, chapters, facts, raw_index, embeddings_v3, integrity_ledger, and v5 rigor tables."
    form = "store"
    persistence = "disk"
    access = "owner_only"
    concurrency = "mvcc"
    consistency = "ACID WAL transactions; semantic mutations and integrity ledger entries commit atomically."
    preserves = [ref.invariant("transactional_consolidation_atomicity"), ref.invariant("tamper_evident_chain_and_anchor"), ref.invariant("v2_digest_preservation_on_v4")]
}

ael.State(ref.component("storage"), "boot_stage2_cache") {
    title = "Pre-rendered Stage 2 boot RAM cache"
    statement = "In-memory cache of pre-rendered Stage 2 multi-harness context slabs keyed by DB generation signature."
    form = "cache"
    persistence = "memory"
    access = "owner_only"
    concurrency = "mutex"
    derived_from = ref.component("storage").state("chronicle_db")
    invalidation = "Invalidated via bump_boot_cache_gen on every memory mutation."
    preserves = [ref.invariant("brief_hard_inline_ceiling")]
}

ael.State(ref.component("integrity"), "integrity_anchor") {
    title = "External monotonic integrity anchor"
    statement = "Lock-protected .integrity_heads.json file stored outside SQLite backups to detect database rollback or tail truncation."
    form = "log"
    persistence = "disk"
    access = "owner_only"
    concurrency = "mutex"
    preserves = [ref.invariant("tamper_evident_chain_and_anchor")]
}

ael.State(ref.component("mcp_server"), "http_sessions") {
    title = "Streamable HTTP MCP session table"
    statement = "Bounded in-memory session table (MAX_SESSIONS) tracking active Streamable HTTP MCP client sessions."
    form = "pool"
    persistence = "memory"
    access = "owner_only"
    concurrency = "mutex"
}

ael.State(ref.component("rigor"), "epistemic_claim_lifecycle") {
    title = "Epistemic status lifecycle"
    statement = "Tracked epistemic state of a research claim across speculation, inferred, confirmed, and refuted statuses."
    form = "model"
    persistence = "disk"
    access = "shared_read"
    concurrency = "mvcc"
    phases = ["speculation", "inferred", "confirmed", "refuted"]
    transitions = [
        ael.Transition {from = "speculation", to = "inferred", via = [ref.component("rigor").operation("validate_rigor_amend_transition")], condition = "Supporting reasoning or derived evidence recorded"}
        ael.Transition {from = "speculation", to = "confirmed", via = [ref.component("rigor").operation("validate_rigor_amend_transition")], condition = "Direct verifying evidence_ref supplied"}
        ael.Transition {from = "inferred", to = "confirmed", via = [ref.component("rigor").operation("validate_rigor_amend_transition")], condition = "Direct verifying evidence_ref supplied"}
        ael.Transition {from = "confirmed", to = "refuted", via = [ref.component("rigor").operation("validate_rigor_amend_transition")], condition = "Decisive counter-evidence recorded"}
        ael.Transition {from = "inferred", to = "refuted", via = [ref.component("rigor").operation("validate_rigor_amend_transition")], condition = "Inference disproven by evidence"}
        ael.Transition {from = "speculation", to = "refuted", via = [ref.component("rigor").operation("validate_rigor_amend_transition")], condition = "Speculation disproven by evidence"}
        ael.Transition {from = "refuted", to = "confirmed", via = [ref.component("rigor").operation("validate_rigor_amend_transition")], condition = "Fresh confirming evidence_ref supplied; stale rival_refutation cleared"}
    ]
}

# =============================================================================
# Behavior — Operations and Flows
# =============================================================================

ael.Operation(ref.component("storage"), "boot") {
    title = "Cold-boot memory pyramid"
    statement = "Verifies all integrity scopes inside a WAL read snapshot, renders Stage 1 within budget, and caches Stage 2 multi-harness context in RAM."
    reads = [ref.component("storage").state("chronicle_db"), ref.component("storage").state("boot_stage2_cache")]
    writes = [ref.component("storage").state("boot_stage2_cache")]
    calls = [ref.component("integrity").operation("verify_integrity")]
    effects = ael.EffectSpec {has = ["io"]}
    errors = {
        integrity_tampered = "Surfaces tamper alert with fail-closed redaction rather than silently hiding or crashing."
    }
    satisfies = [ref.requirement("two_stage_boot_ceiling"), ref.requirement("multilineage_autobiographical_memory")]
    preserves = [ref.invariant("fail_closed_lineage_privacy"), ref.invariant("brief_hard_inline_ceiling")]
}

ael.Operation(ref.component("brief"), "render_boot_two_stage") {
    title = "Render Stage 1 and Stage 2 boot briefs"
    statement = "Deterministically formats Stage 1 under the configured byte budget and produces the pre-rendered Stage 2 continuation payload."
    effects = ael.EffectSpec {forbids = ["io", "blocking"]}
    satisfies = [ref.requirement("two_stage_boot_ceiling")]
    preserves = [ref.invariant("brief_hard_inline_ceiling")]
}

ael.Operation(ref.component("storage"), "record_episode") {
    title = "Record attributed episode"
    statement = "Validates lineage and optional rigor metadata, inserts the episode and causal/evidence links, updates FTS5/embeddings, seals the integrity chain, and bumps the boot cache."
    writes = [ref.component("storage").state("chronicle_db"), ref.component("storage").state("boot_stage2_cache")]
    calls = [
        ref.component("rigor").operation("validate_rigor_write")
        ref.component("integrity").operation("seal_episode")
    ]
    effects = ael.EffectSpec {has = ["io"]}
    errors = {
        rigor_rejected = "In strict mode on in-scope empirical categories, rejects missing epistemic_status or unreferenced confirmed claims without writing."
    }
    satisfies = [ref.requirement("multilineage_autobiographical_memory"), ref.requirement("research_rigor_layer")]
    preserves = [
        ref.invariant("fail_closed_lineage_privacy")
        ref.invariant("tamper_evident_chain_and_anchor")
        ref.invariant("soul_boundary_exempt_from_rigor")
        ref.invariant("v2_digest_preservation_on_v4")
    ]
}

ael.Operation(ref.component("storage"), "fact_set") {
    title = "Set or supersede bi-temporal fact"
    statement = "Upserts a bi-temporal fact, validates optional rigor metadata, closes superseded valid_until ranges, checks privacy-safe collision hints, and seals the mutation."
    writes = [ref.component("storage").state("chronicle_db"), ref.component("storage").state("boot_stage2_cache")]
    calls = [ref.component("rigor").operation("validate_rigor_write")]
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("multilineage_autobiographical_memory"), ref.requirement("research_rigor_layer")]
    preserves = [ref.invariant("fail_closed_lineage_privacy"), ref.invariant("soul_boundary_exempt_from_rigor")]
}

ael.Operation(ref.component("storage"), "consolidate_chapter") {
    title = "Consolidate episodes into chapter"
    statement = "Creates a chapter from underlying episodes inside a single SQLite transaction, rolling back completely if any episode ID is duplicate or invalid."
    writes = [ref.component("storage").state("chronicle_db"), ref.component("storage").state("boot_stage2_cache")]
    effects = ael.EffectSpec {has = ["io"]}
    errors = {
        duplicate_episode_id = "Rolls back the entire SQLite transaction; no partial chapter or ledger entry persists."
    }
    satisfies = [ref.requirement("multilineage_autobiographical_memory")]
    preserves = [ref.invariant("transactional_consolidation_atomicity")]
}

ael.Operation(ref.component("storage"), "search") {
    title = "Hybrid semantic and FTS5 search"
    statement = "Fuses FTS5 BM25 and chunk-level vector similarity via RRF, applies privacy/scope filters, and optionally reranks non-private candidates."
    reads = [ref.component("storage").state("chronicle_db")]
    calls = [ref.component("embedder").operation("rerank")]
    effects = ael.EffectSpec {has = ["io"]}
    errors = {
        embedder_or_reranker_unavailable = "Degrades transparently to FTS5 or pre-rerank RRF order."
    }
    satisfies = [ref.requirement("hybrid_semantic_recall")]
    preserves = [ref.invariant("fail_closed_lineage_privacy")]
}

ael.Operation(ref.component("embedder"), "rerank") {
    title = "Cross-encoder rerank public candidates"
    statement = "Reranks pre-filtered non-private search windows via Cohere/TEI HTTP APIs, halving batch size on too-large errors and falling back cleanly on timeout."
    effects = ael.EffectSpec {has = ["io"]}
    errors = {
        timeout_or_http_error = "Returns error so storage preserves deterministic RRF ranking."
    }
    satisfies = [ref.requirement("hybrid_semantic_recall")]
    preserves = [ref.invariant("fail_closed_lineage_privacy")]
}

ael.Operation(ref.component("integrity"), "verify_integrity") {
    title = "Verify all integrity chains and external anchor"
    statement = "Audits every semantic scope chain, snapshot_gz blob, raw_index XOR accumulator, and .integrity_heads.json anchor with fail-closed cross-agent redaction."
    reads = [ref.component("integrity").state("integrity_anchor")]
    effects = ael.EffectSpec {has = ["io"]}
    errors = {
        tamper_detected = "Returns structured tamper report with dual-region diffs for own/group items and redacted summaries for private sibling items."
    }
    satisfies = [ref.requirement("epistemic_integrity_chain")]
    preserves = [ref.invariant("tamper_evident_chain_and_anchor"), ref.invariant("fail_closed_lineage_privacy")]
}

ael.Operation(ref.component("integrity"), "seal_episode") {
    title = "Seal episode into hash chain"
    statement = "Computes canonical v2 or conditional v2+rigor1 content digest (including optional v1.4.3 privacy fields), compresses forensic snapshot_gz, appends integrity_ledger entry, and updates the external anchor."
    writes = [ref.component("integrity").state("integrity_anchor")]
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("epistemic_integrity_chain")]
    preserves = [ref.invariant("tamper_evident_chain_and_anchor"), ref.invariant("v2_digest_preservation_on_v4")]
}

ael.Operation(ref.component("integrity"), "acknowledge_integrity") {
    title = "Acknowledge verified tamper state"
    statement = "Records an explicit agent acknowledgment or advances the recovery lifecycle without silently erasing forensic audit history."
    writes = [ref.component("integrity").state("integrity_anchor")]
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("epistemic_integrity_chain")]
    preserves = [ref.invariant("tamper_evident_chain_and_anchor")]
}

ael.Operation(ref.component("rigor"), "validate_rigor_write") {
    title = "Validate rigor metadata on write"
    statement = "Checks epistemic status and evidence references according to off/advisory/strict mode while exempting soul-boundary categories."
    effects = ael.EffectSpec {forbids = ["io", "blocking"]}
    satisfies = [ref.requirement("research_rigor_layer")]
    preserves = [ref.invariant("soul_boundary_exempt_from_rigor")]
}

ael.Operation(ref.component("rigor"), "validate_rigor_amend_transition") {
    title = "Validate epistemic status transition on amend"
    statement = "Validates epistemic and investigation status transitions, blocking stale evidence reuse on refuted->confirmed promotions and evidence stripping on confirmed claims."
    effects = ael.EffectSpec {forbids = ["io", "blocking"]}
    satisfies = [ref.requirement("research_rigor_layer")]
    preserves = [ref.invariant("soul_boundary_exempt_from_rigor")]
}

ael.Operation(ref.component("mcp_server"), "handle_jsonrpc_message") {
    title = "Handle MCP JSON-RPC tool request"
    statement = "Parses JSON-RPC 2.0 envelopes, enforces tool schemas and lineage identity, and dispatches to ChronicleStore."
    interface = ref.interface("mcp_jsonrpc")
    calls = [
        ref.component("storage").operation("boot")
        ref.component("storage").operation("record_episode")
        ref.component("storage").operation("fact_set")
        ref.component("storage").operation("consolidate_chapter")
        ref.component("storage").operation("search")
    ]
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
    preserves = [ref.invariant("fail_closed_lineage_privacy")]
}

ael.Operation(ref.component("mcp_server"), "handle_http_connection") {
    title = "Serve Streamable HTTP MCP connection"
    statement = "Enforces loopback host checks, bearer token constant-time verification, body/header limits, and session routing before forwarding JSON-RPC."
    interface = ref.interface("http_mcp_wire")
    reads = [ref.component("mcp_server").state("http_sessions")]
    writes = [ref.component("mcp_server").state("http_sessions")]
    calls = [ref.component("mcp_server").operation("handle_jsonrpc_message")]
    effects = ael.EffectSpec {has = ["io"]}
    errors = {
        unauthorized = "Rejects invalid or missing bearer token with 401 without touching ChronicleStore."
        oversized_payload = "Rejects requests exceeding MAX_HEADER_BYTES or MAX_BODY_BYTES."
    }
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
}

ael.Operation(ref.component("extractor"), "extract_all_harnesses") {
    title = "Extract transcripts from configured harnesses"
    statement = "Incrementally scans configured harness transcript directories and databases, filtering injected prompt wrappers and inferring model lineage."
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
}

ael.Operation(ref.component("daemon"), "run_watcher_tick") {
    title = "Periodic daemon watcher tick"
    statement = "Runs periodic transcript extraction, stale embedding refresh, and maintenance checks under the shared daemon lock."
    calls = [ref.component("extractor").operation("extract_all_harnesses")]
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("multi_harness_and_mcp_access")]
}

ael.Operation(ref.component("backup"), "backup_chronicle") {
    title = "Run 3-2-1 chronicle backup"
    statement = "Executes atomic SQLite online backup, builds slim snapshots, mirrors to external mounts, and syncs offsite git vault."
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("three_two_one_backup_restore")]
}

ael.Operation(ref.component("backup"), "restore_chronicle") {
    title = "Restore chronicle with integrity verification"
    statement = "Restores a chronicle snapshot, verifies chain integrity, and records a restore checkpoint in the integrity ledger."
    calls = [ref.component("integrity").operation("verify_integrity")]
    effects = ael.EffectSpec {has = ["io"]}
    satisfies = [ref.requirement("three_two_one_backup_restore")]
}

ael.Operation(ref.component("release_gate"), "run_blackbox_e2e") {
    title = "Execute black-box E2E release gate"
    statement = "Verifies compiled binary behavior end-to-end across CLI, stdio MCP, HTTP MCP, daemon lifecycle, and real-DB latency staging."
    effects = ael.EffectSpec {has = ["io", "blocking"]}
}

ael.Operation(ref.component("desktop_prototype"), "open_readonly") {
    title = "Query chronicle via daemon read-only RPC"
    statement = "Routes all Kiroku Chronicle desktop reads exclusively through the daemon's read-only chronicle/* JSON-RPC interface over peer-UID verified Unix sockets or authenticated loopback HTTP, with rusqlite compiled out of desktop-data so the daemon owns chronicle.db exclusively."
    interface = ref.interface("daemon_ipc")
    effects = ael.EffectSpec {has = ["io"]}
}

# Flows

ael.Flow("two_stage_boot_flow") {
    title = "Two-stage cold-boot recall flow"
    statement = "Handles an agent's Stage 1 kiroku_boot request, verifies integrity, formats within 8 KiB, caches Stage 2 in RAM, and serves Stage 2 continuation."
    mode = "pipeline"
    trigger = "Agent calls kiroku_boot at conversation Turn 1"
    steps = [
        ael.Step(ref.component("mcp_server").operation("handle_jsonrpc_message")) {action = "Validate agent_id and dispatch boot"}
        ael.Step(ref.component("integrity").operation("verify_integrity")) {action = "Audit all scopes inside WAL read snapshot"}
        ael.Step(ref.component("brief").operation("render_boot_two_stage")) {action = "Format Stage 1 <= budget and pre-render Stage 2"}
        ael.Step(ref.component("storage").operation("boot")) {action = "Cache Stage 2 slab in RAM and emit Stage 1 brief"}
    ]
    satisfies = [ref.requirement("two_stage_boot_ceiling")]
    preserves = [ref.invariant("brief_hard_inline_ceiling"), ref.invariant("fail_closed_lineage_privacy")]
}

ael.Flow("daemon_watcher_loop") {
    title = "Background daemon watcher loop"
    statement = "Continuously ingests cross-harness transcripts, refreshes stale embeddings, and schedules autonomous sleep and 3-2-1 backups."
    mode = "loop"
    trigger = "60-second timer tick in shared Kiroku daemon"
    steps = [
        ael.Step(ref.component("daemon").operation("run_watcher_tick")) {action = "Run scheduled extraction and embedding refresh"}
        ael.Step(ref.component("extractor").operation("extract_all_harnesses")) {action = "Ingest new turns across configured harnesses"}
        ael.Step(ref.component("backup").operation("backup_chronicle")) {action = "Run periodic 3-2-1 snapshot and vault sync"}
    ]
    satisfies = [ref.requirement("multi_harness_and_mcp_access"), ref.requirement("three_two_one_backup_restore")]
}

ael.Flow("integrity_recovery_flow") {
    title = "3-stage epistemic integrity recovery flow"
    statement = "Detects out-of-band tampering, presents dual-region diffs with cross-agent redaction, and allows explicit acknowledgment or verified restore."
    mode = "recovery"
    trigger = "Integrity mismatch detected during boot or kiroku_pending"
    recovers = [ref.invariant("tamper_evident_chain_and_anchor")]
    steps = [
        ael.Step(ref.component("integrity").operation("verify_integrity")) {action = "Detect broken hash, erased snapshot, or anchor rollback"}
        ael.Step(ref.component("integrity").operation("acknowledge_integrity")) {action = "Record explicit acknowledgment or proceed to verified restore"}
        ael.Step(ref.component("backup").operation("restore_chronicle")) {action = "Optional restore from verified 3-2-1 snapshot"}
    ]
    satisfies = [ref.requirement("epistemic_integrity_chain")]
    preserves = [ref.invariant("tamper_evident_chain_and_anchor")]
}

# =============================================================================
# Bindings — Ownership, Code Anchors, Verifiers, and Honest Gaps
# =============================================================================

impl.Bind(ref.component("config")) {
    owns = [
        impl.glob("rust/src/config.rs", "ChronicleConfig, paths, aliases, and backup/sleep/search config")
        impl.glob("rust/src/models.rs", "Core autobiographical domain structs")
    ]
}

impl.Bind(ref.component("embedder")) {
    owns = [
        impl.glob("rust/src/embedder.rs", "Curated ONNX and HTTP OpenAI-compatible chunk embedders")
        impl.glob("rust/src/reranker.rs", "Optional Cohere/TEI cross-encoder reranker")
    ]
}

impl.Bind(ref.component("brief")) {
    owns = [impl.glob("rust/src/brief.rs", "Two-stage cold-boot brief formatter and budget enforcer")]
}

impl.Bind(ref.component("integrity")) {
    owns = [impl.glob("rust/src/integrity.rs", "Hash-chain sealing, forensic snapshots, and external monotonic anchor")]
}

impl.Bind(ref.component("rigor")) {
    owns = [impl.glob("rust/src/rigor.rs", "Research rigor validation, evidence genealogy, and drift/eureka cues")]
}

impl.Bind(ref.component("extractor")) {
    owns = [impl.glob("rust/src/extractor.rs", "Multi-harness transcript extraction and lineage attribution")]
}

impl.Bind(ref.component("storage")) {
    owns = [impl.glob("rust/src/storage.rs", "ChronicleStore SQLite WAL engine, migrations, and hybrid search")]
}

impl.Bind(ref.component("backup")) {
    owns = [impl.glob("rust/src/backup.rs", "3-2-1 online SQLite backup, external sync, and verified restore")]
}

impl.Bind(ref.component("mcp_server")) {
    owns = [
        impl.glob("rust/src/mcp.rs", "MCP JSON-RPC 2.0 tool dispatcher")
        impl.glob("rust/src/http_mcp.rs", "Loopback Streamable HTTP MCP transport and bearer auth")
    ]
}

impl.Bind(ref.component("daemon")) {
    owns = [
        impl.glob("rust/src/daemon.rs", "Shared local daemon, Unix IPC, watcher tick, and worker pool")
        impl.glob("rust/src/chronicle_rpc.rs", "Daemon-owned read-only chronicle/* JSON-RPC query engine over pooled read-only WAL connections")
    ]
}

impl.Bind(ref.component("cli_setup")) {
    owns = [
        impl.glob("rust/src/main.rs", "Clap CLI entrypoint")
        impl.glob("rust/src/lib.rs", "Crate module root")
        impl.glob("rust/src/setup.rs", "Init, doctor, Hermes profile/plugin lifecycle, hermetic sleep, and asset downloads")
    ]
}

impl.Bind(ref.component("hermes_plugin")) {
    owns = [
        impl.glob("plugins/hermes/kiroku/__init__.py", "Hermes Agent native KirokuMemoryProvider plugin")
        impl.glob("plugins/hermes/kiroku/client.py", "Zero-dependency Unix socket, HMAC HTTP, and stdio Kiroku daemon client")
        impl.glob("plugins/hermes/kiroku/config_schema.py", "Declarative Hermes Desktop Memory & Context config schema")
        impl.glob("plugins/opencode/kiroku/index.js", "Zero-dependency OpenCode v2 Kiroku auto-boot & post-compaction server plugin")
        impl.glob("plugins/pi/kiroku/index.js", "Zero-dependency Pi & OMP Kiroku auto-boot & post-compaction extension")
    ]
}

impl.Bind(ref.component("release_gate")) {
    owns = [
        impl.glob("scripts/e2e_release_gate.py", "Black-box cross-platform E2E release verification gate")
        impl.glob("scripts/generate_packages.py", "Tier-1 package manager manifest generator (Homebrew, AUR, APT/RPM)")
    ]
}

impl.Bind(ref.component("desktop_prototype")) {
    owns = [
        impl.glob("desktop/desktop-data/src/lib.rs", "Zero-SQLite daemon RPC client, redacted config.toml loader, Tailscale & HMAC helpers")
        impl.glob("desktop/kiroku-desktop/src/main.rs", "Tauri v2 IPC command surface forwarding read-only chronicle queries to the daemon")
        impl.glob("desktop/kiroku-desktop/build.rs", "Compile-time version and dev git metadata generator")
    ]
}

# Measure & Invariant bindings

impl.Bind(ref.measure("stage1_brief_bytes")) {
    verified_by = [
        impl.symbol("test_two_stage_boot_hard_ceiling_ram_cache_active_sessions_and_core_advisory")
        impl.symbol("test_soft_anchor_cap_header_and_recent_not_suppressed")
    ]
}

impl.Bind(ref.invariant("fail_closed_lineage_privacy")) {
    verified_by = [
        impl.symbol("test_multilineage_isolation_pins_causal_graph_and_anti_drift")
        impl.symbol("test_final_v1_1_raw_tail_hiding_and_cross_lineage_full_redaction")
        impl.symbol("test_reranker_disabled_by_default_and_never_sees_private_items")
        impl.symbol("test_fact_set_sibling_predicate_echo_and_privacy_isolation")
        impl.symbol("test_user_boot_slot_fallback_and_read_profile_privacy")
        impl.symbol("test_v143_privacy_rigor_combined_digests_redaction_and_discreet_isolation")
    ]
}

impl.Bind(ref.invariant("tamper_evident_chain_and_anchor")) {
    verified_by = [
        impl.symbol("test_epistemic_integrity_hash_chain_hmac_tamper_and_v1_migration")
        impl.symbol("test_audit_p0_p1_hmac_downgrade_laundering_null_mvcc_budget_and_rebuild")
        impl.symbol("test_audit2_p0_p1_anchor_trust_root_downgrade_agent_restore_and_budget")
        impl.symbol("test_forensic_snapshots_lying_reseal_suppression_and_3stage_recovery")
        impl.symbol("test_mythos_opus_p0_p1_raw_chain_seq_mac_decoy_and_cross_lineage")
    ]
}

impl.Bind(ref.invariant("v2_digest_preservation_on_v4")) {
    verified_by = [
        impl.symbol("test_v3_to_v4_migration_preserves_v2_digests_and_downgrade_guard")
        impl.symbol("test_rigor_integrity_tamper_option_c_and_transitions")
        impl.symbol("test_v143_privacy_rigor_combined_digests_redaction_and_discreet_isolation")
    ]
}

impl.Bind(ref.invariant("soul_boundary_exempt_from_rigor")) {
    verified_by = [
        impl.symbol("test_rigor_modes_off_advisory_strict_and_soul_boundary")
        impl.symbol("test_config_toml_rigor_section_parses_and_defaults_off")
    ]
}

impl.Bind(ref.invariant("transactional_consolidation_atomicity")) {
    verified_by = [impl.symbol("test_transactional_consolidate_rollback_on_duplicate_episode_id")]
}

impl.Bind(ref.invariant("brief_hard_inline_ceiling")) {
    verified_by = [
        impl.symbol("test_two_stage_boot_hard_ceiling_ram_cache_active_sessions_and_core_advisory")
        impl.symbol("test_select_anchors_priority_and_chronological_order")
    ]
}

# Operation bindings

impl.Bind(ref.component("storage").operation("boot")) {
    code = [impl.symbol("ChronicleStore::boot", file="rust/src/storage.rs")]
    verified_by = [
        impl.symbol("test_two_stage_boot_hard_ceiling_ram_cache_active_sessions_and_core_advisory")
        impl.symbol("test_user_boot_slot_fallback_and_read_profile_privacy")
    ]
}

impl.Bind(ref.component("brief").operation("render_boot_two_stage")) {
    code = [impl.symbol("render_boot_two_stage", file="rust/src/brief.rs")]
    verified_by = [
        impl.symbol("test_two_stage_boot_hard_ceiling_ram_cache_active_sessions_and_core_advisory")
        impl.symbol("test_soft_anchor_cap_header_and_recent_not_suppressed")
    ]
}

impl.Bind(ref.component("storage").operation("record_episode")) {
    code = [impl.symbol("ChronicleStore::record_episode", file="rust/src/storage.rs")]
    verified_by = [impl.symbol("test_multilineage_isolation_pins_causal_graph_and_anti_drift")]
}

impl.Bind(ref.component("storage").operation("fact_set")) {
    code = [impl.symbol("ChronicleStore::fact_set", file="rust/src/storage.rs")]
    verified_by = [
        impl.symbol("test_bitemporal_facts_raw_neighbor_cap_and_mcp_jsonrpc")
        impl.symbol("test_fact_set_vector_collision_hint_privacy_and_no_embedder_fallback")
    ]
}

impl.Bind(ref.component("storage").operation("consolidate_chapter")) {
    code = [impl.symbol("ChronicleStore::consolidate_chapter", file="rust/src/storage.rs")]
    verified_by = [impl.symbol("test_transactional_consolidate_rollback_on_duplicate_episode_id")]
}

impl.Bind(ref.component("storage").operation("search")) {
    code = [impl.symbol("ChronicleStore::search", file="rust/src/storage.rs")]
    verified_by = [
        impl.symbol("test_chunk_text_windows_and_semantic_search_beyond_first_chunk")
        impl.symbol("test_kiroku_v1_degraded_fts_2hop_causal_previous_pinned_and_setup")
        impl.symbol("test_onnx_checksum_pin_mismatch_degrades_to_fts_only")
    ]
}

impl.Bind(ref.component("embedder").operation("rerank")) {
    code = [impl.symbol("rerank", file="rust/src/reranker.rs")]
    verified_by = [
        impl.symbol("test_reranker_reorders_with_cohere_and_tei_shapes_and_negative_logits")
        impl.symbol("test_reranker_error_or_timeout_falls_back_to_rrf_order")
        impl.symbol("test_reranker_retries_too_large_input_with_halved_documents")
        impl.symbol("test_reranker_disabled_by_default_and_never_sees_private_items")
    ]
}

impl.Bind(ref.component("integrity").operation("verify_integrity")) {
    code = [impl.symbol("verify_integrity", file="rust/src/integrity.rs")]
    verified_by = [
        impl.symbol("test_epistemic_integrity_hash_chain_hmac_tamper_and_v1_migration")
        impl.symbol("test_audit_p0_p1_hmac_downgrade_laundering_null_mvcc_budget_and_rebuild")
    ]
}

impl.Bind(ref.component("integrity").operation("seal_episode")) {
    code = [impl.symbol("seal_episode_by_id", file="rust/src/integrity.rs")]
    verified_by = [
        impl.symbol("test_epistemic_integrity_hash_chain_hmac_tamper_and_v1_migration")
        impl.symbol("test_rigor_integrity_tamper_option_c_and_transitions")
        impl.symbol("test_v143_privacy_rigor_combined_digests_redaction_and_discreet_isolation")
    ]
}

impl.Bind(ref.component("integrity").operation("acknowledge_integrity")) {
    code = [impl.symbol("acknowledge_integrity", file="rust/src/integrity.rs")]
    verified_by = [impl.symbol("test_forensic_snapshots_lying_reseal_suppression_and_3stage_recovery")]
}

impl.Bind(ref.component("rigor").operation("validate_rigor_write")) {
    code = [impl.symbol("validate_rigor_write", file="rust/src/rigor.rs")]
    verified_by = [impl.symbol("test_rigor_modes_off_advisory_strict_and_soul_boundary")]
}

impl.Bind(ref.component("rigor").operation("validate_rigor_amend_transition")) {
    code = [impl.symbol("validate_rigor_amend_transition", file="rust/src/rigor.rs")]
    verified_by = [
        impl.symbol("test_rigor_integrity_tamper_option_c_and_transitions")
        impl.symbol("test_evidence_genealogy_circular_corroboration_and_search_filters")
        impl.symbol("test_opus_audit_p1_1_cycle_dag_p1_2_fact_confidence_and_p2_guards")
    ]
}

impl.Bind(ref.component("mcp_server").operation("handle_jsonrpc_message")) {
    code = [impl.symbol("handle_jsonrpc_message", file="rust/src/mcp.rs")]
    verified_by = [
        impl.symbol("test_bitemporal_facts_raw_neighbor_cap_and_mcp_jsonrpc")
        impl.symbol("test_input_validation_and_output_parity")
    ]
}

impl.Bind(ref.component("mcp_server").operation("handle_http_connection")) {
    code = [impl.symbol("handle_http_connection", file="rust/src/http_mcp.rs")]
    verified_by = [
        impl.symbol("test_streamable_http_mcp_transport_auth_security_and_bridge")
        impl.symbol("test_ghsa_q9hq_2r25_5h2x_security_hardening")
    ]
}

impl.Bind(ref.component("extractor").operation("extract_all_harnesses")) {
    code = [impl.symbol("extract_all_harnesses", file="rust/src/extractor.rs")]
    verified_by = [
        impl.symbol("test_hermes_state_db_extraction_sources_subagents_and_incremental")
        impl.symbol("test_hermes_hidden_bot_chat_and_compacted_history_extraction")
        impl.symbol("test_codex_rollout_input_output_text_turn_context_model_and_injected_context")
        impl.symbol("test_pi_omp_t3_statev2_extra_dirs_and_native_sleep_dry_run")
    ]
}

impl.Bind(ref.component("daemon").operation("run_watcher_tick")) {
    code = [impl.symbol("run_watcher_tick", file="rust/src/daemon.rs")]
    verified_by = [impl.symbol("test_watcher_stale_embedding_refresh_and_autonomous_sleep_consolidation")]
    unverified = [impl.Gap {reason = "SIGKILL mid-backup/watcher race recovery is covered structurally by SQLite WAL + online backup, not exercised via forced process kill in unit tests."}]
}

impl.Bind(ref.component("backup").operation("backup_chronicle")) {
    code = [impl.symbol("backup_chronicle", file="rust/src/backup.rs")]
    verified_by = [impl.symbol("test_backup_fail_forward_and_verified_restore")]
    unverified = [impl.Gap {reason = "Offsite git vault push failure recovery against a live remote is not exercised in offline integration tests."}]
}

impl.Bind(ref.component("backup").operation("restore_chronicle")) {
    code = [impl.symbol("restore_chronicle", file="rust/src/backup.rs")]
    verified_by = [impl.symbol("test_backup_fail_forward_and_verified_restore")]
}

impl.Bind(ref.component("release_gate").operation("run_blackbox_e2e")) {
    code = [impl.symbol("run_blackbox_e2e", file="scripts/e2e_release_gate.py")]
    unverified = [impl.Gap {reason = "e2e_release_gate.py is itself the black-box verification harness run in CI/release gating rather than tested by a separate unit test suite."}]
}

impl.Bind(ref.component("desktop_prototype").operation("open_readonly")) {
    code = [impl.symbol("DesktopStore::daemon_rpc", file="desktop/desktop-data/src/lib.rs")]
    verified_by = [
        impl.symbol("test_daemon_rpc_unix_socket_end_to_end_and_error_handling")
        impl.symbol("test_all_18_chronicle_rpc_methods_and_bounds")
        impl.symbol("test_unix_daemon_chronicle_rpc_roundtrip_and_frame_cap")
    ]
}

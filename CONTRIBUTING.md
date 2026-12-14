# Contributing to Kiroku (記録)

Contributions are welcome! Kiroku is a pure-Rust, local-first project designed around strict voice isolation, zero cloud dependencies, and crash-safe SQLite WAL storage.

## Development Setup

1. Install Rust 1.92+ (`edition = "2024"`).
2. Run the full test suite and formatting check:

```bash
cd rust
cargo fmt --check
cargo test --locked
```

3. Build a release binary:

```bash
cd rust
cargo build --release --locked
```

## Design Invariants to Preserve

- **Local-first, zero cloud APIs:** Never require external hosted API keys for core memory operations.
- **Voice isolation:** `self_core` belongs strictly to one lineage (caller/scope enforced); `group_core` remains neutral and voice-free; author-only amendment, private-episode chapter rejection, and lineage-scoped fact isolation must hold.
- **Anti-drift consolidation:** Chapters must synthesize from underlying episode IDs, never summaries of summaries.
- **Transactional writes:** Every write operation (`record`, `amend`, `consolidate`, `fact_set`, `core_update`) must execute atomically in a single SQLite transaction.
- **Non-destructive versioned schema migrations:** Never break or drop existing user data in place. Any structural/schema change MUST increment `CURRENT_SCHEMA_VERSION`, append an atomic transactional step in `apply_versioned_migrations` (which automatically creates a SHA-256-verified pre-migration rollback snapshot under `<data_dir>/backups/pre-migration/` before touching DDL), and preserve rollback compatibility with `kiroku restore`.
- **Cross-platform builds:** Keep Unix-only syscalls (`libc`, `flock`, Unix sockets, POSIX permissions) gated under `#[cfg(unix)]` with clean `#[cfg(not(unix))]` fallbacks so macOS, Linux, and Windows all stay green in CI.

## Pull Requests

- Keep PRs focused and include an integration test in `rust/tests/integration_tests.rs` for new behavior or bug fixes.
- Ensure `cargo test --locked` and `cargo build --release --locked` succeed with zero compiler warnings.
- By submitting a contribution, you agree that it is dual-licensed under **MIT OR Apache-2.0**.

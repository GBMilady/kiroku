# Contributing to Kiroku (記録)

Contributions are welcome! Kiroku is a pure-Rust, local-first project designed around strict voice isolation, zero cloud dependencies, and crash-safe SQLite WAL storage.

## Development Setup

1. Install Rust 1.92+ (`edition = "2024"`).
2. Run the full test suite and formatting check:

```bash
# Core CLI / daemon / MCP workspace
cd rust
cargo fmt --check
cargo test --locked

# Kiroku Chronicle desktop workspace (when touching desktop/)
cd ../desktop
cargo fmt --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace
cd ..
node --check desktop/kiroku-desktop/frontend/app.js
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

## Branching & Release Model

- **`main` (default branch — latest stable release):** Always matches the latest published GitHub Release so visitors, prebuilt binaries, `README.md`, `BOOTSTRAP.md`, and `skills/kiroku/SKILL.md` stay 100% in sync. `main` only advances on tagged releases (merged from `dev`), urgent security hotfixes (back-merged to `dev`), or post-release doc fixes matching the current binary (which automatically reconcile the matching GitHub Release's `BOOTSTRAP.md` / `SKILL.md` assets & pinned links via `sync-release-docs.yml` without touching binary checksums).
- **`dev` (rolling integration branch):** Target branch for all feature, enhancement, and non-hotfix bugfix PRs. Branch off `dev` (`feat/...`, `fix/...`) and open your PR against `dev`.
- **Urgent security hotfixes:** Branch off `main` (`hotfix/...`), release a patch tag on `main`, and merge forward into `dev`.

## Pull Requests

- Target **`dev`** by default (use **`main`** only for urgent security hotfixes or release PRs).
- Keep PRs focused and include an integration test in `rust/tests/integration_tests.rs` for new behavior or bug fixes.
- Ensure `cargo fmt --check`, `cargo test --locked`, and `cargo build --release --locked` succeed with zero compiler warnings (plus the `desktop/` workspace checks and `node --check desktop/kiroku-desktop/frontend/app.js` for desktop changes).
- By submitting a contribution, you agree that it is dual-licensed under **MIT OR Apache-2.0**.

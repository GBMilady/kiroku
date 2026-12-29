//! Shared local daemon (`daemon`) & auto-spawning stdio MCP shim (`mcp`).
//!
//! On Unix (macOS / Linux / WSL2):
//! - Exclusive lifetime `flock` on `<data_dir>/.daemon.lock` -> 2 daemons on cold start is mathematically impossible.
//! - Shared/exclusive `flock` on `<data_dir>/.restore.lock` -> `restore` holds `LOCK_EX` while stopping the daemon
//!   and atomically swapping the DB; incoming MCP traffic pauses cleanly on `LOCK_SH` instead of racing.
//! - Per-request `(st_dev, st_ino)` DB inode check + poisoned-mutex health check -> daemon never writes to an unlinked DB.
//! - Graceful shutdown drains all in-flight client threads before unlinking socket/PID and exiting.
//! - Binary signature handshake (`version:size:mtime`), `SIGTERM`/`SIGINT` cleanup, `catch_unwind`, `MSG_PEEK | MSG_DONTWAIT`.
//!
//! On non-Unix (native Windows):
//! - `run_daemon` runs the exact same background `[watcher]` + `[sleep]` + `[updates]` service with OS-enforced
//!   single-instance locking (`share_mode(0)` on `<data_dir>/.daemon.lock`), heartbeat liveness, and graceful
//!   `.daemon.stop` shutdown for `restore`/`init`.
//! - `run_mcp_stdio` serves MCP directly in-process over SQLite WAL (`busy_timeout = 15s`) and quietly auto-spawns
//!   the detached background `kiroku daemon` when `[watcher]` or `[sleep]` is enabled (unless `--standalone` / `KIROKU_NO_DAEMON=1`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::Duration;

use crate::config::ChronicleConfig;
use crate::storage::ChronicleStore;

pub use platform::*;

static CHRONICLE_REV: AtomicU64 = AtomicU64::new(1);

pub(crate) fn bump_chronicle_rev() -> u64 {
    CHRONICLE_REV.fetch_add(1, Ordering::SeqCst) + 1
}

pub(crate) fn current_chronicle_rev() -> u64 {
    CHRONICLE_REV.load(Ordering::SeqCst)
}

/// Unified live chronicle revision combining direct `ChronicleStore` mutations (Unix + HTTP)
/// with daemon-level background ticks (`watcher`, `sleep`, explicit bumps).
pub(crate) fn effective_chronicle_rev(store: &ChronicleStore) -> u64 {
    store
        .mutation_generation()
        .saturating_add(current_chronicle_rev())
}

/// Sleep for `total_secs` in short 250ms ticks so background maintenance threads exit promptly on shutdown.
fn sleep_interruptible(total_secs: u64, shutdown: &AtomicBool) {
    let ticks = total_secs.saturating_mul(4);
    for _ in 0..ticks {
        if shutdown.load(Ordering::SeqCst) {
            break;
        }
        thread::sleep(Duration::from_millis(250));
    }
}

/// Run one incremental `[watcher]` extraction + indexing pass over recent active sessions.
pub fn run_watcher_tick(store: &ChronicleStore, config: &ChronicleConfig) -> usize {
    let lookback = (chrono::Utc::now() - chrono::Duration::days(1))
        .format("%Y-%m-%d")
        .to_string();
    let known_cids = store.existing_native_conversation_ids().unwrap_or_default();
    let res = crate::extractor::extract_all_harnesses_with_known(
        config,
        false,
        Some(&lookback),
        None,
        Some(&known_cids),
    );
    let count = res.turns.len();
    if count > 0 {
        // Always index new FTS turns immediately; run incremental embedding bounded & non-blocking
        // under `.embed_missing.lock` so the daemon never duplicates a CLI `kiroku embed-missing`
        // migration or monopolizes CPU/SQLite for an hour after a model switch.
        let _ = store.index_raw_turns(&res.turns, false);
    }
    let catchup_scopes: &[&str] = if config.watcher.embed_new_turns {
        &["episodes", "chapters", "facts", "raw_index"]
    } else {
        &["episodes", "chapters", "facts"]
    };
    let _ = store.embed_missing_report_bounded(catchup_scopes, 8, false, Some(64), Duration::ZERO);
    store.refresh_maintenance_cache_if_stale();
    count
}

/// Path to the daemon's active `[embedder]` runtime config hash file (`<data_dir>/.daemon_embedder_sig`).
pub fn daemon_embedder_sig_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join(".daemon_embedder_sig")
}

/// Read the active `[embedder]` runtime config hash persisted by the running daemon (if any).
pub fn read_daemon_embedder_sig(data_dir: &std::path::Path) -> Option<String> {
    std::fs::read_to_string(daemon_embedder_sig_path(data_dir))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Returns `true` when a live daemon is running with a different `[embedder]` runtime config
/// than the current on-disk `config.toml` (Issue #34).
pub fn is_daemon_embedder_config_stale(config: &ChronicleConfig) -> bool {
    if !check_daemon_alive(&config.socket_path) {
        return false;
    }
    let Some(live_sig) = read_daemon_embedder_sig(&config.data_dir) else {
        return false;
    };
    let effective = config.embedder_from_disk_file_or_self();
    live_sig != crate::config::embedder_runtime_config_hash(&effective)
}

fn write_daemon_embedder_sig(config: &ChronicleConfig) {
    let p = daemon_embedder_sig_path(&config.data_dir);
    let tmp = config
        .data_dir
        .join(format!(".daemon_embedder_sig.tmp.{}", std::process::id()));
    let effective = config.embedder_from_disk_file_or_self();
    let val = crate::config::embedder_runtime_config_hash(&effective);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
        {
            use std::io::Write;
            if f.write_all(val.as_bytes()).is_ok() {
                let _ = f.sync_all();
                let _ = std::fs::rename(&tmp, &p);
                return;
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }
    #[cfg(not(unix))]
    {
        if std::fs::write(&tmp, val).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

fn remove_daemon_embedder_sig(data_dir: &std::path::Path) {
    let _ = std::fs::remove_file(daemon_embedder_sig_path(data_dir));
}

/// Configure `[embedder]` env vars on a spawned daemon child consistently across Unix & Windows.
/// When `<data_dir>/config.toml` exists on disk, scrubs ALL inherited `KIROKU_EMBED*` /
/// `NEON_CHRONICLE_EMBED*` / `*_ORT_SHA256` overrides so the daemon follows `config.toml` cleanly
/// without env shadowing or multi-harness ping-pong restarts (Issue #34).
pub(crate) fn configure_spawned_daemon_embedder_env(
    cmd: &mut std::process::Command,
    config: &ChronicleConfig,
) {
    // Always scrub sleep-runner env vars from any auto-spawned shared daemon so a daemon
    // launched by a sleep shim never inherits `KIROKU_SLEEP_ORIGIN` or soft-clock deadlines
    // into subsequent waking sessions (Issue #55).
    for sleep_var in [
        "KIROKU_SLEEP_ORIGIN",
        "KIROKU_SLEEP_PHASE",
        "KIROKU_SLEEP_SOFT_DEADLINE_EPOCH",
        "KIROKU_SLEEP_SOFT_BUDGET_SECS",
        "KIROKU_SLEEP_ACTIVITY_FILE",
    ] {
        cmd.env_remove(sleep_var);
    }
    if config.data_dir.join("config.toml").is_file() {
        for suffix in [
            "EMBEDDER",
            "EMBED_MODEL",
            "EMBED_HTTP_URL",
            "EMBED_HTTP_KEY",
            "EMBED_DIMS",
            "EMBED_THREADS",
            "EMBED_QUERY_PREFIX",
            "EMBED_DOC_PREFIX",
            "EMBED_CHUNK_CHARS",
            "EMBED_CHUNK_OVERLAP_CHARS",
            "EMBED_MODEL_SHA256",
            "ORT_SHA256",
            "ALLOW_UNVERIFIED_ONNX",
            "EMBED_MIN_SIMILARITY",
            "EMBED_EP",
            "EMBED_DEVICE",
            "EMBED_DEVICE_ID",
            "EMBED_STORAGE_QUANT",
            "EMBED_IDLE_UNLOAD_SECS",
            "VECTOR_CACHE_QUANT",
        ] {
            cmd.env_remove(format!("KIROKU_{suffix}"))
                .env_remove(format!("NEON_CHRONICLE_{suffix}"));
        }
    } else {
        cmd.env("KIROKU_EMBEDDER", &config.embedding_backend)
            .env("KIROKU_EMBED_MODEL", &config.embedding_model)
            .env("NEON_CHRONICLE_EMBEDDER", &config.embedding_backend)
            .env("NEON_CHRONICLE_EMBED_MODEL", &config.embedding_model);
    }
}

/// Hot-reload `<data_dir>/config.toml` for background daemon loops (sleep / backup),
/// falling back cleanly with a deduplicated stderr warning to `last_good` if a user is mid-edit.
pub fn reload_daemon_config_or_keep(last_good: &ChronicleConfig) -> ChronicleConfig {
    use std::sync::{Mutex, OnceLock};
    static LAST_ERR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
    let last_err_lock = LAST_ERR.get_or_init(|| Mutex::new(None));
    match last_good.reload_from_disk() {
        Ok(fresh) => {
            if let Ok(mut guard) = last_err_lock.lock()
                && guard.take().is_some()
            {
                eprintln!("[kiroku] config.toml hot-reload recovered");
            }
            fresh
        }
        Err(e) => {
            let msg = e.to_string();
            let should_log = last_err_lock
                .lock()
                .map(|mut guard| {
                    if guard.as_deref() == Some(msg.as_str()) {
                        false
                    } else {
                        *guard = Some(msg.clone());
                        true
                    }
                })
                .unwrap_or(true);
            if should_log {
                eprintln!(
                    "[kiroku] WARNING: config.toml hot-reload failed (keeping last-known-good config): {msg}"
                );
            }
            last_good.clone()
        }
    }
}

/// Spawn the platform-independent background maintenance loops (`[watcher]`, `[updates]`, `[sleep]`, `[backup]`).
/// Shared identically by both Unix and native Windows daemons. Returns handles for bounded shutdown join.
fn spawn_background_workers(
    store: Arc<ChronicleStore>,
    config: ChronicleConfig,
    shutdown: &'static AtomicBool,
) -> Vec<thread::JoinHandle<()>> {
    let mut handles: Vec<thread::JoinHandle<()>> = Vec::new();
    // -1. Dedicated async embedding worker so live daemon MCP writes (`kiroku_record`,
    //     `kiroku_consolidate`, `kiroku_fact_set`, `kiroku_amend`) commit SQLite + FTS5
    //     immediately and compute vectors off the hot socket request path (Issue #24).
    ChronicleStore::start_async_embed_worker(Arc::clone(&store), shutdown);
    // 0. One-shot async startup maintenance: auto-clean duplicate T3 / leaked sleep rows and
    //    pre-warm ONNX + vector slabs off the request path so the very first `kiroku_search` hits warm latency.
    {
        let st_warm = Arc::clone(&store);
        let cfg_warm = config.clone();
        handles.push(thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            if shutdown.load(Ordering::SeqCst) {
                return;
            }
            st_warm.warmup_search_caches();
            if shutdown.load(Ordering::SeqCst) {
                return;
            }
            let _ = st_warm.purge_duplicate_t3_raw_turns(&cfg_warm.t3_userdata_dir);
            if shutdown.load(Ordering::SeqCst) {
                return;
            }
            if cfg_warm.updates.auto_sync_harnesses
                && std::env::var("KIROKU_SKIP_HARNESS_SYNC").ok().as_deref() != Some("1")
            {
                let _ = crate::setup::run_sync_harnesses(&cfg_warm, true, false, false);
            }
        }));
    }

    // 1. Optional incremental transcript watcher
    if config.watcher.enabled {
        let st_watch = Arc::clone(&store);
        let cfg_watch = config.clone();
        let interval = cfg_watch.watcher.interval_secs.max(10);
        handles.push(thread::spawn(move || {
            while !shutdown.load(Ordering::SeqCst) {
                sleep_interruptible(interval, shutdown);
                if shutdown.load(Ordering::SeqCst) {
                    break;
                }
                let mut changed = run_watcher_tick(&st_watch, &cfg_watch) > 0;
                // Self-healing bounded catch-up across all 4 scopes (episodes, chapters, facts, raw_index):
                // non-blocking under `.embed_missing.lock` (Duration::ZERO) & capped at 32 items/scope/tick
                // so stale/model-switched items catch up automatically without fighting manual `embed-missing`.
                if cfg_watch.watcher.embed_new_turns
                    && !shutdown.load(Ordering::SeqCst)
                    && let Ok(rep) = st_watch.embed_missing_report_bounded(
                        &["episodes", "chapters", "facts", "raw_index"],
                        8,
                        false,
                        Some(32),
                        Duration::ZERO,
                    )
                    && rep.embedded > 0
                {
                    changed = true;
                }
                if changed {
                    bump_chronicle_rev();
                }
            }
        }));
    }

    // 2. Passive cached GitHub release check (off hot path; runs once shortly after startup, then per TTL)
    if config.updates.check_enabled {
        let cfg_updates = config.clone();
        let interval_secs = cfg_updates.updates.check_interval_hours.max(1) * 3600;
        handles.push(thread::spawn(move || {
            sleep_interruptible(10, shutdown);
            while !shutdown.load(Ordering::SeqCst) {
                let _ = crate::setup::check_for_updates(&cfg_updates, false);
                sleep_interruptible(interval_secs, shutdown);
            }
        }));
    }

    // 3. Native in-daemon autonomous first-person sleep consolidation (zero shell scripts / zero OS cron glue!)
    //    Hot-reloads `<data_dir>/config.toml` on every check tick so timeout/agent/enabled edits take
    //    effect without restarting the daemon (Issue #25).
    {
        let st_sleep = Arc::clone(&store);
        let mut cfg_sleep = config.clone();
        handles.push(thread::spawn(move || {
            // Short startup grace period so interactive boot/watcher settle first
            sleep_interruptible(30, shutdown);
            while !shutdown.load(Ordering::SeqCst) {
                cfg_sleep = reload_daemon_config_or_keep(&cfg_sleep);
                let interval_secs = cfg_sleep.sleep.interval_hours.max(1) * 3600;
                if cfg_sleep.sleep.enabled
                    && !cfg_sleep.sleep.agents.is_empty()
                    && crate::setup::sleep_interval_elapsed(&cfg_sleep)
                {
                    let _ = crate::setup::run_sleep_consolidation(
                        &cfg_sleep,
                        Some(&st_sleep),
                        None,
                        false,
                    );
                    bump_chronicle_rev();
                }
                let check_step = interval_secs.min(300);
                sleep_interruptible(check_step, shutdown);
            }
        }));
    }

    // 4. Native in-daemon 3-2-1 backup scheduler (zero cron / zero launchd / zero Windows Task Scheduler!)
    //    Hot-reloads `<data_dir>/config.toml` on every check tick (Issue #25).
    {
        let mut cfg_backup = config.clone();
        handles.push(thread::spawn(move || {
            // Startup grace period so interactive boot, cache warmup, watcher, and sleep settle first
            sleep_interruptible(45, shutdown);
            while !shutdown.load(Ordering::SeqCst) {
                cfg_backup = reload_daemon_config_or_keep(&cfg_backup);
                let interval_secs = cfg_backup.backup.interval_hours.max(1) * 3600;
                if cfg_backup.backup.enabled && crate::backup::backup_schedule_due(&cfg_backup) {
                    let _ = crate::backup::run_scheduled_backup(&cfg_backup);
                }
                let check_step = interval_secs.min(300);
                sleep_interruptible(check_step, shutdown);
            }
        }));
    }

    // 5. Idle memory diet reaper: unloads resident ONNX Runtime sessions after `[embedder] idle_unload_secs`
    //    (hot-reloaded from config.toml) and trims excess idle SQLite read-pool caches + runs 60s passive
    //    WAL checkpoints even when `idle_unload_secs == 0` (Issue #47).
    {
        let st_mem = Arc::clone(&store);
        let mut cfg_mem = config;
        handles.push(thread::spawn(move || {
            let initial_step = if cfg_mem.embedding_idle_unload_secs > 0 {
                cfg_mem.embedding_idle_unload_secs.clamp(1, 30)
            } else {
                30
            };
            sleep_interruptible(initial_step, shutdown);
            while !shutdown.load(Ordering::SeqCst) {
                cfg_mem = reload_daemon_config_or_keep(&cfg_mem);
                let _ = st_mem.trim_idle_resources(cfg_mem.embedding_idle_unload_secs);
                let step = if cfg_mem.embedding_idle_unload_secs > 0 {
                    cfg_mem.embedding_idle_unload_secs.clamp(1, 30)
                } else {
                    30
                };
                sleep_interruptible(step, shutdown);
            }
        }));
    }
    handles
}

/// Join background worker threads and wait (up to `timeout`) for the async embed worker & any
/// background clones of `Arc<ChronicleStore>` to finish cleanly before dropping `store` or
/// touching SQLite WAL/SHM sidecars.
fn drain_background_workers(
    mut handles: Vec<thread::JoinHandle<()>>,
    store: &Arc<ChronicleStore>,
    timeout: Duration,
) -> bool {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let mut i = 0;
        while i < handles.len() {
            if handles[i].is_finished() {
                let h = handles.swap_remove(i);
                let _ = h.join();
            } else {
                i += 1;
            }
        }
        if handles.is_empty() && Arc::strong_count(store) <= 1 {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return Arc::strong_count(store) <= 1;
        }
        thread::sleep(Duration::from_millis(15));
    }
}

#[cfg(unix)]
mod platform {
    use std::env;
    use std::fs::{self, File, OpenOptions};
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::thread;
    use std::time::{Duration, Instant, UNIX_EPOCH};

    use anyhow::{Context, Result, anyhow};
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    use super::{bump_chronicle_rev, effective_chronicle_rev};
    use crate::config::ChronicleConfig;
    use crate::mcp::CallContext;
    use crate::storage::ChronicleStore;

    const MAX_UNIX_CLIENTS: usize = 64;
    const MAX_SOCKET_FRAME_BYTES: usize = 4 * 1024 * 1024;
    const DAEMON_PROTOCOL_VERSION: u32 = 3;

    static DAEMON_SHUTDOWN: AtomicBool = AtomicBool::new(false);

    extern "C" fn handle_termination_signal(_sig: libc::c_int) {
        DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
    }

    fn install_signal_handlers() {
        unsafe {
            libc::signal(
                libc::SIGTERM,
                handle_termination_signal as *const () as libc::sighandler_t,
            );
            libc::signal(
                libc::SIGINT,
                handle_termination_signal as *const () as libc::sighandler_t,
            );
            libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        }
    }

    /// RAII POSIX advisory `flock` guard. Automatically releases on drop (or process exit).
    pub struct FileLock {
        _file: File,
    }

    impl FileLock {
        fn open_lock_file(path: &Path) -> Result<File> {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .open(path)
                .with_context(|| format!("failed to open lock file {}", path.display()))
        }

        pub fn acquire_shared(path: &Path) -> Result<Self> {
            let file = Self::open_lock_file(path)?;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_SH) };
            if rc != 0 {
                return Err(anyhow::anyhow!(
                    "flock(LOCK_SH) failed on {}: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Self { _file: file })
        }

        pub fn acquire_exclusive(path: &Path) -> Result<Self> {
            let file = Self::open_lock_file(path)?;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) };
            if rc != 0 {
                return Err(anyhow::anyhow!(
                    "flock(LOCK_EX) failed on {}: {}",
                    path.display(),
                    std::io::Error::last_os_error()
                ));
            }
            Ok(Self { _file: file })
        }

        pub fn try_acquire_exclusive(path: &Path) -> Result<Option<Self>> {
            let file = Self::open_lock_file(path)?;
            let rc = unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) };
            if rc != 0 {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() == Some(libc::EWOULDBLOCK)
                    || err.kind() == std::io::ErrorKind::WouldBlock
                {
                    return Ok(None);
                }
                return Err(anyhow::anyhow!(
                    "flock(LOCK_EX|LOCK_NB) failed on {}: {err}",
                    path.display()
                ));
            }
            Ok(Some(Self { _file: file }))
        }
    }

    impl Drop for FileLock {
        fn drop(&mut self) {
            // Explicitly unlock the open file description before `close()` so a concurrent
            // thread's `fork()` -> `exec()` window (which briefly duplicates O_CLOEXEC FDs)
            // cannot keep the `flock` held past drop.
            unsafe {
                let _ = libc::flock(self._file.as_raw_fd(), libc::LOCK_UN);
            }
        }
    }

    pub fn restore_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".restore.lock")
    }

    pub fn daemon_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".daemon.lock")
    }

    fn db_file_inode(path: &Path) -> Option<(u64, u64)> {
        fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
    }

    /// Unique signature for the current binary (`version:size:mtime_secs:key_fp`), so replacing
    /// `bin/kiroku` or rotating `KIROKU_INTEGRITY_KEY` / `key_file` automatically rotates any stale running daemon.
    pub fn binary_build_signature() -> String {
        let env_kfp = crate::config::env_kiroku("INTEGRITY_KEY")
            .map(|s| s.trim().as_bytes().to_vec())
            .filter(|b| !b.is_empty())
            .map(|b| crate::integrity::key_fingerprint(Some(&b)))
            .unwrap_or_default();
        binary_build_signature_with_kfp(&env_kfp, "")
    }

    pub fn binary_build_signature_for_key(key: Option<&[u8]>) -> String {
        let kfp = crate::integrity::key_fingerprint(key);
        binary_build_signature_with_kfp(&kfp, "")
    }

    pub fn binary_build_signature_for_config(config: &ChronicleConfig) -> String {
        let kfp = crate::integrity::key_fingerprint(config.integrity_key.as_deref());
        let effective = config.embedder_from_disk_file_or_self();
        let emb_hash = crate::config::embedder_runtime_config_hash(&effective);
        binary_build_signature_with_kfp(&kfp, &emb_hash)
    }

    fn binary_build_signature_with_kfp(kfp: &str, emb_hash: &str) -> String {
        let ver = env!("CARGO_PKG_VERSION");
        let suffix = if emb_hash.is_empty() {
            kfp.to_string()
        } else {
            format!("{kfp}:{emb_hash}")
        };
        if let Ok(exe) = env::current_exe()
            && let Ok(meta) = fs::metadata(&exe)
        {
            let sz = meta.len();
            let mt = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            return format!("{ver}:{sz}:{mt}:{suffix}");
        }
        format!("{ver}:{suffix}")
    }

    #[derive(Debug, Serialize, Deserialize)]
    struct DaemonEnvelope {
        default_agent_id: String,
        thread_id: Option<String>,
        request: Value,
        #[serde(default)]
        client_sig: Option<String>,
        #[serde(default)]
        brief_budget: Option<usize>,
        #[serde(default)]
        sleep_origin: Option<String>,
    }

    #[derive(Debug, Serialize, Deserialize)]
    struct DaemonReply {
        response: Option<Value>,
        #[serde(default)]
        daemon_sig: Option<String>,
    }

    /// Run the shared local Unix-domain-socket daemon holding ONE ChronicleStore + ONE ONNX session + ONE vector slab.
    pub fn run_daemon(config: ChronicleConfig) -> Result<()> {
        DAEMON_SHUTDOWN.store(false, Ordering::SeqCst);
        install_signal_handlers();

        let sock = config.socket_path.clone();
        if let Some(parent) = sock.parent() {
            fs::create_dir_all(parent)?;
        }

        // Lock ordering invariant: ALWAYS .restore.lock (SH) BEFORE .daemon.lock (EX|NB).
        // If a restore is mid-swap, wait cleanly until it completes before opening chronicle.db.
        let restore_sh = FileLock::acquire_shared(&restore_lock_path(&config.data_dir))?;

        // Exclusive lifetime lock guarantees at most ONE daemon per data_dir even under 48-client cold-start races!
        let Some(_daemon_lock) =
            FileLock::try_acquire_exclusive(&daemon_lock_path(&config.data_dir))?
        else {
            return Ok(());
        };

        // Verify parent directory ownership/permissions and refuse to unlink foreign or non-socket paths.
        {
            use std::os::unix::fs::{FileTypeExt, MetadataExt};
            let uid = unsafe { libc::geteuid() };
            if let Some(parent) = sock.parent() {
                // Self-heal a fresh euid-owned `data_dir` (including canonical target of a symlinked
                // `data_dir`) created under umask 002 before rejecting!
                let canon_data_dir = fs::canonicalize(&config.data_dir).ok();
                if parent == config.data_dir || canon_data_dir.as_deref() == Some(parent) {
                    let _ = crate::config::ensure_private_unix_dir(parent);
                }
                let pmeta = fs::symlink_metadata(parent).with_context(|| {
                    format!("failed to stat socket parent dir {}", parent.display())
                })?;
                if pmeta.file_type().is_symlink() || !pmeta.is_dir() || pmeta.uid() != uid {
                    return Err(anyhow!(
                        "Refusing to bind Unix socket in untrusted directory {} (must be a real directory owned by uid {uid})",
                        parent.display()
                    ));
                }
                if (pmeta.mode() & 0o022) != 0 {
                    return Err(anyhow!(
                        "Refusing to bind Unix socket in group/world-writable directory {}",
                        parent.display()
                    ));
                }
            }
            if let Ok(smeta) = fs::symlink_metadata(&sock) {
                if smeta.file_type().is_symlink()
                    || !smeta.file_type().is_socket()
                    || smeta.uid() != uid
                {
                    return Err(anyhow!(
                        "Refusing to remove pre-existing non-socket or foreign-owned path {}",
                        sock.display()
                    ));
                }
                fs::remove_file(&sock)?;
            }
        }

        let db_path = config.db_path();
        let cfg_for_bg = config.clone();
        let store = Arc::new(ChronicleStore::open_for_daemon(config)?);
        let initial_inode = db_file_inode(&db_path);

        // Bind with tight umask (0177 -> 0600) so there is zero race window before chmod.
        let listener = {
            let old_umask = unsafe { libc::umask(0o177) };
            let res = UnixListener::bind(&sock);
            unsafe { libc::umask(old_umask) };
            res.with_context(|| format!("failed to bind Unix socket {}", sock.display()))?
        };
        let _ = fs::set_permissions(&sock, fs::Permissions::from_mode(0o600));
        listener.set_nonblocking(true)?;

        let pid_path = sock.with_extension("pid");
        let _ = fs::write(&pid_path, std::process::id().to_string());
        let _ = fs::set_permissions(&pid_path, fs::Permissions::from_mode(0o600));

        // Persist fallback socket path in `<data_dir>/.daemon_socket` (0600) so clients with
        // different $XDG_RUNTIME_DIR environments always meet at the exact same private socket.
        let sock_marker = crate::config::persisted_socket_marker_path(&cfg_for_bg.data_dir);
        let default_sock = fs::canonicalize(&cfg_for_bg.data_dir)
            .unwrap_or_else(|_| cfg_for_bg.data_dir.clone())
            .join("kiroku.sock");
        if sock != default_sock {
            let tmp_marker = sock_marker.with_extension(format!("tmp.{}", std::process::id()));
            if fs::write(&tmp_marker, format!("{}\n", sock.display())).is_ok() {
                let _ = fs::set_permissions(&tmp_marker, fs::Permissions::from_mode(0o600));
                let _ = fs::rename(&tmp_marker, &sock_marker);
            }
        } else {
            let _ = fs::remove_file(&sock_marker);
        }

        // Release restore_sh now that DB is open & socket is bound; keep _daemon_lock held until exit!
        drop(restore_sh);

        // Background maintenance loops ([watcher], [updates], [sleep]) shared across Unix & Windows
        let bg_handles = super::spawn_background_workers(
            Arc::clone(&store),
            cfg_for_bg.clone(),
            &DAEMON_SHUTDOWN,
        );

        // Optional MCP Streamable HTTP (`2025-03-26`) listener sharing the exact same ChronicleStore + ONNX session
        let http_shutdown = Arc::new(AtomicBool::new(false));
        let http_addr_path = cfg_for_bg.data_dir.join(".http_addr");
        let http_handle = if cfg_for_bg.http.enabled {
            let tok = crate::http_mcp::load_or_create_http_token(&cfg_for_bg)?;
            let (bound, h) = crate::http_mcp::start_http_mcp_server(
                Arc::clone(&store),
                &cfg_for_bg.http.bind,
                tok,
                cfg_for_bg.http.allowed_origins.clone(),
                Arc::clone(&http_shutdown),
            )?;
            let _ = fs::write(&http_addr_path, bound.to_string());
            Some(h)
        } else {
            let _ = fs::remove_file(&http_addr_path);
            None
        };

        super::write_daemon_embedder_sig(&store.config);
        #[cfg(target_os = "macos")]
        crate::setup::spawn_macos_tcc_volume_warmup(cfg_for_bg.clone());
        let my_sig = Arc::new(binary_build_signature_for_config(&store.config));
        let active_clients = Arc::new(AtomicUsize::new(0));
        let db_path_arc = Arc::new(db_path);

        while !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
            // Belt-and-suspenders: if DB inode changed externally or mutex poisoned, exit cleanly
            if !store.is_healthy()
                || (initial_inode.is_some() && db_file_inode(&db_path_arc) != initial_inode)
            {
                DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
                break;
            }
            match listener.accept() {
                Ok((stream, _)) => {
                    let prev = active_clients.fetch_add(1, Ordering::SeqCst);
                    if prev >= MAX_UNIX_CLIENTS {
                        active_clients.fetch_sub(1, Ordering::SeqCst);
                        drop(stream);
                        continue;
                    }
                    let _ = stream.set_nonblocking(false);
                    // 200ms read timeout lets idle client threads wake and exit cleanly in <250ms on shutdown!
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(60)));
                    let st = Arc::clone(&store);
                    let sig = Arc::clone(&my_sig);
                    let active = Arc::clone(&active_clients);
                    let dbp = Arc::clone(&db_path_arc);
                    struct UnixClientSlotGuard(Arc<AtomicUsize>);
                    impl Drop for UnixClientSlotGuard {
                        fn drop(&mut self) {
                            self.0.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    let slot_guard = UnixClientSlotGuard(active);
                    thread::spawn(move || {
                        let _slot = slot_guard;
                        let _ = catch_unwind(AssertUnwindSafe(|| {
                            let _ = handle_daemon_client(st, stream, &sig, &dbp, initial_inode);
                        }));
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(15));
                }
            }
        }

        // Stop accepting new connections immediately (both Unix socket and optional HTTP listener)
        http_shutdown.store(true, Ordering::SeqCst);
        let _ = fs::remove_file(&http_addr_path);
        drop(listener);
        let _ = fs::remove_file(&sock);

        // Drain in-flight client handlers (up to 3s) and queued async embeds (up to 2s)
        // before closing SQLite & releasing .daemon.lock
        let drain_deadline = Instant::now() + Duration::from_secs(3);
        while active_clients.load(Ordering::SeqCst) > 0 && Instant::now() < drain_deadline {
            thread::sleep(Duration::from_millis(10));
        }
        if let Some(h) = http_handle {
            let _ = h.join();
        }
        let _ = store.wait_async_embeds_idle(Duration::from_secs(2));
        let workers_drained =
            super::drain_background_workers(bg_handles, &store, Duration::from_secs(2));

        let _ = fs::remove_file(&pid_path);
        super::remove_daemon_embedder_sig(&cfg_for_bg.data_dir);
        if sock != default_sock {
            let _ = fs::remove_file(&sock_marker);
        }
        drop(store);

        // If chronicle.db was manually swapped underneath us (inode changed), SQLite deliberately
        // skips checkpointing the unlinked inode and leaves the OLD DB's -wal/-shm next to the new file.
        // While still holding _daemon_lock (and after workers & our DB handle are fully closed),
        // remove those stale sidecars so the swapped-in DB opens cleanly without replaying mismatched WAL frames!
        if workers_drained
            && initial_inode.is_some()
            && db_file_inode(&db_path_arc) != initial_inode
        {
            for suffix in ["-wal", "-shm"] {
                let sidecar = PathBuf::from(format!("{}{suffix}", db_path_arc.to_string_lossy()));
                let _ = fs::remove_file(sidecar);
            }
        }
        // _daemon_lock drops here, signaling to restore / new daemons that this process is 100% finished
        Ok(())
    }

    enum BoundedLineStatus {
        Complete,
        Eof,
        TooLarge,
    }

    /// Incrementally read bytes up to `\n` into `out`, strictly enforcing `max_bytes`
    /// without buffering unbounded frames in memory.
    fn read_bounded_ndjson_once(
        reader: &mut BufReader<UnixStream>,
        out: &mut Vec<u8>,
        max_bytes: usize,
    ) -> std::io::Result<BoundedLineStatus> {
        loop {
            let buf = reader.fill_buf()?;
            if buf.is_empty() {
                return Ok(BoundedLineStatus::Eof);
            }
            if let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
                let take = nl_pos + 1;
                if out.len().saturating_add(take) > max_bytes {
                    reader.consume(take);
                    return Ok(BoundedLineStatus::TooLarge);
                }
                out.extend_from_slice(&buf[..take]);
                reader.consume(take);
                return Ok(BoundedLineStatus::Complete);
            }
            let avail = buf.len();
            if out.len().saturating_add(avail) > max_bytes {
                reader.consume(avail);
                return Ok(BoundedLineStatus::TooLarge);
            }
            out.extend_from_slice(buf);
            reader.consume(avail);
            if out.len() >= max_bytes {
                return Ok(BoundedLineStatus::TooLarge);
            }
        }
    }

    fn handle_daemon_client(
        store: Arc<ChronicleStore>,
        stream: UnixStream,
        daemon_sig: &str,
        db_path: &Path,
        initial_inode: Option<(u64, u64)>,
    ) -> Result<()> {
        let mut writer = stream.try_clone()?;
        let mut reader = BufReader::new(stream);
        let mut raw_line: Vec<u8> = Vec::new();
        loop {
            if DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                break;
            }
            match read_bounded_ndjson_once(&mut reader, &mut raw_line, MAX_SOCKET_FRAME_BYTES) {
                Ok(BoundedLineStatus::Eof) => {
                    if raw_line.iter().all(|b| b.is_ascii_whitespace()) {
                        break; // Clean EOF
                    }
                }
                Ok(BoundedLineStatus::Complete) => {}
                Ok(BoundedLineStatus::TooLarge) => {
                    let reply = DaemonReply {
                        response: Some(json!({
                            "jsonrpc": "2.0",
                            "id": Value::Null,
                            "error": {
                                "code": -32600,
                                "message": "Request frame exceeds 4 MiB limit"
                            }
                        })),
                        daemon_sig: Some(daemon_sig.to_string()),
                    };
                    if let Ok(mut out) = serde_json::to_string(&reply) {
                        out.push('\n');
                        let _ = writer.write_all(out.as_bytes());
                        let _ = writer.flush();
                    }
                    break;
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    // Periodic 200ms wakeup so idle client handlers exit immediately on shutdown/inode-swap
                    // without discarding any partially buffered JSON bytes in `raw_line`!
                    continue;
                }
                Err(_) => break,
            }
            let payload_bytes = std::mem::take(&mut raw_line);
            let payload = match String::from_utf8(payload_bytes) {
                Ok(s) => s,
                Err(_) => continue,
            };
            if payload.trim().is_empty() {
                continue;
            }
            let env_msg: DaemonEnvelope = match serde_json::from_str(&payload) {
                Ok(m) => m,
                Err(_) => continue,
            };

            // Per-request belt-and-suspenders DB inode + mutex health verification!
            // If chronicle.db was replaced underneath us or a lock poisoned, refuse to serve & shut down immediately.
            if !store.is_healthy()
                || (initial_inode.is_some() && db_file_inode(db_path) != initial_inode)
            {
                DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
                break;
            }

            let method = env_msg
                .request
                .get("method")
                .and_then(Value::as_str)
                .unwrap_or("");
            let req_id = env_msg.request.get("id").cloned();

            // Internal daemon control RPCs
            if method == "daemon/version" {
                let reply = DaemonReply {
                    response: Some(json!({
                        "jsonrpc": "2.0",
                        "id": req_id.unwrap_or(json!(0)),
                        "result": {
                            "daemon_sig": daemon_sig,
                            "pid": std::process::id(),
                            "healthy": store.is_healthy(),
                            "rev": effective_chronicle_rev(&store),
                            "protocol_version": DAEMON_PROTOCOL_VERSION,
                        }
                    })),
                    daemon_sig: Some(daemon_sig.to_string()),
                };
                let mut out = serde_json::to_string(&reply)?;
                out.push('\n');
                let _ = writer.write_all(out.as_bytes());
                let _ = writer.flush();
                continue;
            }
            if method == "daemon/status" {
                let reply = DaemonReply {
                    response: Some(json!({
                        "jsonrpc": "2.0",
                        "id": req_id.unwrap_or(json!(0)),
                        "result": {
                            "daemon_sig": daemon_sig,
                            "pid": std::process::id(),
                            "healthy": store.is_healthy(),
                            "rev": effective_chronicle_rev(&store),
                            "protocol_version": DAEMON_PROTOCOL_VERSION,
                            "capabilities": ["version", "status", "subscribe", "shutdown", "chronicle"],
                            "embedder_loaded": store.embedder_session_loaded(),
                        }
                    })),
                    daemon_sig: Some(daemon_sig.to_string()),
                };
                let mut out = serde_json::to_string(&reply)?;
                out.push('\n');
                let _ = writer.write_all(out.as_bytes());
                let _ = writer.flush();
                continue;
            }
            if method == "daemon/subscribe" {
                let mut last_rev = effective_chronicle_rev(&store);
                let hello = json!({
                    "event": "subscribed",
                    "pid": std::process::id(),
                    "rev": last_rev,
                    "protocol_version": DAEMON_PROTOCOL_VERSION,
                });
                let mut out = serde_json::to_string(&hello)?;
                out.push('\n');
                if writer.write_all(out.as_bytes()).is_err() || writer.flush().is_err() {
                    break;
                }
                let mut ticks_since_hb: u32 = 0;
                while !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_millis(300));
                    if !store.is_healthy()
                        || (initial_inode.is_some() && db_file_inode(db_path) != initial_inode)
                    {
                        DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
                        break;
                    }
                    let rev = effective_chronicle_rev(&store);
                    ticks_since_hb += 1;
                    if rev != last_rev {
                        last_rev = rev;
                        ticks_since_hb = 0;
                        let ev = json!({
                            "event": "chronicle_changed",
                            "pid": std::process::id(),
                            "rev": rev,
                        });
                        let mut line_out = serde_json::to_string(&ev)?;
                        line_out.push('\n');
                        if writer.write_all(line_out.as_bytes()).is_err() || writer.flush().is_err()
                        {
                            break;
                        }
                    } else if ticks_since_hb >= 50 {
                        // ~15s lightweight heartbeat so dropped clients disconnect promptly
                        ticks_since_hb = 0;
                        let hb = json!({
                            "event": "heartbeat",
                            "pid": std::process::id(),
                            "rev": last_rev,
                            "healthy": true,
                        });
                        let mut line_out = serde_json::to_string(&hb)?;
                        line_out.push('\n');
                        if writer.write_all(line_out.as_bytes()).is_err() || writer.flush().is_err()
                        {
                            break;
                        }
                    }
                }
                break;
            }
            if method == "daemon/shutdown" {
                DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
                let reply = DaemonReply {
                    response: Some(json!({
                        "jsonrpc": "2.0",
                        "id": req_id.unwrap_or(json!(0)),
                        "result": { "shutting_down": true, "pid": std::process::id() }
                    })),
                    daemon_sig: Some(daemon_sig.to_string()),
                };
                let mut out = serde_json::to_string(&reply)?;
                out.push('\n');
                let _ = writer.write_all(out.as_bytes());
                let _ = writer.flush();
                break;
            }
            if method.starts_with("chronicle/") {
                let resp = match catch_unwind(AssertUnwindSafe(|| {
                    crate::chronicle_rpc::handle_jsonrpc_chronicle(
                        &store,
                        &env_msg.request,
                        Some(json!(0)),
                    )
                })) {
                    Ok(r) => r,
                    Err(_) => {
                        if !store.is_healthy() {
                            DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
                        }
                        Some(json!({
                            "jsonrpc": "2.0",
                            "id": req_id.unwrap_or(json!(0)),
                            "error": {
                                "code": -32603,
                                "message": "Internal daemon panic caught safely"
                            }
                        }))
                    }
                };
                let reply = DaemonReply {
                    response: resp,
                    daemon_sig: Some(daemon_sig.to_string()),
                };
                let mut out = serde_json::to_string(&reply)?;
                out.push('\n');
                if writer.write_all(out.as_bytes()).is_err() || writer.flush().is_err() {
                    break;
                }
                continue;
            }

            let mutates_chronicle = method == "tools/call"
                && matches!(
                    env_msg
                        .request
                        .pointer("/params/name")
                        .and_then(Value::as_str),
                    Some(
                        "kiroku_record"
                            | "kiroku_amend"
                            | "kiroku_fact_set"
                            | "kiroku_consolidate"
                            | "kiroku_core_update"
                            | "kiroku_pending"
                            | "kiroku_agents"
                    )
                );

            let ctx = CallContext {
                default_agent_id: env_msg.default_agent_id,
                thread_id: env_msg.thread_id,
                brief_budget: env_msg.brief_budget,
            };
            let req_sleep_origin =
                crate::models::normalize_dream_kind(env_msg.sleep_origin.as_deref());
            let resp = match catch_unwind(AssertUnwindSafe(|| {
                crate::mcp::handle_jsonrpc_message_with_options(
                    &store,
                    &env_msg.request,
                    &ctx,
                    None,
                    req_sleep_origin,
                )
            })) {
                Ok(r) => r,
                Err(_) => {
                    // If the panic poisoned any internal mutex, mark daemon for immediate clean exit
                    if !store.is_healthy() {
                        DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
                    }
                    req_id.map(|id| {
                        json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {
                                "code": -32603,
                                "message": "Internal daemon panic caught safely"
                            }
                        })
                    })
                }
            };
            if mutates_chronicle {
                bump_chronicle_rev();
            }

            let reply = DaemonReply {
                response: resp,
                daemon_sig: Some(daemon_sig.to_string()),
            };
            let mut out = serde_json::to_string(&reply)?;
            out.push('\n');
            if writer.write_all(out.as_bytes()).is_err() || writer.flush().is_err() {
                break;
            }
        }
        Ok(())
    }

    fn query_daemon_version(stream: &mut UnixStream) -> Option<(String, bool)> {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let env_msg = DaemonEnvelope {
            default_agent_id: "default".to_string(),
            thread_id: None,
            request: json!({"jsonrpc": "2.0", "id": 0, "method": "daemon/version"}),
            client_sig: Some(binary_build_signature()),
            brief_budget: None,
            sleep_origin: None,
        };
        let mut wire = serde_json::to_string(&env_msg).ok()?;
        wire.push('\n');
        stream.write_all(wire.as_bytes()).ok()?;
        stream.flush().ok()?;
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let mut line = String::new();
        let n = reader.read_line(&mut line).ok()?;
        if n == 0 {
            return None;
        }
        let reply: DaemonReply = serde_json::from_str(&line).ok()?;
        let healthy = reply
            .response
            .as_ref()
            .and_then(|r| r["result"]["healthy"].as_bool())
            .unwrap_or(true);
        let sig = reply.daemon_sig.or_else(|| {
            reply
                .response
                .as_ref()
                .and_then(|r| r["result"]["daemon_sig"].as_str())
                .map(str::to_string)
        })?;
        Some((sig, healthy))
    }

    fn verify_connected_peer_euid(stream: &UnixStream, uid: libc::uid_t) -> Result<()> {
        use std::os::unix::io::AsRawFd;
        #[cfg(any(
            target_os = "macos",
            target_os = "freebsd",
            target_os = "openbsd",
            target_os = "netbsd",
            target_os = "dragonfly"
        ))]
        {
            let mut peer_uid: libc::uid_t = 0;
            let mut peer_gid: libc::gid_t = 0;
            let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut peer_uid, &mut peer_gid) };
            if rc != 0 || peer_uid != uid {
                return Err(anyhow!(
                    "Refusing Unix socket connection: peer uid check failed (expected {uid})"
                ));
            }
        }
        #[cfg(target_os = "linux")]
        {
            let mut cred: libc::ucred = unsafe { std::mem::zeroed() };
            let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
            let rc = unsafe {
                libc::getsockopt(
                    stream.as_raw_fd(),
                    libc::SOL_SOCKET,
                    libc::SO_PEERCRED,
                    (&mut cred as *mut libc::ucred).cast(),
                    &mut len,
                )
            };
            if rc != 0 || cred.uid != uid {
                return Err(anyhow!(
                    "Refusing Unix socket connection: SO_PEERCRED uid mismatch (expected {uid})"
                ));
            }
        }
        Ok(())
    }

    fn legacy_tmp_socket_path(data_dir: &Path) -> PathBuf {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(data_dir.to_string_lossy().as_bytes());
        let short = &hex::encode(h.finalize())[..10];
        let uid = unsafe { libc::geteuid() };
        PathBuf::from(format!("/tmp/kiroku-{uid}-{short}.sock"))
    }

    /// Connect to a legacy pre-v1.3.5 `/tmp/kiroku-<uid>-<hash>.sock` socket solely to check its
    /// version or send `daemon/shutdown` during upgrade. Still strictly verifies non-symlink `lstat`,
    /// `S_IFSOCK`, socket owner `uid == euid`, and kernel peer credentials (`getpeereid`/`SO_PEERCRED`).
    fn connect_verified_legacy_tmp_socket(legacy_sock: &Path) -> Result<UnixStream> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let uid = unsafe { libc::geteuid() };
        let smeta = fs::symlink_metadata(legacy_sock)
            .with_context(|| format!("failed to stat legacy socket {}", legacy_sock.display()))?;
        if smeta.file_type().is_symlink() || !smeta.file_type().is_socket() || smeta.uid() != uid {
            return Err(anyhow!(
                "Refusing legacy socket {}: not an euid-owned Unix socket",
                legacy_sock.display()
            ));
        }
        let stream = UnixStream::connect(legacy_sock)?;
        verify_connected_peer_euid(&stream, uid)?;
        Ok(stream)
    }

    /// Verify socket path, parent directory, and connected peer UID all belong to `geteuid()`.
    fn connect_verified_unix_socket(socket_path: &Path) -> Result<UnixStream> {
        use std::os::unix::fs::{FileTypeExt, MetadataExt};
        let uid = unsafe { libc::geteuid() };
        if let Some(parent) = socket_path.parent() {
            let pmeta = fs::symlink_metadata(parent)
                .with_context(|| format!("failed to stat socket parent {}", parent.display()))?;
            if pmeta.file_type().is_symlink()
                || !pmeta.is_dir()
                || pmeta.uid() != uid
                || (pmeta.mode() & 0o022) != 0
            {
                return Err(anyhow!(
                    "Refusing to connect to Unix socket in untrusted directory {}",
                    parent.display()
                ));
            }
        }
        let smeta = fs::symlink_metadata(socket_path)
            .with_context(|| format!("failed to stat socket {}", socket_path.display()))?;
        if smeta.file_type().is_symlink() || !smeta.file_type().is_socket() || smeta.uid() != uid {
            return Err(anyhow!(
                "Refusing to connect to non-socket or foreign-owned path {}",
                socket_path.display()
            ));
        }
        let stream = UnixStream::connect(socket_path)?;
        verify_connected_peer_euid(&stream, uid)?;
        Ok(stream)
    }

    fn read_verified_pid(pid_path: &Path) -> Option<libc::pid_t> {
        use std::os::unix::fs::MetadataExt;
        let uid = unsafe { libc::geteuid() };
        if let Some(parent) = pid_path.parent() {
            let pm = fs::symlink_metadata(parent).ok()?;
            if pm.file_type().is_symlink()
                || !pm.is_dir()
                || pm.uid() != uid
                || (pm.mode() & 0o022) != 0
            {
                return None;
            }
        }
        let meta = fs::symlink_metadata(pid_path).ok()?;
        if meta.file_type().is_symlink() || !meta.is_file() || meta.uid() != uid {
            return None;
        }
        let pid_str = fs::read_to_string(pid_path).ok()?;
        let pid = pid_str.trim().parse::<libc::pid_t>().ok()?;
        if pid > 1 { Some(pid) } else { None }
    }

    /// Gracefully stop a running daemon bound to `socket_path` (or a legacy pre-v1.3.5 fallback path)
    /// and wait until its `.daemon.lock` is completely released.
    pub fn stop_daemon_if_running(socket_path: &Path, data_dir: &Path) -> Result<bool> {
        let dlock = daemon_lock_path(data_dir);
        let mut was_running = false;

        // Probe primary socket path + any persisted marker + legacy v1.3.4 /tmp/kiroku-<uid>-<hash>.sock
        let mut candidates: Vec<(PathBuf, bool)> = vec![(socket_path.to_path_buf(), false)];
        let marker = crate::config::persisted_socket_marker_path(data_dir);
        if let Ok(saved) = fs::read_to_string(&marker) {
            let p = PathBuf::from(saved.trim());
            if !p.as_os_str().is_empty() && !candidates.iter().any(|(c, _)| c == &p) {
                candidates.push((p, false));
            }
        }
        let legacy = legacy_tmp_socket_path(data_dir);
        if !candidates.iter().any(|(c, _)| c == &legacy) {
            candidates.push((legacy, true));
        }

        for (cand, is_legacy_tmp) in &candidates {
            let conn = if *is_legacy_tmp {
                connect_verified_legacy_tmp_socket(cand)
            } else {
                connect_verified_unix_socket(cand)
            };
            if let Ok(mut stream) = conn {
                was_running = true;
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                let env_msg = DaemonEnvelope {
                    default_agent_id: "default".to_string(),
                    thread_id: None,
                    request: json!({"jsonrpc": "2.0", "id": 0, "method": "daemon/shutdown"}),
                    client_sig: Some(binary_build_signature()),
                    brief_budget: None,
                    sleep_origin: None,
                };
                if let Ok(mut wire) = serde_json::to_string(&env_msg) {
                    wire.push('\n');
                    let _ = stream.write_all(wire.as_bytes());
                    let _ = stream.flush();
                    let mut reader = BufReader::new(stream);
                    let mut buf = String::new();
                    let _ = reader.read_line(&mut buf);
                }
                for _ in 0..175 {
                    let sock_gone = if *is_legacy_tmp {
                        !cand.exists() || connect_verified_legacy_tmp_socket(cand).is_err()
                    } else {
                        !cand.exists() || connect_verified_unix_socket(cand).is_err()
                    };
                    let lock_free = FileLock::try_acquire_exclusive(&dlock)
                        .ok()
                        .flatten()
                        .is_some();
                    if sock_gone && lock_free {
                        return Ok(true);
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
        }

        if FileLock::try_acquire_exclusive(&dlock)
            .ok()
            .flatten()
            .is_none()
        {
            // Daemon holds .daemon.lock even though socket isn't accepting yet (mid-startup)
            was_running = true;
        }

        // Fallback: SIGTERM PID from verified euid-owned pidfile if still running
        let pid_path = socket_path.with_extension("pid");
        if connect_verified_unix_socket(socket_path).is_ok()
            || FileLock::try_acquire_exclusive(&dlock)
                .ok()
                .flatten()
                .is_none()
        {
            was_running = true;
            if let Some(pid) = read_verified_pid(&pid_path) {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
                for _ in 0..150 {
                    let sock_gone = connect_verified_unix_socket(socket_path).is_err();
                    let lock_free = FileLock::try_acquire_exclusive(&dlock)
                        .ok()
                        .flatten()
                        .is_some();
                    if sock_gone && lock_free {
                        break;
                    }
                    thread::sleep(Duration::from_millis(20));
                }
            }
            if socket_path
                .parent()
                .is_some_and(crate::config::is_trusted_unix_dir)
            {
                let _ = fs::remove_file(socket_path);
                let _ = fs::remove_file(&pid_path);
            }
        }

        if FileLock::try_acquire_exclusive(&dlock)
            .ok()
            .flatten()
            .is_none()
        {
            anyhow::bail!(
                "Failed to stop running kiroku daemon holding {}; stop it manually before proceeding",
                dlock.display()
            );
        }
        Ok(was_running)
    }

    fn connect_or_spawn_daemon(config: &ChronicleConfig) -> Result<UnixStream> {
        // Acquire shared lock on .restore.lock so if `restore` is mid-swap, we pause cleanly (~50 ms)
        // instead of racing and spawning a daemon against the old pre-restore DB inode!
        let _restore_sh = FileLock::acquire_shared(&restore_lock_path(&config.data_dir))?;

        let sock = &config.socket_path;
        let my_sig = binary_build_signature_for_config(config);

        if let Ok(mut s) = connect_verified_unix_socket(sock) {
            // Verify daemon binary signature + health.
            // "Newer wins": an older client shim NEVER kills a newer running daemon (stops stale-shim
            // ping-pong loops during in-place upgrades!).
            let my_ver = env!("CARGO_PKG_VERSION");
            match query_daemon_version(&mut s) {
                Some((ref sig, true)) => {
                    let daemon_ver = sig.split(':').next().unwrap_or("");
                    if sig == &my_sig || crate::setup::is_newer_version(daemon_ver, my_ver) {
                        let _ = s.set_read_timeout(Some(Duration::from_secs(120)));
                        let _ = s.set_write_timeout(Some(Duration::from_secs(15)));
                        return Ok(s);
                    }
                    drop(s);
                    let _ = stop_daemon_if_running(sock, &config.data_dir);
                }
                _ => {
                    drop(s);
                    let _ = stop_daemon_if_running(sock, &config.data_dir);
                }
            }
        }

        // Seamless upgrade handoff: if `.daemon.lock` is held by an older pre-v1.3.5 daemon still
        // listening on the legacy `/tmp/kiroku-<uid>-<hash>.sock` path, verify peer UID + version
        // and gracefully stop it before spawning the new private-dir daemon!
        let dlock = daemon_lock_path(&config.data_dir);
        if FileLock::try_acquire_exclusive(&dlock)
            .ok()
            .flatten()
            .is_none()
        {
            let legacy = legacy_tmp_socket_path(&config.data_dir);
            if legacy != *sock
                && let Ok(mut ls) = connect_verified_legacy_tmp_socket(&legacy)
            {
                let my_ver = env!("CARGO_PKG_VERSION");
                let keep_legacy = match query_daemon_version(&mut ls) {
                    Some((ref sig, true)) => {
                        let daemon_ver = sig.split(':').next().unwrap_or("");
                        crate::setup::is_newer_version(daemon_ver, my_ver)
                    }
                    _ => false,
                };
                drop(ls);
                if !keep_legacy {
                    let _ = stop_daemon_if_running(sock, &config.data_dir);
                }
            }
        }

        // Spawn detached daemon process pointing at the exact same data_dir.
        // When `config.toml` exists on disk, let the daemon load `[embedder]` directly from
        // `config.toml` (and scrub inherited `KIROKU_EMBED*` env overrides) so hot-reloads
        // never get shadowed and harnesses with per-process env vars don't ping-pong restart!
        let exe = env::current_exe().context("current_exe")?;
        let mut cmd = Command::new(exe);
        cmd.arg("--data-dir")
            .arg(&config.data_dir)
            .arg("daemon")
            .env("KIROKU_TZ", &config.timezone_name)
            .env("KIROKU_SOCKET", sock)
            .env("NEON_CHRONICLE_TZ", &config.timezone_name)
            .env("NEON_CHRONICLE_SOCKET", sock)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        super::configure_spawned_daemon_embedder_env(&mut cmd, config);
        crate::setup::sanitize_child_tmpdir(
            &mut cmd,
            Some(&config.sleep.resolve_sandbox_root(&config.data_dir)),
        );

        // Detach into new session so daemon survives when a single harness tab closes
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            unsafe {
                cmd.pre_exec(|| {
                    libc::setsid();
                    Ok(())
                });
            }
        }

        let _child = cmd.spawn().context("failed to spawn kiroku daemon")?;

        // Wait up to 45 seconds (in 25 ms increments) for socket readiness so first-time migrations
        // on large 500 MB+ v1 stores never time out while fast boots still connect in ~25 ms!
        for _ in 0..1800 {
            if let Ok(s) = connect_verified_unix_socket(sock) {
                let _ = s.set_read_timeout(Some(Duration::from_secs(120)));
                let _ = s.set_write_timeout(Some(Duration::from_secs(15)));
                return Ok(s);
            }
            thread::sleep(Duration::from_millis(25));
        }
        anyhow::bail!("timed out waiting for daemon socket {}", sock.display())
    }

    fn current_thread_id() -> Option<String> {
        env::var("T3_THREAD_ID")
            .or_else(|_| env::var("OPENCODE_SESSION_ID"))
            .or_else(|_| env::var("CLAUDE_SESSION_ID"))
            .ok()
            .filter(|s| !s.trim().is_empty())
    }

    /// Non-blocking pre-flight check to detect if the daemon already closed our Unix stream
    /// (e.g., after `restore` or a version upgrade) BEFORE we ever write a request.
    fn is_stream_peer_closed(stream: &UnixStream) -> bool {
        let mut b = [0u8; 1];
        let n = unsafe {
            libc::recv(
                stream.as_raw_fd(),
                b.as_mut_ptr() as *mut libc::c_void,
                1,
                libc::MSG_PEEK | libc::MSG_DONTWAIT,
            )
        };
        if n == 0 {
            return true; // Peer cleanly closed EOF
        }
        if n < 0 {
            let err = std::io::Error::last_os_error();
            let code = err.raw_os_error().unwrap_or(0);
            if code == libc::EAGAIN || code == libc::EWOULDBLOCK {
                return false; // Still alive, just nothing buffered
            }
            return true; // ECONNRESET / EPIPE / etc.
        }
        false
    }

    /// Only read-only / idempotent JSON-RPC calls may safely retry if the daemon drops mid-flight.
    fn is_idempotent_mcp_request(req: &Value) -> bool {
        let method = req.get("method").and_then(Value::as_str).unwrap_or("");
        if method.starts_with("chronicle/") {
            return true;
        }
        match method {
            "initialize" | "ping" | "tools/list" => true,
            "tools/call" => {
                let tool = req
                    .get("params")
                    .and_then(|p| p.get("name"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                match tool {
                    "kiroku_boot" | "kiroku_timeline" | "kiroku_search" | "kiroku_read"
                    | "chronicle_boot" | "chronicle_timeline" | "chronicle_search"
                    | "chronicle_read" => true,
                    "kiroku_agents" | "chronicle_agents" => {
                        let act = req
                            .get("params")
                            .and_then(|p| p.get("arguments"))
                            .and_then(|a| a.get("action"))
                            .and_then(Value::as_str)
                            .unwrap_or("list");
                        act == "list"
                    }
                    "kiroku_record" | "chronicle_record" => req
                        .get("params")
                        .and_then(|p| p.get("arguments"))
                        .and_then(|a| a.get("idempotency_key"))
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .is_some_and(|k| !k.is_empty()),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Run the stdio MCP server. Uses shared local daemon by default (<5 ms connect, shared RAM),
    /// or standalone in-process mode if `standalone == true` or `NEON_CHRONICLE_NO_DAEMON=1`.
    pub fn run_mcp_stdio(config: ChronicleConfig, standalone: bool) -> Result<()> {
        let force_standalone = standalone
            || crate::config::env_kiroku("NO_DAEMON")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);

        let sleep_origin = crate::mcp::current_sleep_origin();
        let ctx = CallContext {
            default_agent_id: config.default_agent_id.clone(),
            thread_id: current_thread_id(),
            brief_budget: Some(config.brief_budget_bytes),
        };

        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out_lock = stdout.lock();

        if force_standalone {
            let store = ChronicleStore::open(config)?;
            for line in stdin.lock().lines() {
                let line = line?;
                if line.trim().is_empty() {
                    continue;
                }
                let req: Value = match serde_json::from_str(&line) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                if let Some(resp) = crate::mcp::handle_jsonrpc_message_with_options(
                    &store,
                    &req,
                    &ctx,
                    None,
                    sleep_origin.as_deref(),
                ) {
                    let s = serde_json::to_string(&resp)?;
                    writeln!(out_lock, "{s}")?;
                    out_lock.flush()?;
                }
            }
            return Ok(());
        }

        // Shared daemon path with pre-flight liveness check, safe idempotent-only retry,
        // failure-cooldown circuit breaker, and non-fatal JSON-RPC error reporting so transient
        // socket/reconnect hiccups NEVER kill the `kiroku mcp` stdio bridge process (Issue #24).
        let my_sig = binary_build_signature_for_config(&config);
        const CONNECT_COOLDOWN: Duration = Duration::from_secs(10);
        let mut last_connect_fail: Option<Instant> = None;
        let try_connect = |cfg: &ChronicleConfig,
                           last_fail: &mut Option<Instant>|
         -> Option<(UnixStream, BufReader<UnixStream>)> {
            if let Some(prev) = *last_fail
                && prev.elapsed() < CONNECT_COOLDOWN
            {
                return None;
            }
            for attempt in 0..2 {
                if let Ok(s) = connect_or_spawn_daemon(cfg)
                    && let Ok(cloned) = s.try_clone()
                {
                    *last_fail = None;
                    return Some((s, BufReader::new(cloned)));
                }
                if attempt == 0 {
                    thread::sleep(Duration::from_millis(50));
                }
            }
            *last_fail = Some(Instant::now());
            None
        };
        let emit_rpc_err =
            |out_lock: &mut std::io::StdoutLock<'_>, id: Option<Value>, msg: &str| {
                if let Some(id) = id {
                    let err_resp = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": {
                            "code": -32000,
                            "message": msg
                        }
                    });
                    if let Ok(s) = serde_json::to_string(&err_resp) {
                        let _ = writeln!(out_lock, "{s}");
                        let _ = out_lock.flush();
                    }
                }
            };

        let mut conn_opt = try_connect(&config, &mut last_connect_fail);

        for line in stdin.lock().lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            if line.trim().is_empty() {
                continue;
            }
            let req: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let req_id = req.get("id").cloned();
            let is_tools_call = req.get("method").and_then(Value::as_str) == Some("tools/call");
            let idempotent = is_idempotent_mcp_request(&req);

            // Pre-flight check: if daemon already exited or we have no live socket, reconnect
            // cleanly BEFORE writing anything so writes never hit a dead pipe.
            let need_connect = match conn_opt {
                None => true,
                Some((ref s, _)) => is_stream_peer_closed(s),
            };
            if need_connect {
                conn_opt = try_connect(&config, &mut last_connect_fail);
            }

            let env_msg = DaemonEnvelope {
                default_agent_id: ctx.default_agent_id.clone(),
                thread_id: ctx.thread_id.clone(),
                request: req,
                client_sig: Some(my_sig.clone()),
                brief_budget: ctx.brief_budget,
                sleep_origin: sleep_origin.clone(),
            };
            let mut wire = match serde_json::to_string(&env_msg) {
                Ok(w) => w,
                Err(e) => {
                    emit_rpc_err(
                        &mut out_lock,
                        req_id,
                        &format!("Failed to serialize daemon envelope: {e}"),
                    );
                    continue;
                }
            };
            wire.push('\n');

            let mut reply_line = String::new();
            let (mut write_ok, mut read_ok, mut timed_out) = (false, false, false);
            if let Some((ref mut stream, ref mut reader)) = conn_opt {
                write_ok = stream.write_all(wire.as_bytes()).is_ok() && stream.flush().is_ok();
                if write_ok {
                    read_ok = match reader.read_line(&mut reply_line) {
                        Ok(n) => n > 0,
                        Err(e)
                            if e.kind() == std::io::ErrorKind::TimedOut
                                || e.kind() == std::io::ErrorKind::WouldBlock =>
                        {
                            timed_out = true;
                            false
                        }
                        Err(_) => false,
                    };
                }
            }

            if !write_ok || !read_ok {
                // Safe to reconnect & resend ONLY if write failed before delivery OR the request is idempotent.
                if !write_ok || idempotent {
                    conn_opt = try_connect(&config, &mut last_connect_fail);
                    reply_line.clear();
                    let retry_ok = if let Some((ref mut stream, ref mut reader)) = conn_opt {
                        stream.write_all(wire.as_bytes()).is_ok()
                            && stream.flush().is_ok()
                            && reader
                                .read_line(&mut reply_line)
                                .map(|n| n > 0)
                                .unwrap_or(false)
                    } else {
                        false
                    };
                    if !retry_ok {
                        conn_opt = None;
                        let msg = if timed_out {
                            "Daemon request timed out after 120s (busy with background maintenance); retry succeeded=false"
                        } else {
                            "Daemon temporarily unavailable after reconnect retry; bridge remains active"
                        };
                        emit_rpc_err(&mut out_lock, req_id, msg);
                        continue;
                    }
                } else {
                    // Mutating call timed out or disconnected mid-flight: do NOT blindly replay and risk duplicate commit!
                    let msg = if timed_out {
                        "Daemon response timed out after 120s mid-write; mutation may still have committed — inspect state before retrying"
                    } else {
                        "Daemon connection closed mid-write; not retried to avoid duplicate mutation"
                    };
                    emit_rpc_err(&mut out_lock, req_id, msg);
                    // Re-establish clean connection for subsequent calls (non-fatal if still restarting)
                    conn_opt = try_connect(&config, &mut last_connect_fail);
                    continue;
                }
            }

            match serde_json::from_str::<DaemonReply>(&reply_line) {
                Ok(reply) => {
                    if let Some(mut resp) = reply.response {
                        if is_tools_call {
                            crate::mcp::append_sleep_clock_notice_to_response(&mut resp);
                        }
                        if let Ok(s) = serde_json::to_string(&resp)
                            && (writeln!(out_lock, "{s}").is_err() || out_lock.flush().is_err())
                        {
                            break;
                        }
                    }
                }
                Err(e) => {
                    conn_opt = None;
                    emit_rpc_err(
                        &mut out_lock,
                        req_id,
                        &format!("Malformed reply from Kiroku daemon (connection reset): {e}"),
                    );
                }
            }
        }
        Ok(())
    }

    pub fn check_daemon_alive(socket_path: &Path) -> bool {
        connect_verified_unix_socket(socket_path).is_ok()
    }
} // mod platform (unix)

#[cfg(not(unix))]
mod platform {
    use std::env;
    use std::fs;
    #[cfg(windows)]
    use std::fs::{File, OpenOptions};
    use std::io::{BufRead, Write};
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::thread;
    use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

    use anyhow::{Context, Result};
    use serde_json::Value;

    use crate::config::ChronicleConfig;
    use crate::mcp::CallContext;
    use crate::storage::ChronicleStore;

    static DAEMON_SHUTDOWN: AtomicBool = AtomicBool::new(false);

    /// Cross-process OS handle lock on Windows (using `CreateFileW` sharing modes: `share_mode(0)` for
    /// exclusive, `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` for shared).
    /// Automatically released by the Windows kernel on drop or process termination.
    pub struct FileLock {
        #[cfg(windows)]
        _file: File,
    }

    #[cfg(windows)]
    fn is_lock_contention(err: &std::io::Error) -> bool {
        // ERROR_SHARING_VIOLATION (32) / ERROR_LOCK_VIOLATION (33) only — do NOT mask real
        // ACL/read-only PermissionDenied errors as lock contention.
        matches!(err.raw_os_error(), Some(32) | Some(33))
    }

    impl FileLock {
        #[cfg(windows)]
        fn open_with_share_mode(path: &Path, share_mode: u32) -> std::io::Result<File> {
            use std::os::windows::fs::OpenOptionsExt;
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            OpenOptions::new()
                .create(true)
                .read(true)
                .write(true)
                .truncate(false)
                .share_mode(share_mode)
                .open(path)
        }

        pub fn acquire_shared(path: &Path) -> Result<Self> {
            #[cfg(windows)]
            {
                const SHARE_ALL: u32 = 1 | 2 | 4;
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    match Self::open_with_share_mode(path, SHARE_ALL) {
                        Ok(file) => return Ok(Self { _file: file }),
                        Err(e) if is_lock_contention(&e) && Instant::now() < deadline => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(e) => {
                            return Err(anyhow::Error::from(e)).with_context(|| {
                                format!("failed to acquire shared lock {}", path.display())
                            });
                        }
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = path;
                Ok(Self {})
            }
        }

        pub fn acquire_exclusive(path: &Path) -> Result<Self> {
            #[cfg(windows)]
            {
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    match Self::open_with_share_mode(path, 0) {
                        Ok(file) => return Ok(Self { _file: file }),
                        Err(e) if is_lock_contention(&e) && Instant::now() < deadline => {
                            thread::sleep(Duration::from_millis(25));
                        }
                        Err(e) => {
                            return Err(anyhow::Error::from(e)).with_context(|| {
                                format!("failed to acquire exclusive lock {}", path.display())
                            });
                        }
                    }
                }
            }
            #[cfg(not(windows))]
            {
                let _ = path;
                Ok(Self {})
            }
        }

        pub fn try_acquire_exclusive(path: &Path) -> Result<Option<Self>> {
            #[cfg(windows)]
            {
                match Self::open_with_share_mode(path, 0) {
                    Ok(file) => Ok(Some(Self { _file: file })),
                    Err(e) if is_lock_contention(&e) => Ok(None),
                    Err(e) => Err(anyhow::Error::from(e)).with_context(|| {
                        format!("failed to try exclusive lock {}", path.display())
                    }),
                }
            }
            #[cfg(not(windows))]
            {
                let _ = path;
                Ok(Some(Self {}))
            }
        }
    }

    pub fn restore_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".restore.lock")
    }

    pub fn daemon_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".daemon.lock")
    }

    fn daemon_stop_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".daemon.stop")
    }

    fn daemon_heartbeat_path(socket_path: &Path) -> PathBuf {
        socket_path.with_extension("heartbeat")
    }

    pub fn binary_build_signature() -> String {
        let ver = env!("CARGO_PKG_VERSION");
        if let Ok(exe) = env::current_exe()
            && let Ok(meta) = fs::metadata(&exe)
        {
            let sz = meta.len();
            let mt = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            return format!("{ver}:{sz}:{mt}");
        }
        ver.to_string()
    }

    pub fn binary_build_signature_for_config(config: &ChronicleConfig) -> String {
        let kfp = crate::integrity::key_fingerprint(config.integrity_key.as_deref());
        let effective = config.embedder_from_disk_file_or_self();
        let emb_hash = crate::config::embedder_runtime_config_hash(&effective);
        format!("{}:{kfp}:{emb_hash}", binary_build_signature())
    }

    /// Run the native Windows background daemon service: single-instance `[watcher]`, `[sleep]`, and
    /// `[updates]` maintenance loops over SQLite WAL (`busy_timeout = 15s`), with graceful `.daemon.stop`
    /// shutdown for `kiroku restore` / `kiroku init`.
    pub fn run_daemon(config: ChronicleConfig) -> Result<()> {
        DAEMON_SHUTDOWN.store(false, Ordering::SeqCst);

        let sock = config.socket_path.clone();
        if let Some(parent) = sock.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir_all(&config.data_dir)?;

        // Lock ordering invariant: .restore.lock (SH) BEFORE .daemon.lock (EX|NB).
        let restore_sh = FileLock::acquire_shared(&restore_lock_path(&config.data_dir))?;
        let Some(_daemon_lock) =
            FileLock::try_acquire_exclusive(&daemon_lock_path(&config.data_dir))?
        else {
            return Ok(());
        };

        let stop_path = daemon_stop_path(&config.data_dir);
        let _ = fs::remove_file(&stop_path);

        let pid_path = sock.with_extension("pid");
        let hb_path = daemon_heartbeat_path(&sock);
        let cfg_for_bg = config.clone();
        let store = Arc::new(ChronicleStore::open_for_daemon(config)?);

        let pid_str = std::process::id().to_string();
        let _ = fs::write(&pid_path, &pid_str);
        let _ = fs::write(&hb_path, &pid_str);
        super::write_daemon_embedder_sig(&store.config);

        // Release restore_sh now that DB is open; keep _daemon_lock held until exit!
        drop(restore_sh);

        // Background maintenance loops ([watcher], [updates], [sleep]) shared identically with Unix
        let bg_handles = super::spawn_background_workers(
            Arc::clone(&store),
            cfg_for_bg.clone(),
            &DAEMON_SHUTDOWN,
        );

        // On Windows (where Unix sockets are unavailable), ALWAYS bind a dedicated loopback-only
        // local IPC HTTP listener (`127.0.0.1:0`, published in `<data_dir>/.ipc_addr`) independent
        // of `[http]` so Kiroku Chronicle Desktop & `run_mcp_stdio` ALWAYS have a working loopback
        // channel even when `[http]` is disabled or bound to a Tailscale interface!
        let http_shutdown = Arc::new(AtomicBool::new(false));
        let tok = crate::http_mcp::load_or_create_http_token(&cfg_for_bg)?;
        let ipc_addr_path = cfg_for_bg.data_dir.join(".ipc_addr");
        let (ipc_bound, ipc_handle) = crate::http_mcp::start_http_mcp_server(
            Arc::clone(&store),
            "127.0.0.1:0",
            tok.clone(),
            Vec::new(),
            Arc::clone(&http_shutdown),
        )?;
        let _ = fs::write(&ipc_addr_path, ipc_bound.to_string());

        let http_addr_path = cfg_for_bg.data_dir.join(".http_addr");
        let http_handle = if cfg_for_bg.http.enabled {
            let (bound, h) = crate::http_mcp::start_http_mcp_server(
                Arc::clone(&store),
                &cfg_for_bg.http.bind,
                tok,
                cfg_for_bg.http.allowed_origins.clone(),
                Arc::clone(&http_shutdown),
            )?;
            let _ = fs::write(&http_addr_path, bound.to_string());
            Some(h)
        } else {
            let _ = fs::remove_file(&http_addr_path);
            None
        };

        let mut last_hb = Instant::now();
        while !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
            if !store.is_healthy() || stop_path.exists() {
                DAEMON_SHUTDOWN.store(true, Ordering::SeqCst);
                break;
            }
            if last_hb.elapsed() >= Duration::from_secs(2) {
                let _ = fs::write(&hb_path, &pid_str);
                last_hb = Instant::now();
            }
            thread::sleep(Duration::from_millis(200));
        }

        http_shutdown.store(true, Ordering::SeqCst);
        let _ = fs::remove_file(&ipc_addr_path);
        let _ = fs::remove_file(&http_addr_path);
        let _ = ipc_handle.join();
        if let Some(h) = http_handle {
            let _ = h.join();
        }
        let _ = store.wait_async_embeds_idle(Duration::from_secs(2));
        let _ = super::drain_background_workers(bg_handles, &store, Duration::from_secs(2));
        let _ = fs::remove_file(&pid_path);
        super::remove_daemon_embedder_sig(&cfg_for_bg.data_dir);
        let _ = fs::remove_file(&hb_path);
        let _ = fs::remove_file(&stop_path);
        drop(store);
        Ok(())
    }

    /// Gracefully stop a running Windows background daemon by writing `.daemon.stop` and waiting until
    /// it releases `.daemon.lock` (guaranteeing its SQLite handle is closed before `restore` swaps files).
    pub fn stop_daemon_if_running(socket_path: &Path, data_dir: &Path) -> Result<bool> {
        let dlock = daemon_lock_path(data_dir);
        let stop_path = daemon_stop_path(data_dir);
        let pid_path = socket_path.with_extension("pid");
        let hb_path = daemon_heartbeat_path(socket_path);

        let lock_held = dlock.exists()
            && FileLock::try_acquire_exclusive(&dlock)
                .ok()
                .flatten()
                .is_none();
        if !lock_held && !check_daemon_alive(socket_path) {
            let _ = fs::remove_file(&stop_path);
            return Ok(false);
        }

        let _ = fs::write(&stop_path, "stop");
        for _ in 0..160 {
            let lock_free = FileLock::try_acquire_exclusive(&dlock)
                .ok()
                .flatten()
                .is_some();
            if lock_free && !hb_path.exists() {
                let _ = fs::remove_file(&stop_path);
                let _ = fs::remove_file(&pid_path);
                super::remove_daemon_embedder_sig(data_dir);
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(25));
        }

        let _ = fs::remove_file(&stop_path);
        if FileLock::try_acquire_exclusive(&dlock)
            .ok()
            .flatten()
            .is_none()
        {
            anyhow::bail!(
                "Failed to stop running kiroku daemon holding {}; stop it manually before proceeding",
                dlock.display()
            );
        }
        let _ = fs::remove_file(&pid_path);
        super::remove_daemon_embedder_sig(data_dir);
        let _ = fs::remove_file(&hb_path);
        Ok(true)
    }

    fn maybe_spawn_background_daemon(config: &ChronicleConfig) -> Result<()> {
        if check_daemon_alive(&config.socket_path) {
            return Ok(());
        }
        let exe = env::current_exe().context("current_exe")?;
        let mut cmd = Command::new(exe);
        cmd.arg("--data-dir")
            .arg(&config.data_dir)
            .arg("daemon")
            .env("KIROKU_TZ", &config.timezone_name)
            .env("KIROKU_SOCKET", &config.socket_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        super::configure_spawned_daemon_embedder_env(&mut cmd, config);
        crate::setup::sanitize_child_tmpdir(
            &mut cmd,
            Some(&config.sleep.resolve_sandbox_root(&config.data_dir)),
        );
        if config.http.enabled {
            cmd.env("KIROKU_HTTP_ENABLED", "1")
                .env("KIROKU_HTTP_BIND", &config.http.bind);
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            const DETACHED_PROCESS: u32 = 0x0000_0008;
            cmd.creation_flags(CREATE_NO_WINDOW | DETACHED_PROCESS);
        }

        let _child = cmd.spawn().context("failed to spawn kiroku daemon")?;
        Ok(())
    }

    fn current_thread_id() -> Option<String> {
        for key in ["T3_THREAD_ID", "OPENCODE_SESSION_ID", "CLAUDE_SESSION_ID"] {
            if let Ok(v) = env::var(key)
                && !v.trim().is_empty()
            {
                return Some(v);
            }
        }
        None
    }

    pub fn run_mcp_stdio(config: ChronicleConfig, standalone: bool) -> Result<()> {
        let force_standalone = standalone
            || crate::config::env_kiroku("NO_DAEMON")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);

        // Ensure `.http_token` exists atomically BEFORE spawning the detached background daemon so
        // cold-start daemon + client never race on token creation on Windows.
        let http_token_opt = if !force_standalone {
            crate::http_mcp::load_or_create_http_token(&config).ok()
        } else {
            None
        };

        // Quietly auto-spawn the detached single-instance Windows daemon so all open harness tabs
        // share ONE ONNX session + ONE SQLite WAL connection over loopback `.ipc_addr`.
        if !force_standalone {
            let _ = maybe_spawn_background_daemon(&config);
        }

        // Proxy MCP calls over mutually HMAC-authenticated loopback Streamable HTTP (`.ipc_addr`,
        // `.http_addr`, or loopback `[http].bind`) so all open harness tabs share ONE ONNX session
        // + ONE vector slab even when `[http]` is disabled or bound to a Tailscale address.
        if let Some(tok) = http_token_opt {
            let ipc_addr_path = config.data_dir.join(".ipc_addr");
            let http_addr_path = config.data_dir.join(".http_addr");
            let resolve_loopback_candidates = || -> Vec<String> {
                let mut out = Vec::new();
                for marker in [&ipc_addr_path, &http_addr_path] {
                    if let Ok(raw) = fs::read_to_string(marker) {
                        let trimmed = raw.trim();
                        if !trimmed.is_empty() {
                            let url = crate::http_mcp::normalize_mcp_url(trimmed);
                            if crate::http_mcp::is_loopback_http_url(&url)
                                && !out.iter().any(|existing: &String| existing == trimmed)
                            {
                                out.push(trimmed.to_string());
                            }
                        }
                    }
                }
                if config.http.enabled {
                    let b = config.http.bind.trim();
                    let url = crate::http_mcp::normalize_mcp_url(b);
                    if crate::http_mcp::is_loopback_http_url(&url)
                        && !out.iter().any(|existing: &String| existing == b)
                    {
                        out.push(b.to_string());
                    }
                }
                out
            };
            for _ in 0..80 {
                for cand in resolve_loopback_candidates() {
                    if crate::http_mcp::check_http_health_authenticated(&cand, &tok) {
                        return crate::http_mcp::run_mcp_http_bridge(&config, &cand, &tok);
                    }
                }
                thread::sleep(Duration::from_millis(125));
            }
        }

        let sleep_origin = crate::mcp::current_sleep_origin();
        let ctx = CallContext {
            default_agent_id: config.default_agent_id.clone(),
            thread_id: current_thread_id(),
            brief_budget: Some(config.brief_budget_bytes),
        };
        let store = ChronicleStore::open(config)?;
        let stdin = std::io::stdin();
        let stdout = std::io::stdout();
        let mut out_lock = stdout.lock();
        for line in stdin.lock().lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let req: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            if let Some(resp) = crate::mcp::handle_jsonrpc_message_with_options(
                &store,
                &req,
                &ctx,
                None,
                sleep_origin.as_deref(),
            ) {
                let s = serde_json::to_string(&resp)?;
                writeln!(out_lock, "{s}")?;
                out_lock.flush()?;
            }
        }
        Ok(())
    }

    pub fn check_daemon_alive(socket_path: &Path) -> bool {
        let hb = daemon_heartbeat_path(socket_path);
        fs::metadata(&hb)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|mt| SystemTime::now().duration_since(mt).ok())
            .map(|age| age < Duration::from_secs(12))
            .unwrap_or(false)
    }
}

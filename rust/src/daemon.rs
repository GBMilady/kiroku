//! Shared local Unix-domain-socket daemon (`daemon`) & auto-spawning stdio MCP shim (`mcp`).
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
//! - `run_mcp_stdio` runs cleanly in direct in-process SQLite WAL mode (for the shared multi-tab daemon on Windows, use WSL2 or Docker).

pub use platform::*;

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

    use anyhow::{Context, Result};
    use serde::{Deserialize, Serialize};
    use serde_json::{Value, json};

    use crate::config::ChronicleConfig;
    use crate::mcp::{CallContext, handle_jsonrpc_message};
    use crate::storage::ChronicleStore;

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

    pub fn restore_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".restore.lock")
    }

    pub fn daemon_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".daemon.lock")
    }

    fn db_file_inode(path: &Path) -> Option<(u64, u64)> {
        fs::metadata(path).ok().map(|m| (m.dev(), m.ino()))
    }

    /// Unique signature for the current binary (`version:size:mtime_secs`), so replacing
    /// `bin/kiroku` automatically rotates any stale running daemon on next connect.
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

    #[derive(Debug, Serialize, Deserialize)]
    struct DaemonEnvelope {
        default_agent_id: String,
        thread_id: Option<String>,
        request: Value,
        #[serde(default)]
        client_sig: Option<String>,
        #[serde(default)]
        brief_budget: Option<usize>,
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

        // We exclusively own this data_dir's daemon slot; any leftover socket file is guaranteed stale.
        if sock.exists() {
            let _ = fs::remove_file(&sock);
        }

        let db_path = config.db_path();
        let watcher_cfg = config.watcher.clone();
        let cfg_for_watch = config.clone();
        let store = Arc::new(ChronicleStore::open(config)?);
        let initial_inode = db_file_inode(&db_path);

        let listener = UnixListener::bind(&sock)
            .with_context(|| format!("failed to bind Unix socket {}", sock.display()))?;
        // Strictly user-only permissions (0600)
        let _ = fs::set_permissions(&sock, fs::Permissions::from_mode(0o600));
        listener.set_nonblocking(true)?;

        let pid_path = sock.with_extension("pid");
        let _ = fs::write(&pid_path, std::process::id().to_string());

        // Release restore_sh now that DB is open & socket is bound; keep _daemon_lock held until exit!
        drop(restore_sh);

        // Optional opt-in background incremental transcript watcher
        let cfg_for_updates = cfg_for_watch.clone();
        if watcher_cfg.enabled {
            let st_watch = Arc::clone(&store);
            let interval = watcher_cfg.interval_secs.max(10);
            let embed_new = watcher_cfg.embed_new_turns;
            thread::spawn(move || {
                let mut elapsed = 0u64;
                while !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_secs(1));
                    elapsed += 1;
                    if elapsed < interval {
                        continue;
                    }
                    elapsed = 0;
                    if DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                        break;
                    }
                    // Only scan recent active turns (since yesterday UTC) so watch ticks stay fast & low-I/O
                    let lookback = (chrono::Utc::now() - chrono::Duration::days(1))
                        .format("%Y-%m-%d")
                        .to_string();
                    let known_cids = st_watch
                        .existing_native_conversation_ids()
                        .unwrap_or_default();
                    let res = crate::extractor::extract_all_harnesses_with_known(
                        &cfg_for_watch,
                        false,
                        Some(&lookback),
                        None,
                        Some(&known_cids),
                    );
                    if !res.turns.is_empty() && !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                        let _ = st_watch.index_raw_turns(&res.turns, embed_new);
                    }
                }
            });
        }

        // Passive cached GitHub release check (off hot path; runs once shortly after startup, then per TTL)
        let cfg_for_sleep = cfg_for_updates.clone();
        if cfg_for_updates.updates.check_enabled {
            let interval_secs = cfg_for_updates.updates.check_interval_hours.max(1) * 3600;
            thread::spawn(move || {
                let mut waited = 0u64;
                while waited < 10 && !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_secs(1));
                    waited += 1;
                }
                while !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                    let _ = crate::setup::check_for_updates(&cfg_for_updates, false);
                    let mut elapsed = 0u64;
                    while elapsed < interval_secs && !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_secs(5));
                        elapsed += 5;
                    }
                }
            });
        }

        // Native in-daemon autonomous first-person sleep consolidation (zero shell scripts / zero OS cron glue!)
        if cfg_for_sleep.sleep.enabled && !cfg_for_sleep.sleep.agents.is_empty() {
            let st_sleep = Arc::clone(&store);
            thread::spawn(move || {
                let interval_secs = cfg_for_sleep.sleep.interval_hours.max(1) * 3600;
                // Short startup grace period so interactive boot/watcher settle first
                let mut waited = 0u64;
                while waited < 30 && !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                    thread::sleep(Duration::from_secs(1));
                    waited += 1;
                }
                while !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                    if crate::setup::sleep_interval_elapsed(&cfg_for_sleep) {
                        let _ = crate::setup::run_sleep_consolidation(
                            &cfg_for_sleep,
                            Some(&st_sleep),
                            None,
                            false,
                        );
                    }
                    let mut elapsed = 0u64;
                    let check_step = interval_secs.min(300);
                    while elapsed < check_step && !DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_secs(5));
                        elapsed += 5;
                    }
                }
            });
        }

        let my_sig = Arc::new(binary_build_signature());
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
                    let _ = stream.set_nonblocking(false);
                    // 200ms read timeout lets idle client threads wake and exit cleanly in <250ms on shutdown!
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
                    let st = Arc::clone(&store);
                    let sig = Arc::clone(&my_sig);
                    let active = Arc::clone(&active_clients);
                    let dbp = Arc::clone(&db_path_arc);
                    active.fetch_add(1, Ordering::SeqCst);
                    thread::spawn(move || {
                        let _ = handle_daemon_client(st, stream, &sig, &dbp, initial_inode);
                        active.fetch_sub(1, Ordering::SeqCst);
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

        // Stop accepting new connections immediately
        drop(listener);
        let _ = fs::remove_file(&sock);

        // Drain in-flight client handlers (up to 3s) before closing SQLite & releasing .daemon.lock
        let drain_deadline = Instant::now() + Duration::from_secs(3);
        while active_clients.load(Ordering::SeqCst) > 0 && Instant::now() < drain_deadline {
            thread::sleep(Duration::from_millis(10));
        }

        let _ = fs::remove_file(&pid_path);
        drop(store);

        // If chronicle.db was manually swapped underneath us (inode changed), SQLite deliberately
        // skips checkpointing the unlinked inode and leaves the OLD DB's -wal/-shm next to the new file.
        // While still holding _daemon_lock (and after closing our DB handle), remove those stale sidecars
        // so the swapped-in DB opens cleanly without replaying mismatched WAL frames!
        if initial_inode.is_some() && db_file_inode(&db_path_arc) != initial_inode {
            for suffix in ["-wal", "-shm"] {
                let sidecar = PathBuf::from(format!("{}{suffix}", db_path_arc.to_string_lossy()));
                let _ = fs::remove_file(sidecar);
            }
        }
        // _daemon_lock drops here, signaling to restore / new daemons that this process is 100% finished
        Ok(())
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
        let mut line = String::new();
        loop {
            if DAEMON_SHUTDOWN.load(Ordering::SeqCst) {
                break;
            }
            match reader.read_line(&mut line) {
                Ok(0) => {
                    if line.trim().is_empty() {
                        break; // Clean EOF
                    }
                }
                Ok(_) => {
                    if !line.ends_with('\n') {
                        // Partial line before EOF — continue until newline or real EOF
                        continue;
                    }
                }
                Err(e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    // Periodic 200ms wakeup so idle client handlers exit immediately on shutdown/inode-swap
                    // without discarding any partially buffered JSON bytes in `line`!
                    continue;
                }
                Err(_) => break,
            }
            let payload = std::mem::take(&mut line);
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

            let ctx = CallContext {
                default_agent_id: env_msg.default_agent_id,
                thread_id: env_msg.thread_id,
                brief_budget: env_msg.brief_budget,
            };
            let resp = match catch_unwind(AssertUnwindSafe(|| {
                handle_jsonrpc_message(&store, &env_msg.request, &ctx)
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
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
        let env_msg = DaemonEnvelope {
            default_agent_id: "default".to_string(),
            thread_id: None,
            request: json!({"jsonrpc": "2.0", "id": 0, "method": "daemon/version"}),
            client_sig: Some(binary_build_signature()),
            brief_budget: None,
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

    /// Gracefully stop a running daemon bound to `socket_path` and wait until its `.daemon.lock`
    /// is completely released (confirming all in-flight client writes drained and DB FD closed).
    /// Returns `Ok(true)` if a live daemon was detected and stopped, `Ok(false)` if none was running.
    pub fn stop_daemon_if_running(socket_path: &Path, data_dir: &Path) -> Result<bool> {
        let pid_path = socket_path.with_extension("pid");
        let dlock = daemon_lock_path(data_dir);
        let mut was_running = false;

        if let Ok(mut stream) = UnixStream::connect(socket_path) {
            was_running = true;
            let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
            let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
            let env_msg = DaemonEnvelope {
                default_agent_id: "default".to_string(),
                thread_id: None,
                request: json!({"jsonrpc": "2.0", "id": 0, "method": "daemon/shutdown"}),
                client_sig: Some(binary_build_signature()),
                brief_budget: None,
            };
            if let Ok(mut wire) = serde_json::to_string(&env_msg) {
                wire.push('\n');
                let _ = stream.write_all(wire.as_bytes());
                let _ = stream.flush();
                let mut reader = BufReader::new(stream);
                let mut buf = String::new();
                let _ = reader.read_line(&mut buf);
            }
            // Wait up to 3.5s for graceful daemon exit + .daemon.lock release
            for _ in 0..175 {
                let sock_gone = !socket_path.exists() || UnixStream::connect(socket_path).is_err();
                let lock_free = FileLock::try_acquire_exclusive(&dlock)
                    .ok()
                    .flatten()
                    .is_some();
                if sock_gone && lock_free {
                    return Ok(true);
                }
                thread::sleep(Duration::from_millis(20));
            }
        } else if FileLock::try_acquire_exclusive(&dlock)
            .ok()
            .flatten()
            .is_none()
        {
            // Daemon holds .daemon.lock even though socket isn't accepting yet (mid-startup)
            was_running = true;
        }

        // Fallback: SIGTERM PID from pidfile if still running
        if (socket_path.exists() && UnixStream::connect(socket_path).is_ok())
            || FileLock::try_acquire_exclusive(&dlock)
                .ok()
                .flatten()
                .is_none()
        {
            was_running = true;
            if let Ok(pid_str) = fs::read_to_string(&pid_path)
                && let Ok(pid) = pid_str.trim().parse::<libc::pid_t>()
                && pid > 1
            {
                unsafe {
                    libc::kill(pid, libc::SIGTERM);
                }
                for _ in 0..150 {
                    let sock_gone = UnixStream::connect(socket_path).is_err();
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
            let _ = fs::remove_file(socket_path);
            let _ = fs::remove_file(&pid_path);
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
        let my_sig = binary_build_signature();

        if let Ok(mut s) = UnixStream::connect(sock) {
            // Verify daemon binary signature + health; auto-rotate if daemon is from an older build or unhealthy!
            match query_daemon_version(&mut s) {
                Some((ref sig, true)) if sig == &my_sig => {
                    let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
                    let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
                    return Ok(s);
                }
                _ => {
                    drop(s);
                    let _ = stop_daemon_if_running(sock, &config.data_dir);
                }
            }
        }

        // Spawn detached daemon process pointing at the exact same data_dir + embedder backend
        let exe = env::current_exe().context("current_exe")?;
        let mut cmd = Command::new(exe);
        cmd.arg("--data-dir")
            .arg(&config.data_dir)
            .arg("daemon")
            .env("KIROKU_EMBEDDER", &config.embedding_backend)
            .env("KIROKU_EMBED_MODEL", &config.embedding_model)
            .env("KIROKU_TZ", &config.timezone_name)
            .env("KIROKU_SOCKET", sock)
            .env("NEON_CHRONICLE_EMBEDDER", &config.embedding_backend)
            .env("NEON_CHRONICLE_EMBED_MODEL", &config.embedding_model)
            .env("NEON_CHRONICLE_TZ", &config.timezone_name)
            .env("NEON_CHRONICLE_SOCKET", sock)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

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

        // Wait up to 3 seconds (in 10 ms increments) for socket readiness
        for _ in 0..300 {
            if let Ok(s) = UnixStream::connect(sock) {
                let _ = s.set_read_timeout(Some(Duration::from_secs(30)));
                let _ = s.set_write_timeout(Some(Duration::from_secs(10)));
                return Ok(s);
            }
            thread::sleep(Duration::from_millis(10));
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
                if let Some(resp) = handle_jsonrpc_message(&store, &req, &ctx) {
                    let s = serde_json::to_string(&resp)?;
                    writeln!(out_lock, "{s}")?;
                    out_lock.flush()?;
                }
            }
            return Ok(());
        }

        // Shared daemon path with pre-flight liveness check & safe idempotent-only retry
        let my_sig = binary_build_signature();
        let mut stream = connect_or_spawn_daemon(&config)?;
        let mut reader = BufReader::new(stream.try_clone()?);

        for line in stdin.lock().lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            let req: Value = match serde_json::from_str(&line) {
                Ok(v) => v,
                Err(_) => continue,
            };
            let req_id = req.get("id").cloned();
            let idempotent = is_idempotent_mcp_request(&req);

            // Pre-flight check: if daemon already exited (e.g. restore or binary upgrade),
            // reconnect cleanly BEFORE writing anything so writes never hit a dead pipe.
            if is_stream_peer_closed(&stream) {
                stream = connect_or_spawn_daemon(&config)?;
                reader = BufReader::new(stream.try_clone()?);
            }

            let env_msg = DaemonEnvelope {
                default_agent_id: ctx.default_agent_id.clone(),
                thread_id: ctx.thread_id.clone(),
                request: req,
                client_sig: Some(my_sig.clone()),
                brief_budget: ctx.brief_budget,
            };
            let mut wire = serde_json::to_string(&env_msg)?;
            wire.push('\n');

            let mut reply_line = String::new();
            let write_ok = stream.write_all(wire.as_bytes()).is_ok() && stream.flush().is_ok();
            let read_ok = if write_ok {
                reader
                    .read_line(&mut reply_line)
                    .map(|n| n > 0)
                    .unwrap_or(false)
            } else {
                false
            };

            if !write_ok || !read_ok {
                // Safe to reconnect & resend ONLY if write failed before delivery OR the request is idempotent.
                if !write_ok || idempotent {
                    stream = connect_or_spawn_daemon(&config)?;
                    reader = BufReader::new(stream.try_clone()?);
                    reply_line.clear();
                    stream.write_all(wire.as_bytes())?;
                    stream.flush()?;
                    let n = reader.read_line(&mut reply_line)?;
                    if n == 0 {
                        break;
                    }
                } else {
                    // Mutating call disconnected mid-flight: do NOT blindly replay and risk duplicate commit!
                    if let Some(id) = req_id {
                        let err_resp = json!({
                            "jsonrpc": "2.0",
                            "id": id,
                            "error": {
                                "code": -32000,
                                "message": "Daemon connection closed mid-write; not retried to avoid duplicate mutation"
                            }
                        });
                        writeln!(out_lock, "{}", serde_json::to_string(&err_resp)?)?;
                        out_lock.flush()?;
                    }
                    // Re-establish clean connection for subsequent calls
                    if let Ok(s) = connect_or_spawn_daemon(&config) {
                        reader = BufReader::new(s.try_clone()?);
                        stream = s;
                    }
                    continue;
                }
            }

            if let Ok(reply) = serde_json::from_str::<DaemonReply>(&reply_line)
                && let Some(resp) = reply.response
            {
                let s = serde_json::to_string(&resp)?;
                writeln!(out_lock, "{s}")?;
                out_lock.flush()?;
            }
        }
        Ok(())
    }

    pub fn check_daemon_alive(socket_path: &Path) -> bool {
        socket_path.exists() && UnixStream::connect(socket_path).is_ok()
    }
} // mod platform (unix)

#[cfg(not(unix))]
mod platform {
    use std::env;
    use std::io::{BufRead, Write};
    use std::path::{Path, PathBuf};

    use anyhow::{Result, anyhow};
    use serde_json::Value;

    use crate::config::ChronicleConfig;
    use crate::mcp::{CallContext, handle_jsonrpc_message};
    use crate::storage::ChronicleStore;

    /// Non-Unix lock stub (native Windows runs in direct SQLite WAL mode with busy_timeout).
    pub struct FileLock;

    impl FileLock {
        pub fn acquire_shared(_path: &Path) -> Result<Self> {
            Ok(Self)
        }
        pub fn acquire_exclusive(_path: &Path) -> Result<Self> {
            Ok(Self)
        }
        pub fn lock_shared(_path: &Path) -> Result<Self> {
            Ok(Self)
        }
        pub fn lock_exclusive(_path: &Path) -> Result<Self> {
            Ok(Self)
        }
        pub fn try_lock_exclusive(_path: &Path) -> Result<Option<Self>> {
            Ok(Some(Self))
        }
    }

    pub fn restore_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".restore.lock")
    }

    pub fn daemon_lock_path(data_dir: &Path) -> PathBuf {
        data_dir.join(".daemon.lock")
    }

    pub fn binary_build_signature() -> String {
        env!("CARGO_PKG_VERSION").to_string()
    }

    pub fn run_daemon(_config: ChronicleConfig) -> Result<()> {
        Err(anyhow!(
            "Shared Unix-socket daemon mode is only available on Unix (macOS / Linux / WSL2). \
             On native Windows, `kiroku mcp` runs directly in standalone SQLite WAL mode."
        ))
    }

    pub fn stop_daemon_if_running(_socket_path: &Path, _data_dir: &Path) -> Result<bool> {
        Ok(false)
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

    pub fn run_mcp_stdio(config: ChronicleConfig, _standalone: bool) -> Result<()> {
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
            if let Some(resp) = handle_jsonrpc_message(&store, &req, &ctx) {
                let s = serde_json::to_string(&resp)?;
                writeln!(out_lock, "{s}")?;
                out_lock.flush()?;
            }
        }
        Ok(())
    }

    pub fn check_daemon_alive(_socket_path: &Path) -> bool {
        false
    }
}

//! Zero-dependency **MCP Streamable HTTP (`2025-03-26`)** transport server & stdio-to-HTTP bridge.
//!
//! Enables two workflows without sacrificing Kiroku's local-first security model:
//! 1. **Remote / multi-machine sharing** (Tailscale, WireGuard, SSH tunnel, Docker) over standard
//!    Streamable HTTP (`POST`/`GET`/`DELETE /mcp`) with mandatory Bearer auth.
//! 2. **Windows shared-daemon mode** — one background `kiroku daemon` holds one `ChronicleStore`,
//!    one ONNX Runtime session, and one SIMD vector cache across all open harness tabs.
//!
//! Security invariants:
//! - Mandatory constant-time `Authorization: Bearer <token>` on every `/mcp` request (never unauthenticated).
//! - Strict `Origin` rejection (`403 Forbidden`) unless explicitly allowlisted in `[http] allowed_origins`
//!   (blocks localhost browser CSRF).
//! - Strict loopback `Host` header validation (`127.0.0.1` / `[::1]` / `localhost`) when bound to loopback
//!   (blocks DNS rebinding).
//! - Bounded header size (`16 KiB`), body size (`4 MiB`), read/write timeouts, and concurrent connection cap (`64`).

use std::collections::{HashMap, VecDeque};
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::config::ChronicleConfig;
use crate::mcp::CallContext;
use crate::storage::ChronicleStore;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_CHUNK_LINE_BYTES: usize = 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_JSONRPC_BATCH: usize = 64;
const MAX_HTTP_CLIENTS: usize = 64;
const MAX_SESSIONS: usize = 4096;
const MAX_REPLAY_NONCES: usize = 8192;
const HMAC_MAX_SKEW_SECS: i64 = 300;
const MAX_HEADERS_WALL_SECS: u64 = 10;
const MAX_BODY_WALL_SECS: u64 = 30;
const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
const HMAC_REQ_DOMAIN: &str = "kiroku-req-v1";
const HMAC_RESP_DOMAIN: &str = "kiroku-resp-v1";
const RESPONSE_AUTH_HEADER: &str = "X-Kiroku-Response-Auth";

/// Constant-time byte comparison to prevent timing side-channels on Bearer token validation.
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Generate a fresh 256-bit (64 hex chars) cryptographic Bearer token backed by OS CSPRNG.
pub fn generate_bearer_token() -> String {
    let mut h = Sha256::new();
    h.update(Uuid::new_v4().as_bytes());
    h.update(Uuid::new_v4().as_bytes());
    h.update(Uuid::new_v4().as_bytes());
    let mut raw = [0u8; 32];
    raw.copy_from_slice(&h.finalize());
    // Mix a 4th independent CSPRNG UUID across both halves
    let extra = Uuid::new_v4();
    for (i, b) in extra.as_bytes().iter().enumerate() {
        raw[i] ^= b;
        raw[i + 16] ^= b.rotate_left(3);
    }
    hex::encode(raw)
}

fn write_token_file_atomic(path: &Path, token: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp-{}", Uuid::new_v4()));
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            writeln!(f, "{token}")?;
            f.sync_all()?;
        }
        #[cfg(not(unix))]
        {
            let mut f = fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&tmp)?;
            writeln!(f, "{token}")?;
            f.sync_all()?;
        }
    }
    fs::rename(&tmp, path).with_context(|| format!("failed to install {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Read an existing Bearer token (from `KIROKU_HTTP_TOKEN` env or token file) without creating one.
pub fn read_existing_http_token(config: &ChronicleConfig) -> Option<String> {
    if let Some(ref t) = config.http_token {
        let trimmed = t.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }
    let p = config.http_token_path();
    fs::read_to_string(&p)
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Load the configured Bearer token, or atomically generate & persist a `0600` token at
/// `config.http_token_path()` (`<data_dir>/.http_token`) on first HTTP start.
/// Uses `create_new(true)` so concurrent daemon + client startups (especially on Windows)
/// always converge on the exact same token without overwriting a winner's file.
pub fn load_or_create_http_token(config: &ChronicleConfig) -> Result<String> {
    if let Some(existing) = read_existing_http_token(config) {
        if existing.len() < 16 {
            anyhow::bail!(
                "HTTP Bearer token is too short ({} chars; minimum 16). Rotate via `kiroku http-token --rotate` or set a stronger KIROKU_HTTP_TOKEN.",
                existing.len()
            );
        }
        return Ok(existing);
    }
    let token = generate_bearer_token();
    let p = config.http_token_path();
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent)?;
    }
    let create_res = {
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&p)
        }
        #[cfg(not(unix))]
        {
            fs::OpenOptions::new().write(true).create_new(true).open(&p)
        }
    };
    match create_res {
        Ok(mut f) => {
            writeln!(f, "{token}")?;
            f.sync_all()?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&p, fs::Permissions::from_mode(0o600));
            }
            Ok(token)
        }
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            for attempt in 0..50 {
                if let Some(existing) = read_existing_http_token(config) {
                    if existing.len() < 16 {
                        anyhow::bail!(
                            "HTTP Bearer token is too short ({} chars; minimum 16). Rotate via `kiroku http-token --rotate` or set a stronger KIROKU_HTTP_TOKEN.",
                            existing.len()
                        );
                    }
                    return Ok(existing);
                }
                if attempt < 49 {
                    thread::sleep(Duration::from_millis(10));
                }
            }
            anyhow::bail!(
                "HTTP token file {} already existed during concurrent startup but remained empty",
                p.display()
            )
        }
        Err(e) => Err(e).with_context(|| format!("failed to create {}", p.display())),
    }
}

/// Rotate the persisted HTTP Bearer token file atomically (`0600`) and return the new token.
pub fn rotate_http_token(config: &ChronicleConfig) -> Result<String> {
    let token = generate_bearer_token();
    let p = config.http_token_path();
    write_token_file_atomic(&p, &token)?;
    Ok(token)
}

/// Normalize a bind string (e.g. `"127.0.0.1:47717"`) or URL into a canonical `http(s)://.../mcp` URL.
pub fn normalize_mcp_url(bind_or_url: &str) -> String {
    let s = bind_or_url.trim().trim_end_matches('/');
    let lower = s.to_ascii_lowercase();
    let base = if lower.starts_with("http://") {
        format!("http://{}", &s[7..])
    } else if lower.starts_with("https://") {
        format!("https://{}", &s[8..])
    } else {
        format!("http://{s}")
    };
    if base.ends_with("/mcp") {
        base
    } else {
        format!("{base}/mcp")
    }
}

/// Normalize a bind string or URL into its `/health` URL.
pub fn normalize_health_url(bind_or_url: &str) -> String {
    let mcp = normalize_mcp_url(bind_or_url);
    if let Some(prefix) = mcp.strip_suffix("/mcp") {
        format!("{prefix}/health")
    } else {
        format!("{mcp}/health")
    }
}

fn sha256_bytes_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn request_target_from_url(url: &str) -> String {
    let s = url.trim();
    let lower = s.to_ascii_lowercase();
    let after_scheme = if lower.starts_with("http://") {
        &s[7..]
    } else if lower.starts_with("https://") {
        &s[8..]
    } else {
        s
    };
    let no_frag = after_scheme.split('#').next().unwrap_or(after_scheme);
    match no_frag.find('/') {
        Some(idx) => no_frag[idx..].to_string(),
        None => "/".to_string(),
    }
}

/// Case-insensitive pure-ASCII prefix stripper safe for arbitrary UTF-8 input (never slices mid-char).
fn strip_ascii_prefix_ci<'a>(s: &'a str, ascii_prefix: &str) -> Option<&'a str> {
    let sb = s.as_bytes();
    let pb = ascii_prefix.as_bytes();
    if sb.len() >= pb.len() && sb[..pb.len()].eq_ignore_ascii_case(pb) {
        s.get(pb.len()..)
    } else {
        None
    }
}

fn compute_request_mac(
    token: &str,
    ts: i64,
    nonce: &str,
    method: &str,
    target: &str,
    agent_id_hdr: &str,
    body: &[u8],
) -> String {
    let body_sha = sha256_bytes_hex(body);
    let msg =
        format!("{HMAC_REQ_DOMAIN}\n{ts}\n{nonce}\n{method}\n{target}\n{agent_id_hdr}\n{body_sha}");
    crate::integrity::hmac_sha256_hex(token.trim().as_bytes(), msg.as_bytes())
}

fn compute_response_mac(token: &str, req_nonce: &str, status: u16, body: &[u8]) -> String {
    let body_sha = sha256_bytes_hex(body);
    let msg = format!("{HMAC_RESP_DOMAIN}\n{req_nonce}\n{status}\n{body_sha}");
    crate::integrity::hmac_sha256_hex(token.trim().as_bytes(), msg.as_bytes())
}

/// Build a zero-token-on-wire `Authorization: KirokuHMAC-SHA256 ...` header and its request nonce.
/// The persistent Bearer token never crosses the network; the server also MACs the response
/// using the same nonce so a rogue port-squatter or mid-session daemon restart is caught on every call.
pub fn build_hmac_auth_header(
    token: &str,
    method: &str,
    target: &str,
    agent_id_hdr: &str,
    body: &[u8],
) -> (String, String) {
    let ts = chrono::Utc::now().timestamp();
    let nonce = Uuid::new_v4().simple().to_string();
    let sig = compute_request_mac(token, ts, &nonce, method, target, agent_id_hdr, body);
    (
        format!("KirokuHMAC-SHA256 ts={ts},nonce={nonce},sig={sig}"),
        nonce,
    )
}

fn verify_hmac_auth_header(
    auth_header: &str,
    token: &str,
    method: &str,
    target: &str,
    agent_id_hdr: &str,
    body: &[u8],
    replay_cache: &Mutex<HashMap<String, i64>>,
) -> Option<String> {
    let trimmed = auth_header.trim();
    let rest = strip_ascii_prefix_ci(trimmed, "kirokuhmac-sha256 ")?.trim();
    if rest.is_empty() {
        return None;
    }
    let mut ts: Option<i64> = None;
    let mut nonce: Option<&str> = None;
    let mut sig: Option<&str> = None;
    for part in rest.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else {
            return None;
        };
        let val = v.trim();
        match k.trim() {
            "ts" => ts = val.parse::<i64>().ok(),
            "nonce" => nonce = Some(val),
            "sig" => sig = Some(val),
            _ => return None,
        }
    }
    let (ts, nonce, sig) = (ts?, nonce?, sig?);
    if !(16..=64).contains(&nonce.len()) || !nonce.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    if sig.len() != 64 || !sig.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let now = chrono::Utc::now().timestamp();
    if now.abs_diff(ts) > HMAC_MAX_SKEW_SECS as u64 {
        return None;
    }
    let expected = compute_request_mac(token, ts, nonce, method, target, agent_id_hdr, body);
    if !ct_eq(
        sig.to_ascii_lowercase().as_bytes(),
        expected.to_ascii_lowercase().as_bytes(),
    ) {
        return None;
    }
    // Constant-time MAC passed; enforce single-use nonce within the skew window.
    // Fail closed if the replay cache mutex is poisoned.
    let Ok(mut cache) = replay_cache.lock() else {
        return None;
    };
    if cache.len() >= MAX_REPLAY_NONCES {
        cache.retain(|_, &mut seen_ts| now.abs_diff(seen_ts) <= HMAC_MAX_SKEW_SECS as u64);
        if cache.len() >= MAX_REPLAY_NONCES {
            // Evict only the single oldest entry rather than wiping the entire replay window.
            if let Some(oldest_key) = cache
                .iter()
                .min_by_key(|(_, seen_ts)| **seen_ts)
                .map(|(k, _)| k.clone())
            {
                cache.remove(&oldest_key);
            }
        }
    }
    if let Some(&seen_ts) = cache.get(nonce)
        && now.abs_diff(seen_ts) <= HMAC_MAX_SKEW_SECS as u64
    {
        return None;
    }
    cache.insert(nonce.to_string(), ts);
    Some(nonce.to_string())
}

/// True iff `url_str` targets a loopback host (`localhost`, `127.0.0.0/8`, `::1`, or IPv4-mapped `::ffff:127.x.x.x`)
/// with no URL userinfo (`@`) spoofing.
pub fn is_loopback_http_url(url_str: &str) -> bool {
    let s = url_str.trim();
    let rest = s
        .strip_prefix("http://")
        .or_else(|| s.strip_prefix("https://"))
        .unwrap_or(s);
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') {
        return false;
    }
    let host = if let Some(after_l) = authority.strip_prefix('[') {
        let Some((ipv6, _)) = after_l.split_once(']') else {
            return false;
        };
        ipv6
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let h_lc = host.trim_end_matches('.').to_ascii_lowercase();
    if h_lc == "localhost" {
        return true;
    }
    if let Ok(ip) = h_lc.parse::<std::net::IpAddr>() {
        return match ip {
            std::net::IpAddr::V4(v4) => v4.is_loopback(),
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
            }
        };
    }
    false
}

/// Reject sending Bearer tokens over cleartext `http://` to non-loopback hosts unless explicitly opted in.
pub fn validate_remote_mcp_url(mcp_url: &str, allow_insecure_http: bool) -> Result<()> {
    let lower = mcp_url.trim().to_ascii_lowercase();
    if lower.starts_with("https://") {
        return Ok(());
    }
    if lower.starts_with("http://") {
        if is_loopback_http_url(mcp_url) || allow_insecure_http {
            return Ok(());
        }
        return Err(anyhow!(
            "Refusing to send Bearer token over cleartext http:// to non-loopback URL {mcp_url:?}. Use https:// (or a localhost/SSH/Tailscale HTTPS tunnel), or pass --allow-insecure-http / KIROKU_ALLOW_INSECURE_HTTP=1 to override."
        ));
    }
    Err(anyhow!(
        "Unsupported MCP URL scheme in {mcp_url:?}; expected https:// or http://"
    ))
}

/// Fast (~5 ms) unauthenticated readiness probe (`GET /health`).
/// NOTE: Never transmit Bearer credentials based solely on this probe; use
/// [`check_http_health_authenticated`] whenever authenticating a local daemon before sending tokens.
pub fn check_http_health(bind_or_url: &str) -> bool {
    let url = normalize_health_url(bind_or_url);
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_millis(400))
        .timeout_read(Duration::from_millis(800))
        .timeout_write(Duration::from_millis(400))
        .build();
    let call_res =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| agent.get(&url).call()));
    match call_res {
        Ok(Ok(resp)) if resp.status() == 200 => resp
            .into_json::<Value>()
            .ok()
            .and_then(|v| v.get("ok").and_then(Value::as_bool))
            .unwrap_or(false),
        _ => false,
    }
}

/// Mutually authenticated health probe (`GET /health`): authenticates the client via
/// `Authorization: KirokuHMAC-SHA256` (zero raw token on the wire, redirects disabled) and verifies
/// the server's `X-Kiroku-Response-Auth` MAC over `(req_nonce, status, sha256(body))` in constant time.
/// Unauthenticated callers receive no HMAC proof (eliminating offline oracle and relay attacks).
pub fn check_http_health_authenticated(bind_or_url: &str, token: &str) -> bool {
    let url = normalize_health_url(bind_or_url);
    let target = request_target_from_url(&url);
    let (auth_hdr, nonce) = build_hmac_auth_header(token, "GET", &target, "", b"");
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_millis(400))
        .timeout_read(Duration::from_millis(800))
        .timeout_write(Duration::from_millis(400))
        .build();
    // Guard against upstream ureq 2.12.1 macOS `EINVAL` panic inside `return_to_pool()` when
    // a fast-closing peer resets/closes the socket right after sending a short Content-Length body.
    let call_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        agent.get(&url).set("Authorization", &auth_hdr).call()
    }));
    match call_res {
        Ok(Ok(resp)) if resp.status() == 200 => {
            let status = resp.status();
            let Some(resp_mac) = resp
                .header(RESPONSE_AUTH_HEADER)
                .or_else(|| resp.header("x-kiroku-response-auth"))
                .map(|s| s.trim().to_string())
            else {
                return false;
            };
            let mut body_bytes = Vec::new();
            if resp
                .into_reader()
                .take(65_536)
                .read_to_end(&mut body_bytes)
                .is_err()
            {
                return false;
            }
            let expected = compute_response_mac(token, &nonce, status, &body_bytes);
            if !ct_eq(
                resp_mac.to_ascii_lowercase().as_bytes(),
                expected.to_ascii_lowercase().as_bytes(),
            ) {
                return false;
            }
            serde_json::from_slice::<Value>(&body_bytes)
                .ok()
                .and_then(|v| v.get("ok").and_then(Value::as_bool))
                .unwrap_or(false)
        }
        _ => false,
    }
}

#[derive(Clone)]
struct SessionMeta {
    default_agent_id: String,
    brief_budget: Option<usize>,
}

struct SessionTable {
    map: HashMap<String, SessionMeta>,
    order: VecDeque<String>,
}

impl SessionTable {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn insert(&mut self, id: String, meta: SessionMeta) {
        if !self.map.contains_key(&id) {
            while self.order.len() >= MAX_SESSIONS {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
            self.order.push_back(id.clone());
        }
        self.map.insert(id, meta);
    }

    fn get(&self, id: &str) -> Option<SessionMeta> {
        self.map.get(id).cloned()
    }

    fn remove(&mut self, id: &str) {
        if self.map.remove(id).is_some() {
            self.order.retain(|existing| existing != id);
        }
    }
}

struct HttpServerState {
    store: Arc<ChronicleStore>,
    daemon_sig: String,
    token: String,
    allowed_origins: Vec<String>,
    loopback_only: bool,
    sessions: Mutex<SessionTable>,
    seen_nonces: Mutex<HashMap<String, i64>>,
    active_clients: AtomicUsize,
}

/// Start the Streamable HTTP MCP server on `bind_addr` (pass `"127.0.0.1:0"` in tests for an ephemeral port).
/// Returns the actual bound `SocketAddr` and the listener `JoinHandle`, stopping cleanly when `shutdown` flips true.
pub fn start_http_mcp_server(
    store: Arc<ChronicleStore>,
    bind_addr: &str,
    token: String,
    allowed_origins: Vec<String>,
    shutdown: Arc<AtomicBool>,
) -> Result<(SocketAddr, thread::JoinHandle<()>)> {
    if token.trim().len() < 16 {
        anyhow::bail!("Refusing to start HTTP MCP server without a >=16-char Bearer token");
    }
    let listener = TcpListener::bind(bind_addr)
        .with_context(|| format!("failed to bind HTTP MCP listener on {bind_addr}"))?;
    let local_addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;

    // Snapshot daemon_sig once at startup (matching Unix daemon.rs) so live config.toml edits
    // before a restart never break client `validate_http_daemon_sig` checks.
    let daemon_sig = crate::daemon::binary_build_signature_for_config(&store.config);

    let state = Arc::new(HttpServerState {
        store,
        daemon_sig,
        token: token.trim().to_string(),
        allowed_origins: allowed_origins
            .into_iter()
            .map(|o| o.trim().to_ascii_lowercase())
            .filter(|o| !o.is_empty())
            .collect(),
        loopback_only: is_loopback_ip(local_addr.ip()),
        sessions: Mutex::new(SessionTable::new()),
        seen_nonces: Mutex::new(HashMap::new()),
        active_clients: AtomicUsize::new(0),
    });

    let handle = thread::spawn(move || {
        while !shutdown.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, peer_addr)) => {
                    let prev = state.active_clients.fetch_add(1, Ordering::SeqCst);
                    if prev >= MAX_HTTP_CLIENTS {
                        state.active_clients.fetch_sub(1, Ordering::SeqCst);
                        let _ = write_simple_response(
                            &mut &stream,
                            503,
                            "Service Unavailable",
                            "application/json",
                            &[],
                            br#"{"error":"too many concurrent HTTP MCP connections"}"#,
                            true,
                        );
                        continue;
                    }
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_nodelay(true);
                    let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
                    let st = Arc::clone(&state);
                    let sd = Arc::clone(&shutdown);
                    struct ClientSlotGuard(Arc<HttpServerState>);
                    impl Drop for ClientSlotGuard {
                        fn drop(&mut self) {
                            self.0.active_clients.fetch_sub(1, Ordering::SeqCst);
                        }
                    }
                    let guard = ClientSlotGuard(st);
                    thread::spawn(move || {
                        let _guard = guard;
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let _ = handle_http_connection(stream, peer_addr, &_guard.0, &sd);
                        }));
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(15));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(25));
                }
            }
        }
    });

    Ok((local_addr, handle))
}

fn is_loopback_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => {
            v6.is_loopback() || v6.to_ipv4_mapped().is_some_and(|v4| v4.is_loopback())
        }
    }
}

fn is_allowed_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() || h.contains(',') || h.chars().any(|c| c.is_whitespace()) {
        return false;
    }
    // RFC 3986 Host = IP-literal / IPv4address / reg-name, with optional :numeric_port.
    let (host_only, port_opt) = if let Some(rest) = h.strip_prefix('[') {
        let Some((inner, after)) = rest.split_once(']') else {
            return false;
        };
        let port = if after.is_empty() {
            None
        } else if let Some(p) = after.strip_prefix(':') {
            Some(p)
        } else {
            return false;
        };
        (format!("[{inner}]"), port)
    } else if let Some((a, p)) = h.split_once(':') {
        (a.to_string(), Some(p))
    } else {
        (h, None)
    };
    if let Some(p) = port_opt
        && (p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) || p.parse::<u16>().is_err())
    {
        return false;
    }
    matches!(host_only.as_str(), "localhost" | "127.0.0.1" | "[::1]")
}

struct ParsedRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: Vec<u8>,
    keep_alive: bool,
}

enum ReadReqResult {
    Ok(ParsedRequest),
    Eof,
    Err(u16, &'static str, &'static str),
}

fn read_http_request(reader: &mut BufReader<TcpStream>, shutdown: &AtomicBool) -> ReadReqResult {
    let mut header_buf = Vec::with_capacity(512);
    let mut partial_line = Vec::with_capacity(256);
    let mut idle_ticks = 0u32;
    let mut headers_started_at: Option<Instant> = None;
    loop {
        if shutdown.load(Ordering::SeqCst) {
            return ReadReqResult::Eof;
        }
        if let Some(started) = headers_started_at
            && started.elapsed() >= Duration::from_secs(MAX_HEADERS_WALL_SECS)
        {
            return ReadReqResult::Err(408, "Request Timeout", "header read timed out");
        }
        let consumed_total = header_buf.len().saturating_add(partial_line.len());
        let remaining_budget = MAX_HEADER_BYTES.saturating_sub(consumed_total);
        if remaining_budget == 0 {
            return ReadReqResult::Err(
                431,
                "Request Header Fields Too Large",
                "headers exceed 16 KiB limit",
            );
        }
        let line_rem = MAX_HEADER_LINE_BYTES.saturating_sub(partial_line.len());
        if line_rem == 0 {
            return ReadReqResult::Err(
                431,
                "Request Header Fields Too Large",
                "header line exceeds size limit",
            );
        }
        let line_cap = remaining_budget.min(line_rem);
        let max_wall = Some(Duration::from_secs(MAX_HEADERS_WALL_SECS));
        match read_line_bounded_once(
            reader,
            &mut partial_line,
            line_cap,
            &mut headers_started_at,
            max_wall,
        ) {
            Ok(0) if partial_line.is_empty() => return ReadReqResult::Eof,
            Ok(_) if partial_line.ends_with(b"\n") => {
                if headers_started_at.is_none() {
                    headers_started_at = Some(Instant::now());
                }
                idle_ticks = 0;
                let is_blank = partial_line == b"\r\n" || partial_line == b"\n";
                header_buf.extend_from_slice(&partial_line);
                partial_line.clear();
                if is_blank {
                    break;
                }
            }
            Ok(_) => {
                // Peer hit clean EOF mid-header without completing CRLFCRLF
                return ReadReqResult::Eof;
            }
            Err(ref e) if e.kind() == io::ErrorKind::InvalidData => {
                return ReadReqResult::Err(
                    431,
                    "Request Header Fields Too Large",
                    "header line exceeds size limit",
                );
            }
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                if !partial_line.is_empty() && headers_started_at.is_none() {
                    headers_started_at = Some(Instant::now());
                }
                if header_buf.is_empty() && partial_line.is_empty() {
                    idle_ticks += 1;
                    // Close idle keep-alive connections after ~30s (60 * 500ms)
                    if idle_ticks >= 60 {
                        return ReadReqResult::Eof;
                    }
                    continue;
                }
                if let Some(started) = headers_started_at
                    && started.elapsed() >= Duration::from_secs(MAX_HEADERS_WALL_SECS)
                {
                    return ReadReqResult::Err(408, "Request Timeout", "header read timed out");
                }
                continue;
            }
            Err(_) => return ReadReqResult::Eof,
        }
    }

    let header_str = match std::str::from_utf8(&header_buf) {
        Ok(s) => s,
        Err(_) => return ReadReqResult::Err(400, "Bad Request", "invalid UTF-8 in HTTP headers"),
    };
    let mut lines = header_str.lines();
    let Some(req_line) = lines.next() else {
        return ReadReqResult::Eof;
    };
    let mut parts = req_line.split_whitespace();
    let (Some(method), Some(target), Some(version)) = (parts.next(), parts.next(), parts.next())
    else {
        return ReadReqResult::Err(400, "Bad Request", "malformed HTTP request line");
    };
    if !version.starts_with("HTTP/1.") {
        return ReadReqResult::Err(
            505,
            "HTTP Version Not Supported",
            "expected HTTP/1.0 or HTTP/1.1",
        );
    }

    let mut headers: HashMap<String, String> = HashMap::new();
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim().to_string();
            headers
                .entry(key)
                .and_modify(|e| {
                    e.push_str(", ");
                    e.push_str(&val);
                })
                .or_insert(val);
        }
    }

    let conn_hdr = headers
        .get("connection")
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let keep_alive = if version == "HTTP/1.1" {
        !conn_hdr.contains("close")
    } else {
        conn_hdr.contains("keep-alive")
    };

    // RFC 9112 §6.3: reject requests carrying both Content-Length and Transfer-Encoding (anti-smuggling).
    let has_te = headers.contains_key("transfer-encoding");
    let has_cl = headers.contains_key("content-length");
    if has_te && has_cl {
        return ReadReqResult::Err(
            400,
            "Bad Request",
            "cannot combine Content-Length and Transfer-Encoding",
        );
    }
    let is_chunked = if let Some(te_raw) = headers.get("transfer-encoding") {
        let tokens: Vec<String> = te_raw
            .split(',')
            .map(|t| t.trim().to_ascii_lowercase())
            .filter(|t| !t.is_empty())
            .collect();
        if tokens.len() == 1 && tokens[0] == "chunked" {
            true
        } else {
            return ReadReqResult::Err(
                501,
                "Not Implemented",
                "only Transfer-Encoding: chunked is supported",
            );
        }
    } else {
        false
    };

    let body_deadline = Instant::now() + Duration::from_secs(MAX_BODY_WALL_SECS);
    let mut body = Vec::new();
    if is_chunked {
        loop {
            let mut size_line = String::new();
            match read_line_bounded_with_timeout(
                reader,
                &mut size_line,
                MAX_CHUNK_LINE_BYTES,
                body_deadline,
                shutdown,
            ) {
                Ok(_) => {}
                Err(ref e) if e.kind() == io::ErrorKind::InvalidData => {
                    return ReadReqResult::Err(413, "Payload Too Large", "chunk header too large");
                }
                Err(ref e) if e.kind() == io::ErrorKind::TimedOut => {
                    return ReadReqResult::Err(408, "Request Timeout", "chunked body timed out");
                }
                Err(_) => {
                    return ReadReqResult::Err(400, "Bad Request", "incomplete chunked body");
                }
            }
            let size_hex = size_line.trim().split(';').next().unwrap_or("").trim();
            if size_hex.is_empty()
                || size_hex.len() > 16
                || !size_hex.bytes().all(|b| b.is_ascii_hexdigit())
            {
                return ReadReqResult::Err(400, "Bad Request", "invalid chunk size");
            }
            let Ok(chunk_len) = usize::from_str_radix(size_hex, 16) else {
                return ReadReqResult::Err(400, "Bad Request", "invalid chunk size");
            };
            if chunk_len == 0 {
                // Consume trailing CRLF / trailer headers until blank line (strictly bounded)
                let mut trailer_total = 0usize;
                loop {
                    let mut tr = String::new();
                    let rem = MAX_HEADER_BYTES.saturating_sub(trailer_total);
                    if rem == 0 {
                        return ReadReqResult::Err(
                            431,
                            "Request Header Fields Too Large",
                            "chunk trailers exceed limit",
                        );
                    }
                    match read_line_bounded_with_timeout(
                        reader,
                        &mut tr,
                        rem.min(MAX_HEADER_LINE_BYTES),
                        body_deadline,
                        shutdown,
                    ) {
                        Ok(n) => {
                            trailer_total += n;
                            if tr == "\r\n" || tr == "\n" || tr.is_empty() {
                                break;
                            }
                        }
                        Err(ref e) if e.kind() == io::ErrorKind::InvalidData => {
                            return ReadReqResult::Err(
                                431,
                                "Request Header Fields Too Large",
                                "chunk trailer line exceeds limit",
                            );
                        }
                        Err(_) => break,
                    }
                }
                break;
            }
            if body.len().saturating_add(chunk_len) > MAX_BODY_BYTES {
                return ReadReqResult::Err(413, "Payload Too Large", "body exceeds 4 MiB limit");
            }
            let start = body.len();
            body.resize(start + chunk_len, 0);
            if read_exact_with_timeout(reader, &mut body[start..], body_deadline, shutdown).is_err()
            {
                return ReadReqResult::Err(400, "Bad Request", "truncated chunk data");
            }
            let mut crlf = [0u8; 2];
            if read_exact_with_timeout(reader, &mut crlf, body_deadline, shutdown).is_err() {
                return ReadReqResult::Err(400, "Bad Request", "truncated chunk terminator");
            }
        }
    } else if let Some(cl_raw) = headers.get("content-length") {
        let cl_trimmed = cl_raw.trim();
        if cl_trimmed.is_empty() || !cl_trimmed.bytes().all(|b| b.is_ascii_digit()) {
            return ReadReqResult::Err(400, "Bad Request", "invalid Content-Length");
        }
        let Ok(cl) = cl_trimmed.parse::<usize>() else {
            return ReadReqResult::Err(400, "Bad Request", "invalid Content-Length");
        };
        if cl > MAX_BODY_BYTES {
            return ReadReqResult::Err(413, "Payload Too Large", "body exceeds 4 MiB limit");
        }
        if cl > 0 {
            body.resize(cl, 0);
            if read_exact_with_timeout(reader, &mut body, body_deadline, shutdown).is_err() {
                return ReadReqResult::Err(400, "Bad Request", "truncated HTTP body");
            }
        }
    }

    ReadReqResult::Ok(ParsedRequest {
        method: method.to_string(),
        target: target.to_string(),
        headers,
        body,
        keep_alive,
    })
}

/// Read a single `\n`-terminated line strictly capped at `max_bytes` WITHOUT buffering
/// unbounded input in memory. Enforces optional `max_wall` clock deadline across drip-byte reads
/// (initializing `started_at` on the first received byte). Returns `Err(InvalidData)` immediately
/// if the line exceeds `max_bytes`, or `Err(TimedOut)` if `max_wall` elapses mid-line.
fn read_line_bounded_once<R: BufRead>(
    reader: &mut R,
    out: &mut Vec<u8>,
    max_bytes: usize,
    started_at: &mut Option<Instant>,
    max_wall: Option<Duration>,
) -> io::Result<usize> {
    let start_len = out.len();
    loop {
        if let (Some(st), Some(limit)) = (*started_at, max_wall)
            && st.elapsed() >= limit
        {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "header read deadline exceeded",
            ));
        }
        let buf = reader.fill_buf()?;
        if buf.is_empty() {
            return Ok(out.len() - start_len);
        }
        if started_at.is_none() {
            *started_at = Some(Instant::now());
        }
        if let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
            let take = nl_pos + 1;
            if (out.len() - start_len) + take > max_bytes {
                reader.consume(take);
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "line exceeds maximum byte limit",
                ));
            }
            out.extend_from_slice(&buf[..take]);
            reader.consume(take);
            return Ok(out.len() - start_len);
        }
        let avail = buf.len();
        if (out.len() - start_len) + avail > max_bytes {
            reader.consume(avail);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "line exceeds maximum byte limit",
            ));
        }
        out.extend_from_slice(buf);
        reader.consume(avail);
    }
}

fn read_line_bounded_with_timeout(
    reader: &mut BufReader<TcpStream>,
    out: &mut String,
    max_bytes: usize,
    deadline: Instant,
    shutdown: &AtomicBool,
) -> io::Result<usize> {
    let mut raw = Vec::new();
    loop {
        if shutdown.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "shutdown"));
        }
        let Some(rem_dur) = deadline.checked_duration_since(Instant::now()) else {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "timeout"));
        };
        let rem = max_bytes.saturating_sub(raw.len());
        if rem == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "line exceeds maximum byte limit",
            ));
        }
        let mut iter_start = Some(Instant::now());
        match read_line_bounded_once(reader, &mut raw, rem, &mut iter_start, Some(rem_dur)) {
            Ok(0) if raw.is_empty() => {
                return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
            }
            Ok(_) if raw.ends_with(b"\n") => {
                let s = String::from_utf8(raw)
                    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid utf8"))?;
                let n = s.len();
                out.push_str(&s);
                return Ok(n);
            }
            Ok(_) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof")),
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
}

fn read_exact_with_timeout(
    reader: &mut BufReader<TcpStream>,
    mut buf: &mut [u8],
    deadline: Instant,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    while !buf.is_empty() {
        if shutdown.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "shutdown"));
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "timeout"));
        }
        match reader.read(buf) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof")),
            Ok(n) => {
                buf = &mut buf[n..];
            }
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn write_simple_response(
    writer: &mut impl Write,
    status: u16,
    reason: &str,
    content_type: &str,
    extra_headers: &[(&str, String)],
    body: &[u8],
    close: bool,
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Length: {}\r\nConnection: {}\r\n",
        body.len(),
        if close { "close" } else { "keep-alive" }
    );
    if !content_type.is_empty() {
        head.push_str(&format!("Content-Type: {content_type}\r\n"));
    }
    for (k, v) in extra_headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    writer.write_all(head.as_bytes())?;
    if !body.is_empty() {
        writer.write_all(body)?;
    }
    writer.flush()
}

fn parse_query_params(target: &str) -> (&str, HashMap<String, String>) {
    let mut params = HashMap::new();
    let Some((path, qs)) = target.split_once('?') else {
        return (target, params);
    };
    for pair in qs.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            let key = k.trim().to_ascii_lowercase();
            let val = percent_decode(v.trim());
            if !key.is_empty() && !val.is_empty() {
                params.insert(key, val);
            }
        }
    }
    (path, params)
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex_str, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn handle_http_connection(
    stream: TcpStream,
    peer_addr: SocketAddr,
    state: &HttpServerState,
    shutdown: &AtomicBool,
) -> Result<()> {
    let peer_is_loopback = is_loopback_ip(peer_addr.ip());
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);

    loop {
        let req = match read_http_request(&mut reader, shutdown) {
            ReadReqResult::Ok(r) => r,
            ReadReqResult::Eof => break,
            ReadReqResult::Err(code, reason, msg) => {
                let body = serde_json::to_vec(&json!({ "error": msg }))?;
                let _ = write_simple_response(
                    &mut writer,
                    code,
                    reason,
                    "application/json",
                    &[],
                    &body,
                    true,
                );
                break;
            }
        };

        let close = !req.keep_alive;
        let (path, qparams) = parse_query_params(&req.target);

        // 1. Anti-DNS-rebinding Host validation when bound to loopback (fail-closed on missing/empty Host)
        if state.loopback_only
            && !req
                .headers
                .get("host")
                .is_some_and(|host| is_allowed_loopback_host(host))
        {
            let body = br#"{"error":"missing or forbidden Host header on loopback listener"}"#;
            write_simple_response(
                &mut writer,
                403,
                "Forbidden",
                "application/json",
                &[],
                body,
                true,
            )?;
            break;
        }

        // 2. Public readiness probe (no secrets, no DB query, no unauthenticated HMAC oracle).
        //    Only if the caller ALREADY proves possession of `token` via `KirokuHMAC-SHA256`
        //    do we attach `X-Kiroku-Response-Auth` to prove server identity back to the caller.
        if path == "/health" {
            if req.method != "GET" {
                write_simple_response(
                    &mut writer,
                    405,
                    "Method Not Allowed",
                    "application/json",
                    &[("Allow", "GET".into())],
                    br#"{"error":"use GET /health"}"#,
                    close,
                )?;
            } else {
                let resp_obj = json!({
                    "ok": state.store.is_healthy(),
                    "service": "kiroku",
                    "transport": "streamable-http",
                    "version": env!("CARGO_PKG_VERSION"),
                });
                let body = serde_json::to_vec(&resp_obj)?;
                let mut hdrs: Vec<(&str, String)> = Vec::new();
                let agent_hdr = req
                    .headers
                    .get("x-kiroku-agent-id")
                    .map(String::as_str)
                    .unwrap_or("");
                if let Some(auth) = req.headers.get("authorization")
                    && let Some(req_nonce) = verify_hmac_auth_header(
                        auth,
                        &state.token,
                        &req.method,
                        &req.target,
                        agent_hdr,
                        &req.body,
                        &state.seen_nonces,
                    )
                {
                    hdrs.push((
                        RESPONSE_AUTH_HEADER,
                        compute_response_mac(&state.token, &req_nonce, 200, &body),
                    ));
                }
                write_simple_response(
                    &mut writer,
                    200,
                    "OK",
                    "application/json",
                    &hdrs,
                    &body,
                    close,
                )?;
            }
            if close {
                break;
            }
            continue;
        }

        if path != "/mcp" {
            write_simple_response(
                &mut writer,
                404,
                "Not Found",
                "application/json",
                &[],
                br#"{"error":"not found; MCP endpoint is /mcp"}"#,
                close,
            )?;
            if close {
                break;
            }
            continue;
        }

        // 3. Anti-browser-CSRF Origin validation (strict: reject any Origin unless explicitly allowlisted!)
        let mut cors_headers: Vec<(&str, String)> = Vec::new();
        if let Some(origin) = req.headers.get("origin") {
            let norm = origin.trim().to_ascii_lowercase();
            if !state.allowed_origins.iter().any(|a| a == &norm) {
                let body = br#"{"error":"forbidden Origin header (add to [http] allowed_origins if intentional)"}"#;
                write_simple_response(
                    &mut writer,
                    403,
                    "Forbidden",
                    "application/json",
                    &[],
                    body,
                    true,
                )?;
                break;
            }
            cors_headers.push(("Access-Control-Allow-Origin", origin.trim().to_string()));
            cors_headers.push(("Vary", "Origin".into()));
        }

        // 4. CORS preflight (only reachable if Origin passed strict allowlist above)
        if req.method == "OPTIONS" {
            if cors_headers.is_empty() {
                write_simple_response(
                    &mut writer,
                    403,
                    "Forbidden",
                    "application/json",
                    &[],
                    br#"{"error":"CORS preflight denied"}"#,
                    true,
                )?;
                break;
            }
            cors_headers.push((
                "Access-Control-Allow-Methods",
                "POST, GET, DELETE, OPTIONS".into(),
            ));
            cors_headers.push((
                "Access-Control-Allow-Headers",
                "Authorization, Content-Type, Accept, Mcp-Session-Id, MCP-Protocol-Version, X-Kiroku-Agent-Id, X-Kiroku-Brief-Budget, X-Kiroku-Thread-Id, X-Kiroku-Sleep-Origin".into(),
            ));
            cors_headers.push(("Access-Control-Expose-Headers", "Mcp-Session-Id".into()));
            write_simple_response(
                &mut writer,
                204,
                "No Content",
                "",
                &cors_headers,
                b"",
                close,
            )?;
            if close {
                break;
            }
            continue;
        }

        // 5. Mandatory constant-time authentication: accepts either zero-token-on-wire
        //    `KirokuHMAC-SHA256` (used by `kiroku mcp --remote` & Windows shim, with mutual
        //    response MACs) OR standard `Bearer <token>` (for external MCP Streamable HTTP clients).
        let agent_hdr_for_mac = req
            .headers
            .get("x-kiroku-agent-id")
            .map(String::as_str)
            .unwrap_or("");
        let hmac_nonce = req.headers.get("authorization").and_then(|h| {
            verify_hmac_auth_header(
                h,
                &state.token,
                &req.method,
                &req.target,
                agent_hdr_for_mac,
                &req.body,
                &state.seen_nonces,
            )
        });
        let bearer_ok = hmac_nonce.is_none()
            && req
                .headers
                .get("authorization")
                .and_then(|h| strip_ascii_prefix_ci(h.trim(), "bearer "))
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(|tok| ct_eq(tok.as_bytes(), state.token.as_bytes()))
                .unwrap_or(false);
        if hmac_nonce.is_none() && !bearer_ok {
            let mut hdrs = cors_headers;
            hdrs.push(("WWW-Authenticate", "Bearer realm=\"kiroku\"".into()));
            write_simple_response(
                &mut writer,
                401,
                "Unauthorized",
                "application/json",
                &hdrs,
                br#"{"error":"missing or invalid Authorization header"}"#,
                true,
            )?;
            break;
        }
        let with_resp_mac = |hdrs: &[(&'static str, String)],
                             status: u16,
                             body: &[u8]|
         -> Vec<(&'static str, String)> {
            let mut out = hdrs.to_vec();
            if let Some(ref nonce) = hmac_nonce {
                out.push((
                    RESPONSE_AUTH_HEADER,
                    compute_response_mac(&state.token, nonce, status, body),
                ));
            }
            out
        };

        // 6. Dispatch MCP Streamable HTTP methods
        match req.method.as_str() {
            "DELETE" => {
                if let Some(sid) = req.headers.get("mcp-session-id")
                    && let Ok(mut tbl) = state.sessions.lock()
                {
                    tbl.remove(sid.trim());
                }
                let del_hdrs = with_resp_mac(&cors_headers, 204, b"");
                write_simple_response(&mut writer, 204, "No Content", "", &del_hdrs, b"", close)?;
            }
            "GET" => {
                let wants_sse = req
                    .headers
                    .get("accept")
                    .map(|a| a.to_ascii_lowercase().contains("text/event-stream"))
                    .unwrap_or(false);
                if !wants_sse {
                    let mut hdrs = cors_headers;
                    hdrs.push(("Allow", "POST, GET, DELETE".into()));
                    let body = br#"{"error":"GET /mcp requires Accept: text/event-stream"}"#;
                    let h = with_resp_mac(&hdrs, 405, body);
                    write_simple_response(
                        &mut writer,
                        405,
                        "Method Not Allowed",
                        "application/json",
                        &h,
                        body,
                        close,
                    )?;
                } else {
                    // Long-lived SSE stream for Streamable HTTP clients listening for server notifications
                    // and live chronicle revision changes (Windows & remote Desktop clients).
                    let mut last_rev = crate::daemon::effective_chronicle_rev(&state.store);
                    let mut head = String::from(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n",
                    );
                    for (k, v) in &cors_headers {
                        head.push_str(&format!("{k}: {v}\r\n"));
                    }
                    head.push_str("\r\n: kiroku-mcp-ready\n\n");
                    writer.write_all(head.as_bytes())?;
                    writer.flush()?;
                    let mut ticks = 0u32;
                    while !shutdown.load(Ordering::SeqCst) && state.store.is_healthy() {
                        thread::sleep(Duration::from_millis(250));
                        if !state.store.is_healthy() {
                            break;
                        }
                        if peer_is_loopback {
                            let rev = crate::daemon::effective_chronicle_rev(&state.store);
                            if rev != last_rev {
                                last_rev = rev;
                                ticks = 0;
                                let ev = json!({
                                    "event": "chronicle_changed",
                                    "pid": std::process::id(),
                                    "rev": rev,
                                });
                                let frame = format!("event: chronicle_changed\ndata: {ev}\n\n");
                                if writer.write_all(frame.as_bytes()).is_err()
                                    || writer.flush().is_err()
                                {
                                    break;
                                }
                                continue;
                            }
                        }
                        ticks += 1;
                        if ticks >= 100 {
                            ticks = 0;
                            if writer.write_all(b": ping\n\n").is_err() || writer.flush().is_err() {
                                break;
                            }
                        }
                    }
                    break;
                }
            }
            "POST" => {
                let parsed: Value = match serde_json::from_slice(&req.body) {
                    Ok(v) => v,
                    Err(e) => {
                        let body = serde_json::to_vec(&json!({
                            "jsonrpc": "2.0",
                            "id": Value::Null,
                            "error": { "code": -32700, "message": format!("Parse error: {e}") }
                        }))?;
                        let bad_hdrs = with_resp_mac(&cors_headers, 400, &body);
                        write_simple_response(
                            &mut writer,
                            400,
                            "Bad Request",
                            "application/json",
                            &bad_hdrs,
                            &body,
                            close,
                        )?;
                        if close {
                            break;
                        }
                        continue;
                    }
                };

                let incoming_sid = req
                    .headers
                    .get("mcp-session-id")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());
                let sess_meta = incoming_sid
                    .as_deref()
                    .and_then(|sid| state.sessions.lock().ok().and_then(|t| t.get(sid)));

                let hdr_agent = req
                    .headers
                    .get("x-kiroku-agent-id")
                    .cloned()
                    .or_else(|| qparams.get("agent_id").cloned())
                    .filter(|s| !s.trim().is_empty());
                let effective_locked = (!peer_is_loopback)
                    .then(|| {
                        state
                            .store
                            .config
                            .http
                            .locked_agent_id
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(|s| state.store.resolve_agent(Some(s)))
                    })
                    .flatten();
                if let Some(ref locked) = effective_locked
                    && let Some(ref supplied) = hdr_agent
                {
                    let resolved = state.store.resolve_agent(Some(supplied));
                    if resolved != *locked {
                        let body = serde_json::to_vec(&json!({
                            "error": format!(
                                "HTTP endpoint is locked to agent_id '{locked}'; refusing agent header/query '{supplied}'"
                            )
                        }))?;
                        let h = with_resp_mac(&cors_headers, 403, &body);
                        write_simple_response(
                            &mut writer,
                            403,
                            "Forbidden",
                            "application/json",
                            &h,
                            &body,
                            true,
                        )?;
                        break;
                    }
                }
                let default_agent_id = effective_locked
                    .clone()
                    .or(hdr_agent)
                    .or_else(|| sess_meta.as_ref().map(|m| m.default_agent_id.clone()))
                    .unwrap_or_else(|| state.store.config.default_agent_id.clone());

                let hdr_budget = req
                    .headers
                    .get("x-kiroku-brief-budget")
                    .or_else(|| qparams.get("budget"))
                    .and_then(|s| s.trim().parse::<usize>().ok())
                    .map(|b| {
                        b.clamp(
                            crate::config::MIN_BRIEF_BUDGET_BYTES,
                            crate::config::MAX_BRIEF_BUDGET_BYTES,
                        )
                    });
                let brief_budget = hdr_budget
                    .or_else(|| sess_meta.as_ref().and_then(|m| m.brief_budget))
                    .or(Some(state.store.config.brief_budget_bytes));

                let thread_id = req
                    .headers
                    .get("x-kiroku-thread-id")
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty());

                let sleep_origin = req
                    .headers
                    .get("x-kiroku-sleep-origin")
                    .and_then(|s| crate::models::normalize_dream_kind(Some(s.as_str())));

                let ctx = CallContext {
                    default_agent_id: default_agent_id.clone(),
                    thread_id,
                    brief_budget,
                };

                let is_initialize = match &parsed {
                    Value::Object(obj) => {
                        obj.get("method").and_then(Value::as_str) == Some("initialize")
                    }
                    Value::Array(arr) => arr
                        .iter()
                        .any(|m| m.get("method").and_then(Value::as_str) == Some("initialize")),
                    _ => false,
                };

                let active_sid = if is_initialize {
                    let sid = Uuid::new_v4().to_string();
                    if let Ok(mut tbl) = state.sessions.lock() {
                        tbl.insert(
                            sid.clone(),
                            SessionMeta {
                                default_agent_id,
                                brief_budget,
                            },
                        );
                    }
                    Some(sid)
                } else {
                    incoming_sid
                };

                let mut resp_headers = cors_headers;
                resp_headers.push(("MCP-Protocol-Version", MCP_PROTOCOL_VERSION.into()));
                if let Some(ref sid) = active_sid {
                    resp_headers.push(("Mcp-Session-Id", sid.clone()));
                }

                match parsed {
                    Value::Array(items) => {
                        if items.is_empty() {
                            let body = serde_json::to_vec(&json!({
                                "jsonrpc": "2.0",
                                "id": Value::Null,
                                "error": { "code": -32600, "message": "Invalid Request: empty batch" }
                            }))?;
                            let h = with_resp_mac(&resp_headers, 400, &body);
                            write_simple_response(
                                &mut writer,
                                400,
                                "Bad Request",
                                "application/json",
                                &h,
                                &body,
                                close,
                            )?;
                        } else if items.len() > MAX_JSONRPC_BATCH {
                            let body = serde_json::to_vec(&json!({
                                "jsonrpc": "2.0",
                                "id": Value::Null,
                                "error": {
                                    "code": -32600,
                                    "message": format!(
                                        "Invalid Request: JSON-RPC batch size {} exceeds maximum of {MAX_JSONRPC_BATCH}",
                                        items.len()
                                    )
                                }
                            }))?;
                            let h = with_resp_mac(&resp_headers, 400, &body);
                            write_simple_response(
                                &mut writer,
                                400,
                                "Bad Request",
                                "application/json",
                                &h,
                                &body,
                                close,
                            )?;
                        } else {
                            let mut replies = Vec::new();
                            for item in &items {
                                if let Some(r) = dispatch_http_jsonrpc_with_sig(
                                    &state.store,
                                    item,
                                    &ctx,
                                    peer_is_loopback,
                                    Some(&state.daemon_sig),
                                    sleep_origin,
                                ) {
                                    replies.push(r);
                                }
                            }
                            if replies.is_empty() {
                                let h = with_resp_mac(&resp_headers, 202, b"");
                                write_simple_response(
                                    &mut writer,
                                    202,
                                    "Accepted",
                                    "",
                                    &h,
                                    b"",
                                    close,
                                )?;
                            } else {
                                let body = serde_json::to_vec(&Value::Array(replies))?;
                                let h = with_resp_mac(&resp_headers, 200, &body);
                                write_simple_response(
                                    &mut writer,
                                    200,
                                    "OK",
                                    "application/json",
                                    &h,
                                    &body,
                                    close,
                                )?;
                            }
                        }
                    }
                    single => {
                        if let Some(resp) = dispatch_http_jsonrpc_with_sig(
                            &state.store,
                            &single,
                            &ctx,
                            peer_is_loopback,
                            Some(&state.daemon_sig),
                            sleep_origin,
                        ) {
                            let body = serde_json::to_vec(&resp)?;
                            let h = with_resp_mac(&resp_headers, 200, &body);
                            write_simple_response(
                                &mut writer,
                                200,
                                "OK",
                                "application/json",
                                &h,
                                &body,
                                close,
                            )?;
                        } else {
                            let h = with_resp_mac(&resp_headers, 202, b"");
                            write_simple_response(
                                &mut writer,
                                202,
                                "Accepted",
                                "",
                                &h,
                                b"",
                                close,
                            )?;
                        }
                    }
                }
            }
            _ => {
                let mut hdrs = cors_headers;
                hdrs.push(("Allow", "POST, GET, DELETE".into()));
                let body = br#"{"error":"method not allowed"}"#;
                let h = with_resp_mac(&hdrs, 405, body);
                write_simple_response(
                    &mut writer,
                    405,
                    "Method Not Allowed",
                    "application/json",
                    &h,
                    body,
                    close,
                )?;
            }
        }

        if close {
            break;
        }
    }
    Ok(())
}

/// Dispatch one authenticated HTTP JSON-RPC 2.0 request across `chronicle/*`, `daemon/status`,
/// and standard MCP tool calls, bumping the unified live chronicle revision on mutations.
///
/// Security model:
/// - Operator-level `chronicle/*` and `daemon/status` RPCs are strictly restricted to loopback peers.
/// - For remote MCP `tools/call` requests, when `[http] locked_agent_id` is unset, remote HTTP
///   Bearer/HMAC carries trusted-owner multi-lineage scope (matching local MCP). When
///   `[http] locked_agent_id` IS configured, non-loopback peers are pinned to that single principal
///   and any mismatched client-supplied `agent_id`/`author_agent`/`caller_agent` is rejected.
pub fn dispatch_http_jsonrpc(
    store: &ChronicleStore,
    req: &Value,
    ctx: &CallContext,
    peer_is_loopback: bool,
) -> Option<Value> {
    dispatch_http_jsonrpc_with_sig(store, req, ctx, peer_is_loopback, None, None)
}

fn dispatch_http_jsonrpc_with_sig(
    store: &ChronicleStore,
    req: &Value,
    ctx: &CallContext,
    peer_is_loopback: bool,
    snapshotted_daemon_sig: Option<&str>,
    sleep_origin: Option<&str>,
) -> Option<Value> {
    let method = req.get("method").and_then(Value::as_str).unwrap_or("");
    if method.starts_with("chronicle/") || method == "daemon/status" {
        if !peer_is_loopback {
            return Some(json!({
                "jsonrpc": "2.0",
                "id": req.get("id").cloned().unwrap_or(Value::Null),
                "error": {
                    "code": -32600,
                    "message": "chronicle/* and daemon/status RPCs are restricted to local Unix socket or loopback HTTP transport"
                }
            }));
        }
        if method.starts_with("chronicle/") {
            return crate::chronicle_rpc::handle_jsonrpc_chronicle(store, req, None);
        }
        let daemon_sig = snapshotted_daemon_sig
            .map(str::to_string)
            .unwrap_or_else(|| crate::daemon::binary_build_signature_for_config(&store.config));
        return req.get("id").map(|id| {
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "daemon_sig": daemon_sig,
                    "pid": std::process::id(),
                    "healthy": store.is_healthy(),
                    "rev": crate::daemon::effective_chronicle_rev(store),
                    "protocol_version": 3,
                    "capabilities": ["status", "chronicle"],
                    "embedder_loaded": store.embedder_session_loaded(),
                }
            })
        });
    }
    let locked_agent = (!peer_is_loopback)
        .then(|| {
            store
                .config
                .http
                .locked_agent_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .flatten();
    let mutates_chronicle = method == "tools/call"
        && matches!(
            req.pointer("/params/name").and_then(Value::as_str),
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
    let resp = crate::mcp::handle_jsonrpc_message_with_options(
        store,
        req,
        ctx,
        locked_agent,
        sleep_origin,
    );
    if mutates_chronicle {
        crate::daemon::bump_chronicle_rev();
    }
    resp
}

/// Forward one JSON-RPC message over MCP Streamable HTTP (`POST /mcp`), preserving `Mcp-Session-Id`.
/// Uses per-request zero-token-on-wire `KirokuHMAC-SHA256` request auth AND verifies the server's
/// `X-Kiroku-Response-Auth` MAC on every response so the persistent token never crosses the wire
/// and a rogue listener / post-restart port-squatter cannot forge responses or harvest credentials.
pub fn forward_jsonrpc_over_http(
    agent: &ureq::Agent,
    mcp_url: &str,
    token: &str,
    ctx: &CallContext,
    session_id: &mut Option<String>,
    req: &Value,
) -> Result<Option<Value>> {
    forward_jsonrpc_over_http_with_sleep_origin(
        agent,
        mcp_url,
        token,
        ctx,
        session_id,
        req,
        crate::mcp::current_sleep_origin().as_deref(),
    )
}

pub fn forward_jsonrpc_over_http_with_sleep_origin(
    agent: &ureq::Agent,
    mcp_url: &str,
    token: &str,
    ctx: &CallContext,
    session_id: &mut Option<String>,
    req: &Value,
    sleep_origin: Option<&str>,
) -> Result<Option<Value>> {
    let body_bytes = serde_json::to_vec(req)?;
    let target = request_target_from_url(mcp_url);
    let (auth_hdr, req_nonce) =
        build_hmac_auth_header(token, "POST", &target, &ctx.default_agent_id, &body_bytes);

    let mut builder = agent
        .post(mcp_url)
        .set("Authorization", &auth_hdr)
        .set("Content-Type", "application/json")
        .set("Accept", "application/json, text/event-stream")
        .set("MCP-Protocol-Version", MCP_PROTOCOL_VERSION)
        .set("X-Kiroku-Agent-Id", &ctx.default_agent_id);
    if let Some(b) = ctx.brief_budget {
        builder = builder.set("X-Kiroku-Brief-Budget", &b.to_string());
    }
    if let Some(ref tid) = ctx.thread_id {
        builder = builder.set("X-Kiroku-Thread-Id", tid);
    }
    if let Some(origin) = crate::models::normalize_dream_kind(sleep_origin) {
        builder = builder.set("X-Kiroku-Sleep-Origin", origin);
    }
    if let Some(ref sid) = *session_id {
        builder = builder.set("Mcp-Session-Id", sid);
    }

    // Guard against upstream ureq 2.12.1 macOS `EINVAL` panic inside `return_to_pool()` when
    // a hostile/fast-closing peer drops the socket immediately after a short Content-Length body.
    let send_res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        builder.send_bytes(&body_bytes)
    }));
    let resp = match send_res {
        Ok(Ok(r)) => r,
        Ok(Err(ureq::Error::Status(code, r))) => {
            // Verify mutual server MAC BEFORE forwarding any 4xx/5xx error text to the harness
            // so an unauthenticated rogue listener cannot inject attacker-controlled error messages!
            let err_mac = r
                .header(RESPONSE_AUTH_HEADER)
                .or_else(|| r.header("x-kiroku-response-auth"))
                .map(|s| s.trim().to_string());
            let mut err_bytes = Vec::new();
            let _ = r.into_reader().take(65_536).read_to_end(&mut err_bytes);
            let expected = compute_response_mac(token, &req_nonce, code, &err_bytes);
            let mac_ok = err_mac.is_some_and(|m| {
                ct_eq(
                    m.to_ascii_lowercase().as_bytes(),
                    expected.to_ascii_lowercase().as_bytes(),
                )
            });
            if !mac_ok {
                return Err(anyhow!(
                    "Remote Kiroku HTTP MCP returned HTTP {code} without valid X-Kiroku-Response-Auth (error body suppressed)"
                ));
            }
            let err_txt = String::from_utf8_lossy(&err_bytes);
            return Err(anyhow!(
                "Remote Kiroku HTTP MCP server returned HTTP {code}: {}",
                err_txt.trim()
            ));
        }
        Ok(Err(e)) => return Err(anyhow!("Remote Kiroku HTTP MCP request failed: {e}")),
        Err(_) => {
            return Err(anyhow!(
                "Remote Kiroku HTTP MCP peer closed connection abruptly during response read"
            ));
        }
    };

    let status = resp.status();
    let resp_mac = resp
        .header(RESPONSE_AUTH_HEADER)
        .or_else(|| resp.header("x-kiroku-response-auth"))
        .map(|s| s.trim().to_string());
    let resp_sid = resp
        .header("Mcp-Session-Id")
        .or_else(|| resp.header("mcp-session-id"))
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let ctype = resp
        .header("Content-Type")
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut resp_bytes = Vec::new();
    resp.into_reader()
        .take((MAX_BODY_BYTES + 1) as u64)
        .read_to_end(&mut resp_bytes)
        .context("failed reading HTTP MCP body")?;
    if resp_bytes.len() > MAX_BODY_BYTES {
        return Err(anyhow!(
            "Remote Kiroku HTTP MCP response exceeded 4 MiB limit"
        ));
    }

    // Verify mutual server authentication on EVERY response before trusting status/session/body.
    let expected_mac = compute_response_mac(token, &req_nonce, status, &resp_bytes);
    match resp_mac {
        Some(mac)
            if ct_eq(
                mac.to_ascii_lowercase().as_bytes(),
                expected_mac.to_ascii_lowercase().as_bytes(),
            ) => {}
        _ => {
            return Err(anyhow!(
                "Remote Kiroku HTTP MCP response failed X-Kiroku-Response-Auth mutual HMAC verification"
            ));
        }
    }

    if let Some(sid) = resp_sid {
        *session_id = Some(sid);
    }

    if status == 202 || status == 204 {
        return Ok(None);
    }

    let body_str =
        String::from_utf8(resp_bytes).context("invalid UTF-8 response from HTTP MCP server")?;
    if body_str.trim().is_empty() {
        return Ok(None);
    }

    if ctype.contains("text/event-stream") {
        // Parse standard Streamable HTTP SSE data frames
        let mut data_buf = String::new();
        for line in body_str.lines() {
            if let Some(d) = line.strip_prefix("data:") {
                if !data_buf.is_empty() {
                    data_buf.push('\n');
                }
                data_buf.push_str(d.trim());
            } else if line.trim().is_empty() && !data_buf.is_empty() {
                if let Ok(v) = serde_json::from_str::<Value>(&data_buf) {
                    return Ok(Some(v));
                }
                data_buf.clear();
            }
        }
        if !data_buf.is_empty()
            && let Ok(v) = serde_json::from_str::<Value>(&data_buf)
        {
            return Ok(Some(v));
        }
        return Ok(None);
    }

    let val: Value =
        serde_json::from_str(&body_str).context("invalid JSON response from HTTP MCP server")?;
    Ok(Some(val))
}

/// Stdio-to-Streamable-HTTP MCP bridge (`kiroku mcp --remote <URL>` & Windows shared-daemon shim).
pub fn run_mcp_http_bridge(config: &ChronicleConfig, remote_url: &str, token: &str) -> Result<()> {
    let allow_insecure = crate::config::env_kiroku("ALLOW_INSECURE_HTTP")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
        .unwrap_or(false);
    run_mcp_http_bridge_with_options(config, remote_url, token, allow_insecure)
}

pub fn run_mcp_http_bridge_with_options(
    config: &ChronicleConfig,
    remote_url: &str,
    token: &str,
    allow_insecure_http: bool,
) -> Result<()> {
    let mcp_url = normalize_mcp_url(remote_url);
    validate_remote_mcp_url(&mcp_url, allow_insecure_http)?;
    // Verify mutual HMAC health up front on cleartext HTTP (and every subsequent POST /mcp is ALSO
    // mutually HMAC-authenticated with zero raw token transmitted on the wire + redirects disabled!).
    if mcp_url.to_ascii_lowercase().starts_with("http://")
        && !check_http_health_authenticated(&mcp_url, token)
    {
        return Err(anyhow!(
            "HTTP endpoint {mcp_url} failed mutual HMAC /health authentication; refusing to connect"
        ));
    }
    let agent = ureq::AgentBuilder::new()
        .redirects(0)
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(15))
        .build();
    let thread_id = ["T3_THREAD_ID", "OPENCODE_SESSION_ID", "CLAUDE_SESSION_ID"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));
    let sleep_origin = crate::mcp::current_sleep_origin();
    let ctx = CallContext {
        default_agent_id: config.default_agent_id.clone(),
        thread_id,
        brief_budget: Some(config.brief_budget_bytes),
    };

    let mut session_id: Option<String> = None;
    let stdin = io::stdin();
    let stdout = io::stdout();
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
        let is_tools_call = req.get("method").and_then(Value::as_str) == Some("tools/call");
        match forward_jsonrpc_over_http_with_sleep_origin(
            &agent,
            &mcp_url,
            token,
            &ctx,
            &mut session_id,
            &req,
            sleep_origin.as_deref(),
        ) {
            Ok(Some(mut resp)) => {
                if is_tools_call {
                    crate::mcp::append_sleep_clock_notice_to_response(&mut resp);
                }
                let s = serde_json::to_string(&resp)?;
                writeln!(out_lock, "{s}")?;
                out_lock.flush()?;
            }
            Ok(None) => {}
            Err(e) => {
                if let Some(id) = req.get("id") {
                    let err_resp = json!({
                        "jsonrpc": "2.0",
                        "id": id,
                        "error": { "code": -32000, "message": e.to_string() }
                    });
                    writeln!(out_lock, "{}", serde_json::to_string(&err_resp)?)?;
                    out_lock.flush()?;
                }
            }
        }
    }
    Ok(())
}

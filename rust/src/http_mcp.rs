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
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::config::ChronicleConfig;
use crate::mcp::{CallContext, handle_jsonrpc_message};
use crate::storage::ChronicleStore;

const MAX_HEADER_BYTES: usize = 16 * 1024;
const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const MAX_HTTP_CLIENTS: usize = 64;
const MAX_SESSIONS: usize = 4096;
const MCP_PROTOCOL_VERSION: &str = "2025-03-26";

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
    write_token_file_atomic(&p, &token)?;
    Ok(token)
}

/// Rotate the persisted HTTP Bearer token file atomically (`0600`) and return the new token.
pub fn rotate_http_token(config: &ChronicleConfig) -> Result<String> {
    let token = generate_bearer_token();
    let p = config.http_token_path();
    write_token_file_atomic(&p, &token)?;
    Ok(token)
}

/// Normalize a bind string (e.g. `"127.0.0.1:47717"`) or URL into a canonical `http://.../mcp` URL.
pub fn normalize_mcp_url(bind_or_url: &str) -> String {
    let s = bind_or_url.trim().trim_end_matches('/');
    let base = if s.starts_with("http://") || s.starts_with("https://") {
        s.to_string()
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

/// Fast (~5 ms) health probe against a running Kiroku HTTP daemon (`GET /health`).
pub fn check_http_health(bind_or_url: &str) -> bool {
    let url = normalize_health_url(bind_or_url);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_millis(400))
        .timeout_read(Duration::from_millis(800))
        .timeout_write(Duration::from_millis(400))
        .build();
    match agent.get(&url).call() {
        Ok(resp) if resp.status() == 200 => resp
            .into_json::<Value>()
            .ok()
            .and_then(|v| v.get("ok").and_then(Value::as_bool))
            .unwrap_or(false),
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
        self.map.remove(id);
    }
}

struct HttpServerState {
    store: Arc<ChronicleStore>,
    token: String,
    allowed_origins: Vec<String>,
    loopback_only: bool,
    sessions: Mutex<SessionTable>,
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

    let state = Arc::new(HttpServerState {
        store,
        token: token.trim().to_string(),
        allowed_origins: allowed_origins
            .into_iter()
            .map(|o| o.trim().to_ascii_lowercase())
            .filter(|o| !o.is_empty())
            .collect(),
        loopback_only: is_loopback_ip(local_addr.ip()),
        sessions: Mutex::new(SessionTable::new()),
        active_clients: AtomicUsize::new(0),
    });

    let handle = thread::spawn(move || {
        while !shutdown.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _peer)) => {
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
                    thread::spawn(move || {
                        let _ = handle_http_connection(stream, &st, &sd);
                        st.active_clients.fetch_sub(1, Ordering::SeqCst);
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
    ip.is_loopback()
}

fn is_allowed_loopback_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    if h.is_empty() {
        return true;
    }
    // Strip optional :port (handling IPv6 bracketed form `[::1]:port`)
    let host_only = if let Some(rest) = h.strip_prefix('[') {
        match rest.split_once(']') {
            Some((inner, _)) => format!("[{inner}]"),
            None => return false,
        }
    } else {
        h.split_once(':').map(|(a, _)| a).unwrap_or(&h).to_string()
    };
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
    let mut idle_ticks = 0u32;
    loop {
        if shutdown.load(Ordering::SeqCst) {
            return ReadReqResult::Eof;
        }
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => return ReadReqResult::Eof,
            Ok(n) => {
                idle_ticks = 0;
                if header_buf.len() + n > MAX_HEADER_BYTES {
                    return ReadReqResult::Err(
                        431,
                        "Request Header Fields Too Large",
                        "headers exceed 16 KiB limit",
                    );
                }
                header_buf.extend_from_slice(line.as_bytes());
                if line == "\r\n" || line == "\n" {
                    break;
                }
            }
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                if header_buf.is_empty() {
                    idle_ticks += 1;
                    // Close idle keep-alive connections after ~30s (60 * 500ms)
                    if idle_ticks >= 60 {
                        return ReadReqResult::Eof;
                    }
                    continue;
                }
                // Partial headers stalled > 15s (30 * 500ms)
                idle_ticks += 1;
                if idle_ticks >= 30 {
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

    let is_chunked = headers
        .get("transfer-encoding")
        .map(|s| s.to_ascii_lowercase().contains("chunked"))
        .unwrap_or(false);

    let mut body = Vec::new();
    if is_chunked {
        loop {
            let mut size_line = String::new();
            if read_line_with_timeout(reader, &mut size_line, shutdown).is_err() {
                return ReadReqResult::Err(400, "Bad Request", "incomplete chunked body");
            }
            let size_hex = size_line.trim().split(';').next().unwrap_or("").trim();
            let Ok(chunk_len) = usize::from_str_radix(size_hex, 16) else {
                return ReadReqResult::Err(400, "Bad Request", "invalid chunk size");
            };
            if chunk_len == 0 {
                // Consume trailing CRLF / trailer headers until blank line
                loop {
                    let mut tr = String::new();
                    if read_line_with_timeout(reader, &mut tr, shutdown).is_err()
                        || tr == "\r\n"
                        || tr == "\n"
                        || tr.is_empty()
                    {
                        break;
                    }
                }
                break;
            }
            if body.len().saturating_add(chunk_len) > MAX_BODY_BYTES {
                return ReadReqResult::Err(413, "Payload Too Large", "body exceeds 4 MiB limit");
            }
            let start = body.len();
            body.resize(start + chunk_len, 0);
            if read_exact_with_timeout(reader, &mut body[start..], shutdown).is_err() {
                return ReadReqResult::Err(400, "Bad Request", "truncated chunk data");
            }
            let mut crlf = [0u8; 2];
            let _ = read_exact_with_timeout(reader, &mut crlf, shutdown);
        }
    } else if let Some(cl_raw) = headers.get("content-length") {
        let Ok(cl) = cl_raw.trim().parse::<usize>() else {
            return ReadReqResult::Err(400, "Bad Request", "invalid Content-Length");
        };
        if cl > MAX_BODY_BYTES {
            return ReadReqResult::Err(413, "Payload Too Large", "body exceeds 4 MiB limit");
        }
        if cl > 0 {
            body.resize(cl, 0);
            if read_exact_with_timeout(reader, &mut body, shutdown).is_err() {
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

fn read_line_with_timeout(
    reader: &mut BufReader<TcpStream>,
    out: &mut String,
    shutdown: &AtomicBool,
) -> io::Result<usize> {
    for _ in 0..30 {
        if shutdown.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "shutdown"));
        }
        match reader.read_line(out) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof")),
            Ok(n) => return Ok(n),
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                continue;
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "timeout"))
}

fn read_exact_with_timeout(
    reader: &mut BufReader<TcpStream>,
    mut buf: &mut [u8],
    shutdown: &AtomicBool,
) -> io::Result<()> {
    let mut stalled = 0u32;
    while !buf.is_empty() {
        if shutdown.load(Ordering::SeqCst) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "shutdown"));
        }
        match reader.read(buf) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof")),
            Ok(n) => {
                stalled = 0;
                buf = &mut buf[n..];
            }
            Err(ref e)
                if e.kind() == io::ErrorKind::WouldBlock || e.kind() == io::ErrorKind::TimedOut =>
            {
                stalled += 1;
                if stalled >= 30 {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "timeout"));
                }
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
    state: &HttpServerState,
    shutdown: &AtomicBool,
) -> Result<()> {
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

        // 1. Anti-DNS-rebinding Host validation when bound to loopback
        if state.loopback_only
            && let Some(host) = req.headers.get("host")
            && !is_allowed_loopback_host(host)
        {
            let body = br#"{"error":"forbidden Host header on loopback listener"}"#;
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

        // 2. Public readiness probe (no secrets, no DB query)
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
                let body = serde_json::to_vec(&json!({
                    "ok": state.store.is_healthy(),
                    "service": "kiroku",
                    "transport": "streamable-http",
                    "version": env!("CARGO_PKG_VERSION"),
                }))?;
                write_simple_response(
                    &mut writer,
                    200,
                    "OK",
                    "application/json",
                    &[],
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
                "Authorization, Content-Type, Accept, Mcp-Session-Id, MCP-Protocol-Version, X-Kiroku-Agent-Id, X-Kiroku-Brief-Budget, X-Kiroku-Thread-Id".into(),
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

        // 5. Mandatory constant-time Bearer token authentication
        let auth_ok = req
            .headers
            .get("authorization")
            .and_then(|h| {
                let trimmed = h.trim();
                if trimmed.len() > 7 && trimmed[..7].eq_ignore_ascii_case("bearer ") {
                    Some(trimmed[7..].trim())
                } else {
                    None
                }
            })
            .map(|tok| ct_eq(tok.as_bytes(), state.token.as_bytes()))
            .unwrap_or(false);
        if !auth_ok {
            let mut hdrs = cors_headers;
            hdrs.push(("WWW-Authenticate", "Bearer realm=\"kiroku\"".into()));
            write_simple_response(
                &mut writer,
                401,
                "Unauthorized",
                "application/json",
                &hdrs,
                br#"{"error":"missing or invalid Authorization: Bearer token"}"#,
                true,
            )?;
            break;
        }

        // 6. Dispatch MCP Streamable HTTP methods
        match req.method.as_str() {
            "DELETE" => {
                if let Some(sid) = req.headers.get("mcp-session-id")
                    && let Ok(mut tbl) = state.sessions.lock()
                {
                    tbl.remove(sid.trim());
                }
                write_simple_response(
                    &mut writer,
                    204,
                    "No Content",
                    "",
                    &cors_headers,
                    b"",
                    close,
                )?;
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
                    write_simple_response(
                        &mut writer,
                        405,
                        "Method Not Allowed",
                        "application/json",
                        &hdrs,
                        br#"{"error":"GET /mcp requires Accept: text/event-stream"}"#,
                        close,
                    )?;
                } else {
                    // Long-lived SSE stream for Streamable HTTP clients listening for server notifications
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
                    while !shutdown.load(Ordering::SeqCst) {
                        thread::sleep(Duration::from_millis(250));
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
                        write_simple_response(
                            &mut writer,
                            400,
                            "Bad Request",
                            "application/json",
                            &cors_headers,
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
                let default_agent_id = hdr_agent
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
                            write_simple_response(
                                &mut writer,
                                400,
                                "Bad Request",
                                "application/json",
                                &resp_headers,
                                &body,
                                close,
                            )?;
                        } else {
                            let mut replies = Vec::new();
                            for item in &items {
                                if let Some(r) = handle_jsonrpc_message(&state.store, item, &ctx) {
                                    replies.push(r);
                                }
                            }
                            if replies.is_empty() {
                                write_simple_response(
                                    &mut writer,
                                    202,
                                    "Accepted",
                                    "",
                                    &resp_headers,
                                    b"",
                                    close,
                                )?;
                            } else {
                                let body = serde_json::to_vec(&Value::Array(replies))?;
                                write_simple_response(
                                    &mut writer,
                                    200,
                                    "OK",
                                    "application/json",
                                    &resp_headers,
                                    &body,
                                    close,
                                )?;
                            }
                        }
                    }
                    single => {
                        if let Some(resp) = handle_jsonrpc_message(&state.store, &single, &ctx) {
                            let body = serde_json::to_vec(&resp)?;
                            write_simple_response(
                                &mut writer,
                                200,
                                "OK",
                                "application/json",
                                &resp_headers,
                                &body,
                                close,
                            )?;
                        } else {
                            write_simple_response(
                                &mut writer,
                                202,
                                "Accepted",
                                "",
                                &resp_headers,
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
                write_simple_response(
                    &mut writer,
                    405,
                    "Method Not Allowed",
                    "application/json",
                    &hdrs,
                    br#"{"error":"method not allowed"}"#,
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

/// Forward one JSON-RPC message over MCP Streamable HTTP (`POST /mcp`), preserving `Mcp-Session-Id`.
pub fn forward_jsonrpc_over_http(
    agent: &ureq::Agent,
    mcp_url: &str,
    token: &str,
    ctx: &CallContext,
    session_id: &mut Option<String>,
    req: &Value,
) -> Result<Option<Value>> {
    let mut builder = agent
        .post(mcp_url)
        .set("Authorization", &format!("Bearer {}", token.trim()))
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
    if let Some(ref sid) = *session_id {
        builder = builder.set("Mcp-Session-Id", sid);
    }

    let resp = match builder.send_json(req.clone()) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let err_txt = r.into_string().unwrap_or_default();
            return Err(anyhow!(
                "Remote Kiroku HTTP MCP server returned HTTP {code}: {}",
                err_txt.trim()
            ));
        }
        Err(e) => return Err(anyhow!("Remote Kiroku HTTP MCP request failed: {e}")),
    };

    if let Some(sid) = resp
        .header("Mcp-Session-Id")
        .or_else(|| resp.header("mcp-session-id"))
        && !sid.trim().is_empty()
    {
        *session_id = Some(sid.trim().to_string());
    }

    let status = resp.status();
    if status == 202 || status == 204 {
        return Ok(None);
    }

    let ctype = resp
        .header("Content-Type")
        .unwrap_or("")
        .to_ascii_lowercase();
    let body_str = resp.into_string().context("failed reading HTTP MCP body")?;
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
    let mcp_url = normalize_mcp_url(remote_url);
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout_read(Duration::from_secs(60))
        .timeout_write(Duration::from_secs(15))
        .build();
    let thread_id = ["T3_THREAD_ID", "OPENCODE_SESSION_ID", "CLAUDE_SESSION_ID"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));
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
        match forward_jsonrpc_over_http(&agent, &mcp_url, token, &ctx, &mut session_id, &req) {
            Ok(Some(resp)) => {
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

"""Zero-dependency stdlib client for Kiroku's local Unix-socket daemon, Streamable HTTP (HMAC), and stdio MCP."""

from __future__ import annotations

import hashlib
import hmac
import json
import logging
import os
import shutil
import socket
import subprocess
import time
import urllib.error
import urllib.parse
import urllib.request
import uuid
from pathlib import Path
from typing import Any, Optional

logger = logging.getLogger(__name__)

HMAC_REQ_DOMAIN = "kiroku-req-v1"
HMAC_RESP_DOMAIN = "kiroku-resp-v1"
RESPONSE_AUTH_HEADER = "X-Kiroku-Response-Auth"


class KirokuClientError(RuntimeError):
    """Raised when Kiroku cannot be reached or returns a JSON-RPC error."""


def expand_path(raw: str) -> Path:
    return Path(os.path.expandvars(raw)).expanduser()


def resolve_kiroku_bin(configured: str = "") -> Optional[str]:
    cand = (configured or "").strip() or os.environ.get("KIROKU_BIN", "").strip() or "kiroku"
    if "/" in cand or "\\" in cand or cand.startswith("~"):
        p = expand_path(cand)
        if p.is_file() and os.access(p, os.X_OK):
            return str(p)
        return None
    found = shutil.which(cand)
    if found:
        return found
    for fallback in (
        Path.home() / ".local" / "bin" / "kiroku",
        Path.home() / "Kiroku" / "bin" / "kiroku",
        Path("/opt/homebrew/bin/kiroku"),
        Path("/usr/local/bin/kiroku"),
    ):
        if fallback.is_file() and os.access(fallback, os.X_OK):
            return str(fallback)
    return None


def resolve_socket_path(data_dir: Path) -> Path:
    # Rust daemon writes `.daemon_socket`; keep `.socket_path` as legacy fallback.
    for marker_name in (".daemon_socket", ".socket_path"):
        marker = data_dir / marker_name
        try:
            if marker.is_file():
                saved = marker.read_text(encoding="utf-8").strip()
                if saved:
                    p = Path(saved)
                    if p.exists():
                        return p
        except OSError:
            pass
    for name in ("chronicle.sock", "kiroku.sock"):
        cand = data_dir / name
        if cand.exists():
            return cand
    return data_dir / "chronicle.sock"


def _is_loopback_http_url(url: str) -> bool:
    parsed = urllib.parse.urlsplit(url)
    host = (parsed.hostname or "").strip().lower()
    if host in ("127.0.0.1", "localhost", "::1"):
        return True
    # Cover any IPv4 127.0.0.0/8 loopback address
    parts = host.split(".")
    if len(parts) == 4 and parts[0] == "127" and all(p.isdigit() and 0 <= int(p) <= 255 for p in parts):
        return True
    return False


def _normalize_http_target(url: str) -> str:
    parsed = urllib.parse.urlsplit(url)
    path = parsed.path or "/"
    if parsed.query:
        return f"{path}?{parsed.query}"
    return path


def _sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def _hmac_sha256_hex(key: str, msg: str) -> str:
    return hmac.new(key.strip().encode("utf-8"), msg.encode("utf-8"), hashlib.sha256).hexdigest()


class _NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        raise urllib.error.HTTPError(newurl, code, f"Refusing HTTP redirect ({code})", headers, fp)


class KirokuClient:
    """Thread-safe per-profile client talking directly to a Kiroku daemon (Unix socket, HMAC HTTP, or stdio)."""

    def __init__(
        self,
        *,
        data_dir: Path,
        agent_id: str,
        brief_budget: int = 16384,
        transport: str = "auto",
        kiroku_bin: str = "kiroku",
        http_url: str = "",
        http_token: str = "",
        thread_id: Optional[str] = None,
        timeout_secs: float = 15.0,
    ) -> None:
        self.data_dir = data_dir
        self.agent_id = agent_id
        self.brief_budget = max(2048, min(49152, int(brief_budget)))
        self.transport = (transport or "auto").strip().lower()
        self.kiroku_bin = kiroku_bin
        self.http_url = (http_url or "").strip()
        self.http_token = (http_token or "").strip()
        self.thread_id = thread_id
        self.timeout_secs = timeout_secs
        self._req_counter = 0

    def _next_id(self) -> int:
        self._req_counter += 1
        return self._req_counter

    def _effective_http_token(self) -> str:
        if self.http_token:
            return self.http_token
        env_tok = os.environ.get("KIROKU_HTTP_TOKEN", "").strip()
        if env_tok:
            return env_tok
        tok_file = self.data_dir / ".http_token"
        try:
            if tok_file.is_file():
                return tok_file.read_text(encoding="utf-8").strip()
        except OSError:
            pass
        return ""

    def _select_transport(self) -> str:
        if self.transport in ("unix", "http", "stdio"):
            return self.transport
        if self.http_url:
            return "http"
        if hasattr(socket, "AF_UNIX"):
            return "unix"
        return "stdio"

    def _can_connect_unix(self, sock_path: Path) -> bool:
        try:
            with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as probe:
                probe.settimeout(0.25)
                probe.connect(str(sock_path))
            return True
        except OSError:
            return False

    def _spawn_daemon_if_needed(self, *, force_respawn: bool = False) -> Optional[Path]:
        sock = resolve_socket_path(self.data_dir)
        if not force_respawn and sock.exists() and self._can_connect_unix(sock):
            return sock
        binary = resolve_kiroku_bin(self.kiroku_bin)
        if not binary:
            return None
        try:
            subprocess.Popen(
                [binary, "--data-dir", str(self.data_dir), "daemon"],
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                start_new_session=True,
                close_fds=True,
            )
        except OSError as exc:
            logger.debug("Kiroku daemon auto-spawn failed: %s", exc)
            return None
        deadline = time.monotonic() + 6.0
        while time.monotonic() < deadline:
            sock = resolve_socket_path(self.data_dir)
            if sock.exists() and self._can_connect_unix(sock):
                return sock
            time.sleep(0.08)
        return None

    def _call_unix(self, request: dict[str, Any]) -> dict[str, Any]:
        sock_path = resolve_socket_path(self.data_dir)
        if not sock_path.exists():
            spawned = self._spawn_daemon_if_needed()
            if spawned is None:
                raise KirokuClientError(f"Kiroku Unix socket not found at {sock_path}")
            sock_path = spawned

        envelope = {
            "default_agent_id": self.agent_id,
            "thread_id": self.thread_id,
            "request": request,
            "client_sig": None,
            "brief_budget": self.brief_budget,
        }
        payload = (json.dumps(envelope, separators=(",", ":")) + "\n").encode("utf-8")

        # Phase 1: connect (safe to respawn daemon & retry once on stale socket BEFORE sending).
        conn: Optional[socket.socket] = None
        last_connect_err: Optional[OSError] = None
        for attempt in range(2):
            s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            try:
                s.settimeout(self.timeout_secs)
                s.connect(str(sock_path))
                conn = s
                break
            except OSError as exc:
                s.close()
                last_connect_err = exc
                if attempt == 0 and isinstance(exc, (ConnectionRefusedError, FileNotFoundError)):
                    spawned = self._spawn_daemon_if_needed(force_respawn=True)
                    if spawned is not None:
                        sock_path = spawned
                        continue
                break
        if conn is None:
            raise KirokuClientError(f"Kiroku Unix socket connect error ({sock_path}): {last_connect_err}") from last_connect_err

        # Phase 2: send & receive (NEVER retry after sendall to avoid duplicating non-idempotent writes!).
        try:
            with conn:
                conn.sendall(payload)
                chunks: list[bytes] = []
                while True:
                    chunk = conn.recv(65536)
                    if not chunk:
                        break
                    chunks.append(chunk)
                    if b"\n" in chunk:
                        break
        except OSError as exc:
            raise KirokuClientError(f"Kiroku Unix socket I/O error ({sock_path}): {exc}") from exc

        raw = b"".join(chunks).split(b"\n", 1)[0].decode("utf-8", errors="replace").strip()
        if not raw:
            raise KirokuClientError("Empty reply from Kiroku daemon")
        reply = json.loads(raw)
        resp = reply.get("response")
        if not isinstance(resp, dict):
            raise KirokuClientError(f"Unexpected daemon reply: {raw[:200]}")
        return resp

    def _call_http(self, request: dict[str, Any]) -> dict[str, Any]:
        url = self.http_url or "http://127.0.0.1:47717/mcp"
        parsed_url = urllib.parse.urlsplit(url)
        scheme = (parsed_url.scheme or "").lower()
        if scheme not in ("http", "https"):
            raise KirokuClientError(f"Unsupported Kiroku HTTP URL scheme: {scheme!r}")
        if scheme == "http" and not _is_loopback_http_url(url):
            allow_insecure = os.environ.get("KIROKU_ALLOW_INSECURE_HTTP", "").strip().lower() in ("1", "true", "yes")
            if not allow_insecure:
                raise KirokuClientError(
                    f"Refusing cleartext http:// for non-loopback Kiroku URL ({url}); use https://, loopback, or set KIROKU_ALLOW_INSECURE_HTTP=1."
                )
        token = self._effective_http_token()
        if not token:
            raise KirokuClientError(
                f"Kiroku HTTP auth token not configured (set KIROKU_HTTP_TOKEN or ensure {self.data_dir / '.http_token'} exists)"
            )
        body = json.dumps(request, separators=(",", ":")).encode("utf-8")
        ts = int(time.time())
        nonce = uuid.uuid4().hex
        target = _normalize_http_target(url)
        agent_hdr = self.agent_id
        msg = f"{HMAC_REQ_DOMAIN}\n{ts}\n{nonce}\nPOST\n{target}\n{agent_hdr}\n{_sha256_hex(body)}"
        sig = _hmac_sha256_hex(token, msg)

        headers = {
            "Content-Type": "application/json",
            "Accept": "application/json",
            "Authorization": f"KirokuHMAC-SHA256 ts={ts},nonce={nonce},sig={sig}",
            "X-Kiroku-Agent-Id": agent_hdr,
            "X-Kiroku-Brief-Budget": str(self.brief_budget),
        }
        if self.thread_id:
            headers["X-Kiroku-Thread-Id"] = self.thread_id

        req = urllib.request.Request(url, data=body, headers=headers, method="POST")
        # Bypass ambient HTTP(S)_PROXY env vars and refuse redirects so HMAC traffic cannot be redirected or proxied.
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirectHandler())
        try:
            with opener.open(req, timeout=self.timeout_secs) as resp:
                status = int(resp.status)
                resp_body = resp.read()
                resp_mac = resp.headers.get(RESPONSE_AUTH_HEADER, "").strip()
        except urllib.error.HTTPError as exc:
            status = int(exc.code)
            resp_body = exc.read()
            resp_mac = exc.headers.get(RESPONSE_AUTH_HEADER, "").strip() if exc.headers else ""
            expected = _hmac_sha256_hex(token, f"{HMAC_RESP_DOMAIN}\n{nonce}\n{status}\n{_sha256_hex(resp_body)}")
            if not resp_mac or not hmac.compare_digest(resp_mac.lower(), expected.lower()):
                raise KirokuClientError(
                    f"Kiroku HTTP returned {status} without valid {RESPONSE_AUTH_HEADER} (body suppressed)"
                ) from exc
            raise KirokuClientError(
                f"Kiroku HTTP error {status}: {resp_body.decode('utf-8', errors='replace')[:300]}"
            ) from exc
        except (urllib.error.URLError, OSError) as exc:
            raise KirokuClientError(f"Kiroku HTTP connection failed ({url}): {exc}") from exc

        expected = _hmac_sha256_hex(token, f"{HMAC_RESP_DOMAIN}\n{nonce}\n{status}\n{_sha256_hex(resp_body)}")
        if not resp_mac or not hmac.compare_digest(resp_mac.lower(), expected.lower()):
            raise KirokuClientError(f"Kiroku HTTP response failed {RESPONSE_AUTH_HEADER} mutual verification")

        return json.loads(resp_body.decode("utf-8"))

    def _call_stdio(self, request: dict[str, Any]) -> dict[str, Any]:
        binary = resolve_kiroku_bin(self.kiroku_bin)
        if not binary:
            raise KirokuClientError(f"Kiroku binary not found: {self.kiroku_bin!r}")
        env = os.environ.copy()
        env["KIROKU_DATA_DIR"] = str(self.data_dir)
        env["KIROKU_AGENT_ID"] = self.agent_id
        env["KIROKU_BRIEF_BUDGET"] = str(self.brief_budget)
        if self.thread_id:
            env["KIROKU_THREAD_ID"] = self.thread_id
        init_req = {
            "jsonrpc": "2.0",
            "id": 0,
            "method": "initialize",
            "params": {
                "protocolVersion": "2024-11-05",
                "capabilities": {},
                "clientInfo": {"name": "hermes-kiroku-plugin", "version": "1.0.0"},
            },
        }
        stdin_data = json.dumps(init_req) + "\n" + json.dumps(request) + "\n"
        try:
            proc = subprocess.run(
                [binary, "mcp"],
                input=stdin_data,
                capture_output=True,
                text=True,
                env=env,
                timeout=self.timeout_secs,
                check=False,
            )
        except (OSError, subprocess.SubprocessError) as exc:
            raise KirokuClientError(f"Kiroku stdio invocation failed: {exc}") from exc
        req_id = request.get("id")
        for line in proc.stdout.splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
            except ValueError:
                continue
            if obj.get("id") == req_id:
                return obj
        stderr_hint = (proc.stderr or "").strip()[:240]
        raise KirokuClientError(f"No JSON-RPC reply from `kiroku mcp` (exit={proc.returncode}): {stderr_hint}")

    def rpc(self, method: str, params: Optional[dict[str, Any]] = None) -> Any:
        request = {
            "jsonrpc": "2.0",
            "id": self._next_id(),
            "method": method,
            "params": params or {},
        }
        mode = self._select_transport()
        if mode == "unix":
            resp = self._call_unix(request)
        elif mode == "http":
            resp = self._call_http(request)
        else:
            resp = self._call_stdio(request)

        if "error" in resp and resp["error"] is not None:
            err = resp["error"]
            msg = err.get("message", str(err)) if isinstance(err, dict) else str(err)
            raise KirokuClientError(msg)
        return resp.get("result")

    def list_tools(self) -> list[dict[str, Any]]:
        result = self.rpc("tools/list", {})
        tools = result.get("tools", []) if isinstance(result, dict) else []
        return [t for t in tools if isinstance(t, dict) and t.get("name")]

    def call_tool(self, name: str, arguments: dict[str, Any]) -> str:
        result = self.rpc("tools/call", {"name": name, "arguments": arguments})
        if not isinstance(result, dict):
            return json.dumps(result)
        content = result.get("content")
        if isinstance(content, list):
            texts = [
                item.get("text", "")
                for item in content
                if isinstance(item, dict) and item.get("type") == "text"
            ]
            joined = "\n".join(t for t in texts if t)
            if result.get("isError"):
                raise KirokuClientError(joined or f"Kiroku tool {name} returned an error")
            return joined
        return json.dumps(result)

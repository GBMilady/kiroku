# Kiroku Chronicle (Desktop — #45)

Native Rust desktop companion app for **Kiroku** built on **Tauri v2** with a zero-dependency vanilla HTML/CSS/ESM + `<canvas>` + `<svg>` frontend (zero Node/npm runtime or build dependencies).

See [Issue #45](https://github.com/GBMilady/kiroku/issues/45) (and [RFC #18](https://github.com/GBMilady/kiroku/issues/18)) for the full architecture, security model, and roadmap.

## Run Locally

```bash
cargo run --manifest-path desktop/Cargo.toml -p kiroku-desktop --release
```

### Environment Overrides

- **`KIROKU_DATA_DIR=/path/to/data`** — Works for **both fresh and existing** stores (selects `kiroku.db` [default for new CLI stores] or legacy existing-file alias `chronicle.db` inside that directory; `NEON_CHRONICLE_DATA_DIR` also accepted). For GUI launches (Dock / Finder / Start Menu) without shell env vars, use **LOCATE EXISTING STORE** on the First-Time Setup splash to persist `preferred_data_dir` in your OS config dir (`desktop_prefs.json`).
- **`KIROKU_DESKTOP_DB=/path/to/kiroku.db`** — Overrides directly to an **existing** SQLite DB file only (ignored if the file does not exist; accepts legacy `chronicle.db` paths too).
- **`KIROKU_BIN=/path/to/kiroku`** — Overrides the `kiroku` server binary used for daemon spawn, `verify`, and `sync-harnesses` in development builds (ignored in packaged release builds when a bundled sidecar is present).

### Architecture (Zero-SQLite Daemon-Owned RPC v3)

- **Zero direct SQLite access in the UI:** `desktop-data` never opens `chronicle.db` directly. Every chronicle read and live event flows strictly over the shared `kiroku` daemon's peer-credential-verified Unix socket or authenticated loopback Streamable HTTP RPC (`protocol_version = 3`, 21 `chronicle/*` methods, live `daemon/subscribe` socket/SSE push).
- **Control-plane writes only:** `06 SETTINGS`, `04 DREAMING`, and the Setup Wizard write `config.toml` atomically (`toml_edit`, SHA-256 optimistic lock, `0600` backup + rename) and delegate setup/verify/backup/harness actions to the bundled sidecar or standalone `kiroku` binary. Theme preference (`dark` / `light` / `system`) is persisted in `<data_dir>/.desktop_prefs.json` and webview `localStorage`.
- **Build Channels & Release Gating:** Set `KIROKU_BUILD_CHANNEL=release|beta|nightly|dev` at compile time (or `KIROKU_OFFICIAL_RELEASE=1` for `release`; `-beta`/`-nightly` Cargo versions auto-detect their channel). Internal preview/debug helpers (`debug_tools`) are compiled to `false` on every `--release`, `release`, `beta`, and `nightly` build and are only active in local Cargo debug builds on the `dev` channel.

## Build Local Bundles

Stage the `kiroku` sidecar first, then build with Tauri's bundle config (`externalBin`):

```bash
desktop/scripts/stage-sidecar.sh
cd desktop/kiroku-desktop && cargo tauri build --config tauri.bundle.conf.json
```

Pass `--from /path/to/kiroku` or `--target <rust-triple>` to `stage-sidecar.sh` to reuse an existing binary or cross-stage a target.

## Cross-Platform Prerequisites & Notes

- **Embedded Fonts (Zero CDN):** Variable WOFF2 builds of **JetBrains Mono** and **Inter** (SIL OFL 1.1; see `kiroku-desktop/frontend/fonts/LICENSES.txt`) are bundled directly into the app binary for consistent typography across macOS, Windows, and Linux, with native CJK fallbacks (`Hiragino Kaku Gothic ProN`, `Yu Gothic UI`, `Noto Sans CJK JP`) for `記録`.
- **Instant-Reveal Window & Monitor Clamping:** The window starts hidden (`visible: false`), waits for embedded fonts and Frame 1 of the 3D startup canvas, then reveals cleanly with native dark/light titlebar synchronization. Minimum and launch window bounds adapt automatically to the active monitor's logical work area so smaller 1080p@125%/150% displays never clip the bottom navigation bar.
- **macOS (`11.0+`):** Open the `.dmg` and drag `Kiroku Chronicle.app` into `/Applications` first; unsigned `v1.5.0` builds require clearing Gatekeeper quarantine once: `xattr -cr "/Applications/Kiroku Chronicle.app"`.
- **Linux (Build & Runtime):**
  - Build deps (Debian/Ubuntu): `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `libxdo-dev`, `librsvg2-dev`, `libssl-dev`, `build-essential`, `curl`, `wget`, `file`.
  - `.AppImage` runtime: `libfuse2` (on distros without FUSE 2 installed by default).
  - **WebKitGTK + NVIDIA / Wayland:** WebKitGTK 2.42+ can render blank or corrupted GPU surfaces under proprietary NVIDIA drivers on Wayland. On Linux, `kiroku-desktop` automatically sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` at startup when both Wayland and `/proc/driver/nvidia/version` are detected and the variable is unset. Override explicitly in your environment (e.g. `WEBKIT_DISABLE_DMABUF_RENDERER=0` to force DMA-BUF, or `WEBKIT_DISABLE_DMABUF_RENDERER=1` on other drivers if needed).
- **Windows:** Requires the **WebView2** runtime (Tauri bundle config embeds the silent bootstrapper). On unsigned NSIS `-setup.exe` installers, click **More info → Run anyway** on SmartScreen. Native Windows always binds an automatic loopback-only local IPC listener (`<data_dir>/.ipc_addr`, mutually authenticated with `KirokuHMAC-SHA256`) independent of `[http].bind`, so local Chronicle Desktop and `kiroku mcp` keep working even when `[http]` is disabled or bound to a Tailscale CGNAT address.

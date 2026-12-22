# Kiroku Chronicle (Desktop — RFC #18)

Native Rust desktop companion app for **Kiroku** built on **Tauri v2** with a zero-dependency vanilla HTML/CSS/ESM + `<canvas>` + `<svg>` frontend (zero Node/npm runtime or build dependencies).

See [RFC #18](https://github.com/GBMilady/kiroku/issues/18) for the full architecture, security model, and phased roadmap.

## Run Locally

```bash
cargo run --manifest-path desktop/Cargo.toml -p kiroku-desktop --release
```

Override the SQLite path with `KIROKU_DESKTOP_DB=/path/to/chronicle.db`.

- **Sealed memory is strictly read-only:** `DesktopStore::conn` always opens `chronicle.db` with `SQLITE_OPEN_READ_ONLY`.
- **Control-plane writes only:** `06 SETTINGS`, `04 DREAMING`, and the Setup Wizard write `config.toml` atomically (`toml_edit`, SHA-256 optimistic lock, `0600` backup + rename) and delegate setup/verify/backup/harness actions to the bundled or standalone `kiroku` server binary. Theme preference (`dark` / `light`) is stored in webview `localStorage`.
- **Build Channels & Release Gating:** Set `KIROKU_BUILD_CHANNEL=release|beta|nightly|dev` at compile time (or `KIROKU_OFFICIAL_RELEASE=1` for `release`; `-beta`/`-nightly` Cargo versions auto-detect their channel). Internal preview/debug helpers (`debug_tools`) are compiled to `false` on every `--release`, `release`, `beta`, and `nightly` build and are only active in local Cargo debug builds on the `dev` channel.

## Cross-Platform Notes (macOS, Windows, Linux)

- **Embedded Fonts (Zero CDN):** Variable WOFF2 builds of **JetBrains Mono** and **Inter** (SIL OFL 1.1; see `kiroku-desktop/frontend/fonts/LICENSES.txt`) are bundled directly into the app binary for consistent typography across macOS, Windows, and Linux, with native CJK fallbacks (`Hiragino Kaku Gothic ProN`, `Yu Gothic UI`, `Noto Sans CJK JP`) for `記録`.
- **Instant-Reveal Window & Monitor Clamping:** The window starts hidden (`visible: false`), waits for embedded fonts and Frame 1 of the 3D startup canvas, then reveals cleanly with native dark/light titlebar synchronization. Minimum and launch window bounds adapt automatically to the active monitor's logical work area so smaller 1080p@125%/150% displays never clip the bottom navigation bar.
- **Linux (WebKitGTK + NVIDIA / Wayland):** WebKitGTK 2.42+ can render blank or corrupted GPU surfaces under proprietary NVIDIA drivers on Wayland. On Linux, `kiroku-desktop` automatically sets `WEBKIT_DISABLE_DMABUF_RENDERER=1` at startup when both Wayland and `/proc/driver/nvidia/version` are detected and the variable is unset. Override explicitly in your environment (e.g. `WEBKIT_DISABLE_DMABUF_RENDERER=0` to force DMA-BUF, or `WEBKIT_DISABLE_DMABUF_RENDERER=1` on other drivers if needed).

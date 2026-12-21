# Kiroku Desktop (Prototype — RFC #18)

Native Rust desktop companion app for **Kiroku** built on **Tauri v2** with a zero-dependency vanilla HTML/CSS/ESM + `<canvas>` + `<svg>` frontend (zero Node/npm runtime or build dependencies).

See [RFC #18](https://github.com/GBMilady/kiroku/issues/18) for the full architecture, security model, and phased roadmap.

## Run Locally (Read-Only Against Live Chronicle)

```bash
cargo run --manifest-path desktop/Cargo.toml -p kiroku-desktop --release
```

Override the SQLite path with `KIROKU_DESKTOP_DB=/path/to/chronicle.db`. The prototype opens `chronicle.db` strictly with `SQLITE_OPEN_READ_ONLY` and never writes to disk.

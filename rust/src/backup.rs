//! WAL-safe 3-2-1 backup, fail-forward mount/IO isolation, parallel transcript replay mirrors, offsite git vault & verified restore.

use std::collections::{BTreeMap, HashSet};
#[cfg(unix)]
use std::ffi::CString;
use std::fs::{self, File};
use std::io::{self, Read, Write};
#[cfg(unix)]
use std::os::unix::ffi::OsStrExt;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use chrono::{Datelike, NaiveDateTime, Utc};
use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use rusqlite::{Connection, OpenFlags, backup::Backup};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::config::ChronicleConfig;
use crate::extractor::extract_all_harnesses;
use crate::storage::{ChronicleStore, VALID_SCOPES, now_utc_iso};

fn utc_stamp() -> String {
    Utc::now().format("%Y%m%dT%H%M%SZ").to_string()
}

fn sha256_file(path: &Path) -> Result<String> {
    let mut fh = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = fh.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn gzip_file(src: &Path, dst: &Path) -> Result<u64> {
    let mut f_in = File::open(src)?;
    let f_out = File::create(dst)?;
    let mut enc = GzEncoder::new(f_out, Compression::default());
    io::copy(&mut f_in, &mut enc)?;
    enc.finish()?;
    Ok(dst.metadata()?.len())
}

fn zstd_file(src: &Path, dst: &Path) -> Result<u64> {
    let mut f_in = File::open(src)?;
    let f_out = File::create(dst)?;
    let mut enc = zstd::stream::Encoder::new(f_out, 3)?;
    io::copy(&mut f_in, &mut enc)?;
    enc.finish()?;
    Ok(dst.metadata()?.len())
}

fn unzstd_file(src: &Path, dst: &Path) -> Result<u64> {
    let f_in = File::open(src)?;
    let mut dec = zstd::stream::Decoder::new(f_in)?;
    let mut f_out = File::create(dst)?;
    io::copy(&mut dec, &mut f_out)?;
    Ok(dst.metadata()?.len())
}

fn compress_db_file(src: &Path, dst: &Path, use_zstd: bool) -> Result<u64> {
    if use_zstd {
        zstd_file(src, dst)
    } else {
        gzip_file(src, dst)
    }
}

fn gunzip_file(src: &Path, dst: &Path) -> Result<u64> {
    let f_in = File::open(src)?;
    let mut dec = GzDecoder::new(f_in);
    let mut f_out = File::create(dst)?;
    io::copy(&mut dec, &mut f_out)?;
    Ok(dst.metadata()?.len())
}

/// Return the external mount root prefix for macOS (`/Volumes/<vol>`) or Linux (`/mnt/<vol>`, `/media/<user>/<vol>`, `/run/media/<user>/<vol>`).
fn external_mount_root(dest: &Path) -> Option<(PathBuf, PathBuf)> {
    let parts: Vec<String> = dest
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_string())
        .collect();
    if parts.first().map(String::as_str) != Some("/") {
        return None;
    }
    match parts.get(1).map(String::as_str) {
        Some("Volumes") | Some("mnt") if parts.len() >= 3 => {
            let parent = PathBuf::from(format!("/{}", parts[1]));
            let root = parent.join(&parts[2]);
            Some((parent, root))
        }
        Some("media") if parts.len() >= 4 => {
            let parent = PathBuf::from("/media").join(&parts[2]);
            let root = parent.join(&parts[3]);
            Some((parent, root))
        }
        Some("run") if parts.get(2).map(String::as_str) == Some("media") && parts.len() >= 5 => {
            let parent = PathBuf::from("/run/media").join(&parts[3]);
            let root = parent.join(&parts[4]);
            Some((parent, root))
        }
        _ => None,
    }
}

pub fn is_external_mount_path(dest: &Path) -> bool {
    external_mount_root(dest).is_some()
}

/// Cross-platform mount check (macOS `/Volumes/<vol>`, Linux `/mnt/<vol>`, `/media/<user>/<vol>`):
/// verifies the target volume is a real mounted writable filesystem (different `st_dev` than parent).
#[cfg(unix)]
pub fn is_mount_available(dest: &Path) -> bool {
    if let Some((parent, vol_root)) = external_mount_root(dest) {
        let Ok(vol_meta) = fs::metadata(&vol_root) else {
            return false;
        };
        let Ok(parent_meta) = fs::metadata(&parent) else {
            return false;
        };
        if !vol_meta.is_dir() || vol_meta.dev() == parent_meta.dev() {
            return false;
        }
        if let Ok(cstr) = CString::new(vol_root.as_os_str().as_bytes()) {
            return unsafe { libc::access(cstr.as_ptr(), libc::W_OK) == 0 };
        }
        return false;
    }
    true
}

#[cfg(not(unix))]
pub fn is_mount_available(dest: &Path) -> bool {
    let s = dest.to_string_lossy();
    if s.starts_with("/Volumes/") || s.starts_with("/mnt/") || s.starts_with("/media/") {
        return dest.exists() || dest.parent().map(|p| p.exists()).unwrap_or(false);
    }
    if let Some(root) = dest.ancestors().last() {
        return root.exists();
    }
    true
}

fn sync_state_path(config: &ChronicleConfig) -> PathBuf {
    config.data_dir.join("backups").join("sync_state.json")
}

pub fn load_sync_state(config: &ChronicleConfig) -> Value {
    let fp = sync_state_path(config);
    if let Ok(txt) = fs::read_to_string(&fp)
        && let Ok(mut v) = serde_json::from_str::<Value>(&txt)
        && let Some(obj) = v.as_object_mut()
    {
        for key in ["chronicle", "transcript_replays", "offsite_vault"] {
            if !obj.get(key).map(Value::is_object).unwrap_or(false) {
                obj.insert(key.into(), json!({}));
            }
        }
        return v;
    }
    json!({
        "chronicle": {},
        "transcript_replays": {},
        "offsite_vault": {},
    })
}

fn save_sync_state(config: &ChronicleConfig, state: &Value) -> Result<()> {
    let fp = sync_state_path(config);
    if let Some(p) = fp.parent() {
        fs::create_dir_all(p)?;
    }
    let tmp = fp.with_file_name(format!(".sync_state.json.tmp.{}", std::process::id()));
    fs::write(&tmp, serde_json::to_string_pretty(state)?)?;
    fs::rename(&tmp, &fp)?;
    Ok(())
}

#[cfg(unix)]
fn set_file_mtime(dst: &Path, src_meta: &fs::Metadata) {
    let Ok(cstr) = CString::new(dst.as_os_str().as_bytes()) else {
        return;
    };
    let times = [
        libc::timespec {
            tv_sec: src_meta.atime(),
            tv_nsec: src_meta.atime_nsec(),
        },
        libc::timespec {
            tv_sec: src_meta.mtime(),
            tv_nsec: src_meta.mtime_nsec(),
        },
    ];
    unsafe {
        libc::utimensat(libc::AT_FDCWD, cstr.as_ptr(), times.as_ptr(), 0);
    }
}

#[cfg(not(unix))]
fn set_file_mtime(_dst: &Path, _src_meta: &fs::Metadata) {}

/// Recursively tighten permissions under `root` (`0o700` for dirs, `0o600` for regular files)
/// on Unix while skipping symlinks and `.git` internals. No-op on non-Unix platforms.
#[cfg(unix)]
fn restrict_tree_permissions(root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = fs::symlink_metadata(root) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    if meta.is_file() {
        let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o600));
        return;
    }
    if !meta.is_dir() {
        return;
    }
    if root.file_name().and_then(|s| s.to_str()) == Some(".git") {
        return;
    }
    let _ = fs::set_permissions(root, fs::Permissions::from_mode(0o700));
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.file_name().and_then(|s| s.to_str()) == Some(".git") {
            continue;
        }
        restrict_tree_permissions(&p);
    }
}

#[cfg(not(unix))]
fn restrict_tree_permissions(_root: &Path) {}

/// Return true if `remote_url` uses cleartext `http://` targeting a non-loopback host.
fn is_cleartext_non_loopback_http_url(remote_url: &str) -> bool {
    let lower = remote_url.trim().to_ascii_lowercase();
    let Some(rest) = lower.strip_prefix("http://") else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port == "[::1]" || host_port.starts_with("[::1]:") {
        return false;
    }
    let host = host_port.split(':').next().unwrap_or("");
    !matches!(host, "127.0.0.1" | "localhost")
}

fn atomic_copy(src: &Path, dst: &Path) -> Result<()> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)?;
    }
    let fname = dst.file_name().and_then(|s| s.to_str()).unwrap_or("file");
    let tmp = dst.with_file_name(format!(".{fname}.tmp.{}", std::process::id()));
    let copy_res = (|| -> Result<()> {
        fs::copy(src, &tmp)?;
        if let Ok(m) = fs::metadata(src) {
            set_file_mtime(&tmp, &m);
        }
        fs::rename(&tmp, dst)?;
        Ok(())
    })();
    if copy_res.is_err() && tmp.exists() {
        let _ = fs::remove_file(&tmp);
    }
    copy_res
}

fn copy_if_changed(src: &Path, dst: &Path) -> Result<bool> {
    let src_m = fs::metadata(src)?;
    if let Ok(dst_m) = fs::metadata(dst)
        && dst_m.len() == src_m.len()
        && dst_m.modified().ok() == src_m.modified().ok()
    {
        return Ok(false);
    }
    atomic_copy(src, dst)?;
    Ok(true)
}

pub fn sqlite_online_backup(src_db: &Path, dst_db: &Path) -> Result<Value> {
    if !src_db.exists() {
        return Err(anyhow!("Source SQLite DB not found: {}", src_db.display()));
    }
    if let Some(parent) = dst_db.parent() {
        fs::create_dir_all(parent)?;
    }
    if dst_db.exists() {
        let _ = fs::remove_file(dst_db);
    }
    let src_conn = Connection::open_with_flags(
        src_db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    src_conn.busy_timeout(Duration::from_secs(15))?;
    let mut dst_conn = Connection::open(dst_db)?;
    dst_conn.busy_timeout(Duration::from_secs(15))?;
    {
        // Step -1 copies the entire DB in ONE WAL read-snapshot pass so steady concurrent writers
        // never restart the backup from page 1 and starve restore/backup!
        let bk = Backup::new(&src_conn, &mut dst_conn)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match bk.step(-1)? {
                rusqlite::backup::StepResult::Done => break,
                rusqlite::backup::StepResult::Busy | rusqlite::backup::StepResult::Locked => {
                    if std::time::Instant::now() >= deadline {
                        return Err(anyhow!("SQLite online backup timed out waiting for lock"));
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                rusqlite::backup::StepResult::More => continue,
                _ => break,
            }
        }
    }
    let integ: String = dst_conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integ != "ok" {
        return Err(anyhow!("Snapshot integrity_check failed: {integ}"));
    }
    let mut tables = HashSet::new();
    {
        let mut stmt = dst_conn.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
        for r in stmt.query_map([], |r| r.get::<_, String>(0))?.flatten() {
            tables.insert(r);
        }
    }
    let mut counts = Map::new();
    for tbl in [
        "episodes",
        "chapters",
        "facts",
        "raw_index",
        "embeddings",
        "amendment_history",
    ] {
        if tables.contains(tbl) {
            let c: i64 =
                dst_conn.query_row(&format!("SELECT COUNT(*) FROM {tbl}"), [], |r| r.get(0))?;
            counts.insert(tbl.to_string(), json!(c));
        }
    }
    drop(dst_conn);
    drop(src_conn);
    Ok(json!({
        "integrity_check": "ok",
        "size_bytes": dst_db.metadata()?.len(),
        "counts": counts,
    }))
}

fn online_backup_atomic(src_db: &Path, dst_db: &Path) -> Result<Value> {
    if let Some(parent) = dst_db.parent() {
        fs::create_dir_all(parent)?;
    }
    let fname = dst_db.file_name().and_then(|s| s.to_str()).unwrap_or("db");
    let tmp = dst_db.with_file_name(format!(".{fname}.tmp.{}", std::process::id()));
    let res = sqlite_online_backup(src_db, &tmp);
    match res {
        Ok(info) => {
            fs::rename(&tmp, dst_db)?;
            Ok(info)
        }
        Err(e) => {
            let _ = fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn make_slim_db(full_db: &Path, slim_db: &Path) -> Result<u64> {
    fs::copy(full_db, slim_db)?;
    let conn = Connection::open(slim_db)?;
    let mut tables = HashSet::new();
    {
        let mut stmt = conn.prepare("SELECT name FROM sqlite_master WHERE type='table'")?;
        for r in stmt.query_map([], |r| r.get::<_, String>(0))?.flatten() {
            tables.insert(r);
        }
    }
    for tbl in [
        "embeddings",
        "episodes_fts",
        "chapters_fts",
        "facts_fts",
        "raw_index_fts",
    ] {
        if tables.contains(tbl) {
            if tbl == "raw_index_fts" {
                let sql: Option<String> = conn
                    .query_row(
                        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'raw_index_fts'",
                        [],
                        |r| r.get(0),
                    )
                    .ok();
                if sql.as_deref().is_some_and(|s| s.contains("content=''")) {
                    conn.execute(
                        "INSERT INTO raw_index_fts(raw_index_fts) VALUES('delete-all')",
                        [],
                    )?;
                } else {
                    conn.execute("DELETE FROM raw_index_fts", [])?;
                }
            } else {
                conn.execute(&format!("DELETE FROM {tbl}"), [])?;
            }
        }
    }
    conn.execute_batch("VACUUM;")?;
    let integ: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
    if integ != "ok" {
        return Err(anyhow!("Slim snapshot integrity_check failed: {integ}"));
    }
    drop(conn);
    Ok(slim_db.metadata()?.len())
}

fn tar_markdown(md_dir: &Path, dst_tgz: &Path) -> Result<u64> {
    let f = File::create(dst_tgz)?;
    let enc = GzEncoder::new(f, Compression::default());
    let mut ar = tar::Builder::new(enc);
    if md_dir.exists() {
        ar.append_dir_all("markdown", md_dir)?;
    }
    let enc = ar.into_inner()?;
    enc.finish()?;
    Ok(dst_tgz.metadata()?.len())
}

fn prune_snapshots(chron_root: &Path, keep_daily: usize, keep_weekly: usize) -> Vec<String> {
    let Ok(entries) = fs::read_dir(chron_root) else {
        return Vec::new();
    };
    let mut snaps: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.join("manifest.json").exists())
        .collect();
    snaps.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    if snaps.is_empty() {
        return Vec::new();
    }

    // Calendar-day retention: keep all intra-day snapshots from the newest day,
    // plus the newest snapshot for each of the `keep_daily` most recent calendar days,
    // plus the newest snapshot for `keep_weekly` distinct older ISO weeks.
    let newest_day = snaps
        .first()
        .and_then(|p| p.file_name())
        .and_then(|s| s.to_str())
        .and_then(|n| n.get(..8))
        .map(str::to_string);

    let mut keep_set: HashSet<PathBuf> = HashSet::new();
    let mut days_kept: HashSet<String> = HashSet::new();
    let mut weeks_kept: HashSet<(i32, u32)> = HashSet::new();
    let daily_cap = keep_daily.max(1);

    for p in &snaps {
        let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
            keep_set.insert(p.clone());
            continue;
        };
        if let (Some(ts_part), Some(day_key)) = (name.get(..16), name.get(..8))
            && let Ok(dt) = NaiveDateTime::parse_from_str(ts_part, "%Y%m%dT%H%M%SZ")
        {
            if newest_day.as_deref() == Some(day_key) {
                keep_set.insert(p.clone());
                days_kept.insert(day_key.to_string());
                continue;
            }
            if days_kept.len() < daily_cap && days_kept.insert(day_key.to_string()) {
                keep_set.insert(p.clone());
                continue;
            }
            let iso = dt.iso_week();
            if weeks_kept.len() < keep_weekly && weeks_kept.insert((iso.year(), iso.week())) {
                keep_set.insert(p.clone());
            }
        } else {
            keep_set.insert(p.clone());
        }
    }

    let mut pruned = Vec::new();
    for p in snaps {
        if !keep_set.contains(&p)
            && fs::remove_dir_all(&p).is_ok()
            && let Some(n) = p.file_name().and_then(|s| s.to_str())
        {
            pruned.push(n.to_string());
        }
    }
    pruned
}

fn atomic_write_json(path: &Path, val: &Value) -> Result<()> {
    let pretty = serde_json::to_string_pretty(val)?;
    let fname = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("manifest.json");
    let tmp = path.with_file_name(format!(".{fname}.tmp.{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(pretty.as_bytes())?;
        f.sync_all()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Demote older kept snapshots beyond the newest `keep_full_snapshots` from full DB (`chronicle.db.*`)
/// to lossless slim-only (`chronicle-slim.db.*`) (Issue #37).
///
/// - If a slim archive already exists in the snapshot dir, verifies its SHA-256 against
///   `manifest.json` BEFORE removing the full archive (refuses to delete full if slim is corrupt).
/// - If no slim archive exists yet (e.g. default `include_slim = false` or pre-v1.4.11 snapshots),
///   lazily converts the full archive into a verified slim archive on the fly, atomically updates
///   `manifest.json` (`tmp + sync_all + rename`), and ONLY THEN removes `chronicle.db.*`.
fn demote_older_full_snapshots(
    chron_root: &Path,
    keep_full_snapshots: i32,
    use_zstd: bool,
) -> Vec<String> {
    if keep_full_snapshots < 0 {
        return Vec::new();
    }
    let keep_n = keep_full_snapshots as usize;
    let Ok(entries) = fs::read_dir(chron_root) else {
        return Vec::new();
    };
    let mut snaps: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name.starts_with('.') {
                return false;
            }
            fs::symlink_metadata(p)
                .map(|m| !m.file_type().is_symlink() && m.is_dir())
                .unwrap_or(false)
                && p.join("manifest.json").is_file()
        })
        .collect();
    snaps.sort_by(|a, b| b.file_name().cmp(&a.file_name()));

    let mut demoted = Vec::new();
    for snap in snaps.into_iter().skip(keep_n) {
        let full_path = if snap.join("chronicle.db.zst").is_file() {
            Some(snap.join("chronicle.db.zst"))
        } else if snap.join("chronicle.db.gz").is_file() {
            Some(snap.join("chronicle.db.gz"))
        } else {
            None
        };
        let Some(full_p) = full_path else {
            continue;
        };

        let mpath = snap.join("manifest.json");
        let Ok(raw_manifest) = fs::read_to_string(&mpath) else {
            continue;
        };
        let Ok(mut manifest) = serde_json::from_str::<Value>(&raw_manifest) else {
            continue;
        };

        // Case A: A slim archive already exists — verify its SHA-256 against manifest.json!
        let existing_slim = if snap.join("chronicle-slim.db.zst").is_file() {
            Some(("chronicle-slim.db.zst", snap.join("chronicle-slim.db.zst")))
        } else if snap.join("chronicle-slim.db.gz").is_file() {
            Some(("chronicle-slim.db.gz", snap.join("chronicle-slim.db.gz")))
        } else {
            None
        };

        let slim_verified = if let Some((slim_name, ref slim_p)) = existing_slim {
            let expected_sha = manifest["artifacts"][slim_name]["sha256"].as_str();
            let actual_sha = sha256_file(slim_p).ok();
            match (expected_sha, actual_sha.as_deref()) {
                (Some(exp), Some(act)) if !exp.is_empty() && exp == act => true,
                _ => false,
            }
        } else {
            // Case B: Lazy full -> verified slim conversion on the fly!
            let ext = if use_zstd { "zst" } else { "gz" };
            let slim_name = format!("chronicle-slim.db.{ext}");
            let slim_dest = snap.join(&slim_name);
            let convert_res: Result<(u64, String, u64)> = (|| {
                let td = tempfile::Builder::new()
                    .prefix(".kiroku-demote-")
                    .tempdir_in(chron_root)?;
                let raw_db = td.path().join("full.db");
                match full_p.extension().and_then(|s| s.to_str()) {
                    Some("zst") => unzstd_file(&full_p, &raw_db)?,
                    Some("gz") => gunzip_file(&full_p, &raw_db)?,
                    _ => anyhow::bail!("unsupported full archive extension"),
                };
                let slim_db = td.path().join("chronicle-slim.db");
                let slim_uncomp = make_slim_db(&raw_db, &slim_db)?;
                let slim_tmp = snap.join(format!(".{slim_name}.tmp.{}", std::process::id()));
                let sz = compress_db_file(&slim_db, &slim_tmp, use_zstd)?;
                let sha = sha256_file(&slim_tmp)?;
                fs::rename(&slim_tmp, &slim_dest)?;
                // Verify post-rename file SHA-256 matches before recording in manifest
                let post_sha = sha256_file(&slim_dest)?;
                if post_sha != sha {
                    let _ = fs::remove_file(&slim_dest);
                    anyhow::bail!("slim archive SHA-256 mismatch after rename");
                }
                Ok((sz, sha, slim_uncomp))
            })();
            match convert_res {
                Ok((sz, sha, slim_uncomp)) => {
                    if let Some(arts) = manifest.get_mut("artifacts").and_then(Value::as_object_mut)
                    {
                        arts.insert(
                            slim_name,
                            json!({
                                "size_bytes": sz,
                                "sha256": sha,
                                "uncompressed_bytes": slim_uncomp,
                            }),
                        );
                    }
                    true
                }
                Err(_) => false,
            }
        };

        if !slim_verified {
            continue;
        }

        // Update manifest.json atomically FIRST, then remove full archive so any mid-flight
        // crash still leaves a consistent, verified restorable snapshot!
        if let Some(arts) = manifest.get_mut("artifacts").and_then(Value::as_object_mut) {
            arts.remove("chronicle.db.zst");
            arts.remove("chronicle.db.gz");
        }
        if let Some(obj) = manifest.as_object_mut() {
            obj.insert("tiered_to_slim".into(), json!(true));
        }
        if atomic_write_json(&mpath, &manifest).is_err() {
            continue;
        }

        let mut removed_any = false;
        for fname in ["chronicle.db.zst", "chronicle.db.gz"] {
            let p = snap.join(fname);
            if p.is_file() && fs::remove_file(&p).is_ok() {
                removed_any = true;
            }
        }
        if removed_any && let Some(name) = snap.file_name().and_then(|s| s.to_str()) {
            demoted.push(name.to_string());
        }
    }
    demoted
}

/// Incrementally mirror permanent ONNX model + libonnxruntime.dylib onto external backup volumes
/// so bare-metal DR is 100% self-contained with zero Python dependency.
fn mirror_runtime_assets(config: &ChronicleConfig, dest_root: &Path) -> Result<usize> {
    let mut copied = 0usize;
    let assets_root = dest_root.join("runtime-assets");
    let model_dir = config.models_dir();
    let model_sub = format!(
        "models/{}",
        model_dir
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("bge-base-en-v1.5-onnx-int8")
    );
    for (src_dir, sub_name) in [
        (model_dir, model_sub.as_str()),
        (config.data_dir.join("lib"), "lib"),
    ] {
        if !src_dir.is_dir() {
            continue;
        }
        let dst_dir = assets_root.join(sub_name);
        fs::create_dir_all(&dst_dir)?;
        for entry in fs::read_dir(&src_dir)?.flatten() {
            let p = entry.path();
            if !p.is_file() {
                continue;
            }
            let dst = dst_dir.join(entry.file_name());
            let src_meta = fs::metadata(&p)?;
            if let Ok(dst_meta) = fs::metadata(&dst)
                && dst_meta.len() == src_meta.len()
            {
                continue;
            }
            let tmp = dst_dir.join(format!(
                ".{}.tmp.{}",
                entry.file_name().to_string_lossy(),
                std::process::id()
            ));
            fs::copy(&p, &tmp)?;
            fs::rename(&tmp, &dst)?;
            copied += 1;
        }
    }
    Ok(copied)
}

fn catchup_chronicle_snapshots(
    local_root: &Path,
    dest_root: &Path,
    current_stamp: &str,
    keep_daily: usize,
) -> Result<Vec<String>> {
    if !local_root.exists() {
        return Ok(Vec::new());
    }
    if let (Ok(a), Ok(b)) = (fs::canonicalize(local_root), fs::canonicalize(dest_root))
        && a == b
    {
        return Ok(Vec::new());
    }
    let mut snaps: Vec<PathBuf> = fs::read_dir(local_root)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_dir()
                && p.join("manifest.json").exists()
                && p.file_name().and_then(|s| s.to_str()) != Some(current_stamp)
        })
        .collect();
    snaps.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    snaps.truncate(keep_daily.saturating_sub(1));
    snaps.reverse();

    let mut caught_up = Vec::new();
    for src_snap in snaps {
        let Some(name) = src_snap.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let dst_snap = dest_root.join(name);
        if dst_snap.join("manifest.json").exists() {
            continue;
        }
        let stage = dest_root.join(format!(".staging-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&stage);
        fs::create_dir_all(&stage)?;
        let res = (|| -> Result<()> {
            for item in fs::read_dir(&src_snap)?.flatten() {
                let p = item.path();
                if p.is_file() {
                    fs::copy(&p, stage.join(item.file_name()))?;
                }
            }
            fs::rename(&stage, &dst_snap)?;
            Ok(())
        })();
        if res.is_err() {
            let _ = fs::remove_dir_all(&stage);
            res?;
        }
        caught_up.push(name.to_string());
    }
    Ok(caught_up)
}

pub fn backup_chronicle(
    config: &ChronicleConfig,
    destinations: &[PathBuf],
    keep_daily: usize,
    keep_weekly: usize,
    include_slim: bool,
) -> Result<Value> {
    let stamp = utc_stamp();
    let created_at = now_utc_iso();
    // Prefer staging on a mounted external volume so SSD $TMPDIR never accumulates ~150 MB on abort
    let stage_parent = destinations
        .iter()
        .find(|d| is_external_mount_path(d) && is_mount_available(d))
        .cloned()
        .unwrap_or_else(|| config.data_dir.join("backups"));
    let _ = fs::create_dir_all(&stage_parent);
    let td = tempfile::Builder::new()
        .prefix(".kiroku-backup-stage-")
        .tempdir_in(&stage_parent)
        .or_else(|_| tempfile::Builder::new().prefix("kiroku-backup-").tempdir())?;
    let tmp = td.path();

    let snap_db = tmp.join("chronicle.db");
    let snap_info = sqlite_online_backup(&config.db_path(), &snap_db)?;

    let use_zstd =
        crate::config::normalize_backup_compression(&config.backup.compression) == "zstd";
    let ext = if use_zstd { "zst" } else { "gz" };
    let full_fname = format!("chronicle.db.{ext}");
    let slim_fname = format!("chronicle-slim.db.{ext}");
    let keep_full = config.backup.keep_full_snapshots;
    let write_full = keep_full != 0;
    let write_slim = include_slim || keep_full == 0;

    let md_tgz = tmp.join("markdown.tar.gz");
    let md_tgz_size = tar_markdown(&config.markdown_dir(), &md_tgz)?;

    let mut artifacts = Map::new();
    let full_archive = if write_full {
        let p = tmp.join(&full_fname);
        let sz = compress_db_file(&snap_db, &p, use_zstd)?;
        artifacts.insert(
            full_fname.clone(),
            json!({
                "size_bytes": sz,
                "sha256": sha256_file(&p)?,
                "uncompressed_bytes": snap_info["size_bytes"],
            }),
        );
        Some(p)
    } else {
        None
    };
    artifacts.insert(
        "markdown.tar.gz".into(),
        json!({
            "size_bytes": md_tgz_size,
            "sha256": sha256_file(&md_tgz)?,
        }),
    );

    let slim_archive = if write_slim {
        let slim_db = tmp.join("chronicle-slim.db");
        let slim_uncomp = make_slim_db(&snap_db, &slim_db)?;
        let s_p = tmp.join(&slim_fname);
        let s_sz = compress_db_file(&slim_db, &s_p, use_zstd)?;
        artifacts.insert(
            slim_fname.clone(),
            json!({
                "size_bytes": s_sz,
                "sha256": sha256_file(&s_p)?,
                "uncompressed_bytes": slim_uncomp,
            }),
        );
        Some(s_p)
    } else {
        None
    };

    let manifest = json!({
        "format_version": 1,
        "stamp": stamp,
        "created_at": created_at,
        "integrity_check": "ok",
        "counts": snap_info["counts"],
        "artifacts": artifacts,
    });
    let manifest_path = tmp.join("manifest.json");
    fs::write(&manifest_path, serde_json::to_string_pretty(&manifest)?)?;

    let mut state = load_sync_state(config);
    let local_chron_root = config.data_dir.join("backups").join("chronicle");
    let mut results = Vec::new();

    for dest_p in destinations {
        let dest_key = dest_p.to_string_lossy().to_string();
        let mut prev = state["chronicle"]
            .get(&dest_key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        if !is_mount_available(dest_p) {
            prev.insert("last_attempt_at".into(), json!(created_at));
            prev.insert("last_status".into(), json!("skipped_unmounted"));
            prev.insert("pending_catchup".into(), json!(true));
            prev.insert("pending_stamp".into(), json!(stamp));
            let last_synced = prev
                .get("last_synced_stamp")
                .cloned()
                .unwrap_or(Value::Null);
            if let Some(obj) = state.get_mut("chronicle").and_then(Value::as_object_mut) {
                obj.insert(dest_key.clone(), Value::Object(prev));
            }
            results.push(json!({
                "destination": dest_key,
                "status": "skipped_unmounted",
                "last_synced_stamp": last_synced,
            }));
            continue;
        }

        let chron_root = dest_p.join("chronicle");
        let snap_dir = chron_root.join(&stamp);
        let stage_dir = chron_root.join(format!(".staging-{stamp}-{}", std::process::id()));
        let write_res: Result<(Vec<String>, Vec<String>, Vec<String>)> = (|| {
            fs::create_dir_all(&chron_root)?;
            let _ = fs::remove_dir_all(&stage_dir);
            fs::create_dir_all(&stage_dir)?;
            if let Some(ref f_arc) = full_archive {
                fs::copy(f_arc, stage_dir.join(&full_fname))?;
            }
            fs::copy(&md_tgz, stage_dir.join("markdown.tar.gz"))?;
            if let Some(ref s_arc) = slim_archive {
                fs::copy(s_arc, stage_dir.join(&slim_fname))?;
            }
            fs::copy(&manifest_path, stage_dir.join("manifest.json"))?;
            if snap_dir.exists() {
                fs::remove_dir_all(&snap_dir)?;
            }
            fs::rename(&stage_dir, &snap_dir)?;
            if config.backup.restrict_permissions {
                restrict_tree_permissions(&snap_dir);
            }

            let caught_up =
                catchup_chronicle_snapshots(&local_chron_root, &chron_root, &stamp, keep_daily)?;
            let latest_tmp = chron_root.join(format!(".latest.json.tmp.{}", std::process::id()));
            fs::write(
                &latest_tmp,
                serde_json::to_string_pretty(
                    &json!({ "latest_stamp": stamp, "created_at": created_at }),
                )?,
            )?;
            let latest_path = chron_root.join("latest.json");
            fs::rename(&latest_tmp, &latest_path)?;
            let pruned = prune_snapshots(&chron_root, keep_daily, keep_weekly);
            let demoted = demote_older_full_snapshots(&chron_root, keep_full, use_zstd);
            if config.backup.restrict_permissions {
                restrict_tree_permissions(&chron_root);
            }
            // Mirror ONNX model + ORT dylib incrementally onto external volumes for zero-Python DR
            if is_external_mount_path(dest_p) {
                let _ = mirror_runtime_assets(config, dest_p);
            }
            Ok((caught_up, pruned, demoted))
        })();

        match write_res {
            Ok((caught_up, pruned, demoted)) => {
                if let Some(obj) = state.get_mut("chronicle").and_then(Value::as_object_mut) {
                    obj.insert(
                        dest_key.clone(),
                        json!({
                            "last_attempt_at": created_at,
                            "last_success_at": created_at,
                            "last_status": "ok",
                            "last_synced_stamp": stamp,
                            "pending_catchup": false,
                            "caught_up_stamps": caught_up,
                        }),
                    );
                }
                results.push(json!({
                    "destination": snap_dir.to_string_lossy(),
                    "status": "ok",
                    "caught_up": caught_up,
                    "pruned": pruned,
                    "demoted_to_slim": demoted,
                }));
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&stage_dir);
                prev.insert("last_attempt_at".into(), json!(created_at));
                prev.insert("last_status".into(), json!("error"));
                prev.insert("last_error".into(), json!(e.to_string()));
                // Only `skipped_unmounted` sets `pending_catchup = true` for fast reattach catch-up;
                // write errors on a mounted volume (e.g. disk full / EACCES) back off until `interval_hours`
                // instead of storming healthy destinations every 5 minutes.
                prev.insert("pending_catchup".into(), json!(false));
                let last_synced = prev
                    .get("last_synced_stamp")
                    .cloned()
                    .unwrap_or(Value::Null);
                if let Some(obj) = state.get_mut("chronicle").and_then(Value::as_object_mut) {
                    obj.insert(dest_key.clone(), Value::Object(prev));
                }
                results.push(json!({
                    "destination": dest_key,
                    "status": "error",
                    "error": e.to_string(),
                    "last_synced_stamp": last_synced,
                }));
            }
        }
    }

    let _ = save_sync_state(config, &state);
    Ok(json!({
        "stamp": stamp,
        "created_at": created_at,
        "counts": snap_info["counts"],
        "artifacts": artifacts,
        "destinations": results,
    }))
}

/// Create a SHA-256-verified, WAL-safe pre-migration rollback snapshot before any schema upgrade.
/// The resulting directory is directly restorable via `kiroku restore <snapshot_dir>`.
pub fn create_pre_migration_backup(
    config: &ChronicleConfig,
    from_version: i64,
    to_version: i64,
) -> Result<PathBuf> {
    let db_path = config.db_path();
    if !db_path.exists() {
        return Err(anyhow!(
            "Cannot take pre-migration backup: DB does not exist at {}",
            db_path.display()
        ));
    }
    let stamp = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let created_at = now_utc_iso();
    let pre_root = config.data_dir.join("backups").join("pre-migration");
    fs::create_dir_all(&pre_root)?;

    let mut snap_name = format!("v{from_version}-to-v{to_version}-{stamp}");
    let mut final_dir = pre_root.join(&snap_name);
    if final_dir.exists() {
        snap_name = format!("{snap_name}-{}", std::process::id());
        final_dir = pre_root.join(&snap_name);
    }

    let stage = pre_root.join(format!(".staging-{snap_name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&stage);
    fs::create_dir_all(&stage)?;

    let res = (|| -> Result<PathBuf> {
        let snap_db = stage.join("chronicle.db");
        let snap_info = sqlite_online_backup(&db_path, &snap_db)?;
        let db_gz = stage.join("chronicle.db.gz");
        let db_gz_size = gzip_file(&snap_db, &db_gz)?;
        let _ = fs::remove_file(&snap_db);

        let mut artifacts = Map::new();
        artifacts.insert(
            "chronicle.db.gz".into(),
            json!({
                "size_bytes": db_gz_size,
                "sha256": sha256_file(&db_gz)?,
                "uncompressed_bytes": snap_info["size_bytes"],
            }),
        );

        let md_dir = config.markdown_dir();
        if md_dir.exists() {
            let md_tgz = stage.join("markdown.tar.gz");
            let md_sz = tar_markdown(&md_dir, &md_tgz)?;
            artifacts.insert(
                "markdown.tar.gz".into(),
                json!({
                    "size_bytes": md_sz,
                    "sha256": sha256_file(&md_tgz)?,
                }),
            );
        }

        let manifest = json!({
            "format_version": 1,
            "kind": "pre_migration",
            "from_schema_version": from_version,
            "to_schema_version": to_version,
            "kiroku_version": env!("CARGO_PKG_VERSION"),
            "stamp": stamp,
            "created_at": created_at,
            "integrity_check": "ok",
            "counts": snap_info["counts"],
            "artifacts": artifacts,
        });
        fs::write(
            stage.join("manifest.json"),
            serde_json::to_string_pretty(&manifest)?,
        )?;
        fs::rename(&stage, &final_dir)?;
        if config.backup.restrict_permissions {
            restrict_tree_permissions(&final_dir);
            restrict_tree_permissions(&pre_root);
        }
        Ok(final_dir)
    })();

    if res.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    res
}

pub fn backup_transcript_replays(
    config: &ChronicleConfig,
    destinations: &[PathBuf],
) -> Result<Value> {
    let created_at = now_utc_iso();
    let mut state = load_sync_state(config);
    let mut results = Vec::new();

    for dest_p in destinations {
        let dest_key = dest_p.to_string_lossy().to_string();
        let mut prev = state["transcript_replays"]
            .get(&dest_key)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();

        if !is_mount_available(dest_p) {
            prev.insert("last_attempt_at".into(), json!(created_at));
            prev.insert("last_status".into(), json!("skipped_unmounted"));
            prev.insert("pending_catchup".into(), json!(true));
            let last_ok = prev.get("last_success_at").cloned().unwrap_or(Value::Null);
            state["transcript_replays"]
                .as_object_mut()
                .unwrap()
                .insert(dest_key.clone(), Value::Object(prev));
            results.push(json!({
                "destination": dest_key,
                "status": "skipped_unmounted",
                "last_success_at": last_ok,
            }));
            continue;
        }

        let tr_root = dest_p.join("transcript-replays");
        let run_res: Result<(usize, usize, u64)> = (|| {
            fs::create_dir_all(&tr_root)?;
            let mut stats: BTreeMap<&str, (usize, usize, u64)> = BTreeMap::from([
                ("antigravity", (0, 0, 0)),
                ("claude_code", (0, 0, 0)),
                ("opencode", (0, 0, 0)),
                ("berserker", (0, 0, 0)),
                ("grok", (0, 0, 0)),
            ]);

            // 1. Antigravity
            if config.summaries_db_path().exists() {
                let info = online_backup_atomic(
                    &config.summaries_db_path(),
                    &tr_root
                        .join("antigravity")
                        .join("conversation_summaries.db"),
                )?;
                let e = stats.get_mut("antigravity").unwrap();
                e.0 += 1;
                e.1 += 1;
                e.2 += info["size_bytes"].as_u64().unwrap_or(0);
            }
            if config.brain_dir().exists() {
                for conv in fs::read_dir(config.brain_dir())?.flatten() {
                    let p = conv.path();
                    if !p.is_dir() {
                        continue;
                    }
                    let logs = p.join(".system_generated").join("logs");
                    let src_fp = if logs.join("transcript_full.jsonl").exists() {
                        logs.join("transcript_full.jsonl")
                    } else if logs.join("transcript.jsonl").exists() {
                        logs.join("transcript.jsonl")
                    } else {
                        continue;
                    };
                    let dst_fp = tr_root
                        .join("antigravity")
                        .join("brain")
                        .join(conv.file_name())
                        .join(src_fp.file_name().unwrap());
                    let changed = copy_if_changed(&src_fp, &dst_fp)?;
                    let e = stats.get_mut("antigravity").unwrap();
                    e.0 += 1;
                    if changed {
                        e.1 += 1;
                    }
                    e.2 += src_fp.metadata()?.len();
                }
            }

            // 2. Claude Code
            if config.claude_projects_dir.exists() {
                for pdir in fs::read_dir(&config.claude_projects_dir)?.flatten() {
                    if !pdir.path().is_dir() {
                        continue;
                    }
                    for entry in fs::read_dir(pdir.path())?.flatten() {
                        let fp = entry.path();
                        if fp.is_file() && fp.extension().and_then(|s| s.to_str()) == Some("jsonl")
                        {
                            let rel = fp.strip_prefix(&config.claude_projects_dir)?;
                            let dst_fp = tr_root.join("claude").join("projects").join(rel);
                            let changed = copy_if_changed(&fp, &dst_fp)?;
                            let e = stats.get_mut("claude_code").unwrap();
                            e.0 += 1;
                            if changed {
                                e.1 += 1;
                            }
                            e.2 += fp.metadata()?.len();
                        }
                    }
                }
            }

            // 3. OpenCode
            if config.opencode_db_path.exists() {
                let info = online_backup_atomic(
                    &config.opencode_db_path,
                    &tr_root.join("opencode").join("opencode.db"),
                )?;
                let e = stats.get_mut("opencode").unwrap();
                e.0 += 1;
                e.1 += 1;
                e.2 += info["size_bytes"].as_u64().unwrap_or(0);
            }

            // 3b. Berserker
            if config.berserker_db_path.exists() {
                let info = online_backup_atomic(
                    &config.berserker_db_path,
                    &tr_root.join("berserker").join("sessions.db"),
                )?;
                let e = stats.get_mut("berserker").unwrap();
                e.0 += 1;
                e.1 += 1;
                e.2 += info["size_bytes"].as_u64().unwrap_or(0);
            }

            // 4. Grok
            if config.grok_sessions_dir.exists() {
                for ws in fs::read_dir(&config.grok_sessions_dir)?.flatten() {
                    if !ws.path().is_dir() {
                        continue;
                    }
                    for sdir in fs::read_dir(ws.path())?.flatten() {
                        let sp = sdir.path();
                        if !sp.join("chat_history.jsonl").is_file() {
                            continue;
                        }
                        let rel = sp.strip_prefix(&config.grok_sessions_dir)?;
                        for fname in ["chat_history.jsonl", "summary.json", "rewind_points.jsonl"] {
                            let src_fp = sp.join(fname);
                            if !src_fp.exists() {
                                continue;
                            }
                            let dst_fp =
                                tr_root.join("grok").join("sessions").join(rel).join(fname);
                            let changed = copy_if_changed(&src_fp, &dst_fp)?;
                            let e = stats.get_mut("grok").unwrap();
                            e.0 += 1;
                            if changed {
                                e.1 += 1;
                            }
                            e.2 += src_fp.metadata()?.len();
                        }
                    }
                }
            }

            let total_files: usize = stats.values().map(|v| v.0).sum();
            let total_copied: usize = stats.values().map(|v| v.1).sum();
            let total_bytes: u64 = stats.values().map(|v| v.2).sum();
            let mut h_map = Map::new();
            for (k, (f, c, b)) in &stats {
                h_map.insert(
                    (*k).to_string(),
                    json!({"files": f, "copied": c, "bytes": b}),
                );
            }
            let manifest = json!({
                "created_at": created_at,
                "harnesses": h_map,
                "total_files": total_files,
                "total_copied": total_copied,
                "total_bytes": total_bytes,
            });
            let mf_tmp = tr_root.join(format!(".MANIFEST.json.tmp.{}", std::process::id()));
            fs::write(&mf_tmp, serde_json::to_string_pretty(&manifest)?)?;
            fs::rename(&mf_tmp, tr_root.join("MANIFEST.json"))?;
            if config.backup.restrict_permissions {
                restrict_tree_permissions(&tr_root);
            }
            Ok((total_files, total_copied, total_bytes))
        })();

        match run_res {
            Ok((total_files, total_copied, total_bytes)) => {
                let was_catchup = prev
                    .get("pending_catchup")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                state["transcript_replays"].as_object_mut().unwrap().insert(
                    dest_key.clone(),
                    json!({
                        "last_attempt_at": created_at,
                        "last_success_at": created_at,
                        "last_status": "ok",
                        "pending_catchup": false,
                        "total_files": total_files,
                        "total_bytes": total_bytes,
                    }),
                );
                results.push(json!({
                    "destination": tr_root.to_string_lossy(),
                    "status": "ok",
                    "resumed_from_catchup": was_catchup,
                    "total_files": total_files,
                    "copied": total_copied,
                    "total_mb": ((total_bytes as f64) / 1_000_000.0 * 100.0).round() / 100.0,
                }));
            }
            Err(e) => {
                prev.insert("last_attempt_at".into(), json!(created_at));
                prev.insert("last_status".into(), json!("error"));
                prev.insert("last_error".into(), json!(e.to_string()));
                prev.insert("pending_catchup".into(), json!(false));
                let last_ok = prev.get("last_success_at").cloned().unwrap_or(Value::Null);
                state["transcript_replays"]
                    .as_object_mut()
                    .unwrap()
                    .insert(dest_key.clone(), Value::Object(prev));
                results.push(json!({
                    "destination": dest_key,
                    "status": "error",
                    "error": e.to_string(),
                    "last_success_at": last_ok,
                }));
            }
        }
    }

    let _ = save_sync_state(config, &state);
    Ok(json!({ "created_at": created_at, "destinations": results }))
}

fn sync_dir_clean(src: &Path, dst: &Path) -> Result<usize> {
    fs::create_dir_all(dst)?;
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut count = 0usize;
    fn walk_copy(
        base: &Path,
        cur: &Path,
        dst: &Path,
        seen: &mut HashSet<PathBuf>,
        count: &mut usize,
    ) -> Result<()> {
        if !cur.exists() {
            return Ok(());
        }
        for entry in fs::read_dir(cur)?.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk_copy(base, &p, dst, seen, count)?;
            } else if p.is_file() {
                let rel = p.strip_prefix(base)?.to_path_buf();
                seen.insert(rel.clone());
                copy_if_changed(&p, &dst.join(&rel))?;
                *count += 1;
            }
        }
        Ok(())
    }
    walk_copy(src, src, dst, &mut seen, &mut count)?;

    fn walk_prune(base: &Path, cur: &Path, seen: &HashSet<PathBuf>) -> Result<()> {
        for entry in fs::read_dir(cur)?.flatten() {
            let p = entry.path();
            if p.is_dir() {
                walk_prune(base, &p, seen)?;
                if fs::read_dir(&p)?.next().is_none() {
                    let _ = fs::remove_dir(&p);
                }
            } else if p.is_file() {
                let rel = p.strip_prefix(base)?;
                if !seen.contains(rel) {
                    let _ = fs::remove_file(&p);
                }
            }
        }
        Ok(())
    }
    walk_prune(dst, dst, &seen)?;
    Ok(count)
}

fn vault_git_cmd(vault: &Path, args: &[&str]) -> Command {
    let mut cmd = Command::new("git");
    cmd.args(args)
        .current_dir(vault)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    cmd
}

/// Compact a Git vault's branch history down to the newest `keep_commits` commits using
/// conflict-free `git commit-tree` plumbing + CAS `git update-ref` (Issue #39).
/// Note: `git reflog expire` + `git gc --prune=now` run AFTER `git push` in `sync_offsite_vault`
/// so `refs/remotes/<remote>/<branch>` no longer pins the pruned generation in local packs!
/// Returns `Ok(true)` if history was compacted, `Ok(false)` if already within `keep_commits`.
fn compact_vault_git_history(vault: &Path, keep_commits: usize) -> Result<bool> {
    if keep_commits == 0 {
        return Ok(false);
    }
    let git = |args: &[&str]| -> Result<std::process::Output> {
        Ok(vault_git_cmd(vault, args).output()?)
    };
    let cnt_out = git(&["rev-list", "--count", "HEAD"])?;
    if !cnt_out.status.success() {
        return Ok(false);
    }
    let count: usize = String::from_utf8_lossy(&cnt_out.stdout)
        .trim()
        .parse()
        .unwrap_or(0);
    if count <= keep_commits {
        return Ok(false);
    }
    let br_out = git(&["symbolic-ref", "--short", "HEAD"])?;
    if !br_out.status.success() {
        // Detached HEAD — refuse to rewrite!
        return Ok(false);
    }
    let branch = String::from_utf8_lossy(&br_out.stdout).trim().to_string();
    if branch.is_empty() {
        return Ok(false);
    }
    let old_head_out = git(&["rev-parse", "HEAD"])?;
    if !old_head_out.status.success() {
        return Ok(false);
    }
    let old_head = String::from_utf8_lossy(&old_head_out.stdout)
        .trim()
        .to_string();

    let n_str = keep_commits.to_string();
    let list_out = git(&["rev-list", "--reverse", "-n", &n_str, "HEAD"])?;
    if !list_out.status.success() {
        return Ok(false);
    }
    let commits: Vec<String> = String::from_utf8_lossy(&list_out.stdout)
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if commits.is_empty() {
        return Ok(false);
    }

    let mut parent_sha: Option<String> = None;
    for csha in &commits {
        let tree_spec = format!("{csha}^{{tree}}");
        let tree_out = git(&["rev-parse", &tree_spec])?;
        if !tree_out.status.success() {
            anyhow::bail!("git rev-parse {tree_spec} failed");
        }
        let tree = String::from_utf8_lossy(&tree_out.stdout).trim().to_string();

        let meta_out = git(&[
            "log",
            "-1",
            "--format=%an%x00%ae%x00%aI%x00%cn%x00%ce%x00%cI",
            csha,
        ])?;
        if !meta_out.status.success() {
            anyhow::bail!("git log metadata failed for {csha}");
        }
        let meta_str = String::from_utf8_lossy(&meta_out.stdout);
        let parts: Vec<&str> = meta_str
            .trim_end_matches(['\r', '\n'])
            .split('\0')
            .collect();
        let (an, ae, ad, cn, ce, cd) = if parts.len() >= 6 {
            (parts[0], parts[1], parts[2], parts[3], parts[4], parts[5])
        } else {
            ("Kiroku", "kiroku@local", "", "Kiroku", "kiroku@local", "")
        };

        let msg_out = git(&["log", "-1", "--format=%B", csha])?;
        if !msg_out.status.success() {
            anyhow::bail!("git log message failed for {csha}");
        }

        let mut cmd = vault_git_cmd(vault, &["commit-tree", &tree]);
        if let Some(ref p) = parent_sha {
            cmd.arg("-p").arg(p);
        }
        cmd.env("GIT_AUTHOR_NAME", an)
            .env("GIT_AUTHOR_EMAIL", ae)
            .env("GIT_COMMITTER_NAME", cn)
            .env("GIT_COMMITTER_EMAIL", ce)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        if !ad.is_empty() {
            cmd.env("GIT_AUTHOR_DATE", ad);
        }
        if !cd.is_empty() {
            cmd.env("GIT_COMMITTER_DATE", cd);
        }
        let mut child = cmd.spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&msg_out.stdout)?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            anyhow::bail!(
                "git commit-tree failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        parent_sha = Some(String::from_utf8_lossy(&out.stdout).trim().to_string());
    }

    let Some(new_head) = parent_sha else {
        return Ok(false);
    };
    let full_ref = format!("refs/heads/{branch}");
    let upd = git(&["update-ref", &full_ref, &new_head, &old_head])?;
    if !upd.status.success() {
        anyhow::bail!(
            "git update-ref failed: {}",
            String::from_utf8_lossy(&upd.stderr)
        );
    }
    Ok(true)
}

pub fn sync_offsite_vault(
    config: &ChronicleConfig,
    vault_dir: &Path,
    push: bool,
    include_replays: bool,
) -> Result<Value> {
    let vault = fs::canonicalize(vault_dir).unwrap_or_else(|_| vault_dir.to_path_buf());
    if !vault.join(".git").exists() {
        return Err(anyhow!(
            "Vault directory is not a git repository: {}",
            vault.display()
        ));
    }
    // Serialize concurrent daemon & manual `kiroku vault-sync` runs on the same vault repo!
    let _vault_lock =
        crate::daemon::FileLock::acquire_exclusive(&vault.join(".git").join(".kiroku-vault.lock"))?;
    let created_at = now_utc_iso();
    let stamp = utc_stamp();
    let use_zstd =
        crate::config::normalize_backup_compression(&config.backup.compression) == "zstd";
    let ext = if use_zstd { "zst" } else { "gz" };
    let other_ext = if use_zstd { "gz" } else { "zst" };

    let include_md = config.markdown.enabled && config.backup.include_markdown;
    let vault_md = vault.join("markdown");
    let md_files = if include_md {
        sync_dir_clean(&config.markdown_dir(), &vault_md)?
    } else {
        if vault_md.exists() {
            let _ = fs::remove_dir_all(&vault_md);
        }
        0
    };
    let snap_dir = vault.join("snapshots");
    fs::create_dir_all(&snap_dir)?;

    let td = tempfile::Builder::new()
        .prefix("kiroku-vault-")
        .tempdir()
        .or_else(|_| {
            tempfile::Builder::new()
                .prefix("kiroku-vault-")
                .tempdir_in(&config.data_dir)
        })?;
    let full_db = td.path().join("chronicle.db");
    let snap_info = sqlite_online_backup(&config.db_path(), &full_db)?;
    let slim_db = td.path().join("chronicle-slim.db");
    let slim_uncomp = make_slim_db(&full_db, &slim_db)?;
    let slim_rel = format!("snapshots/chronicle-slim.db.{ext}");
    let slim_arc = snap_dir.join(format!("chronicle-slim.db.{ext}"));
    let slim_tmp = snap_dir.join(format!(
        ".chronicle-slim.db.{ext}.tmp.{}",
        std::process::id()
    ));
    let slim_sz = compress_db_file(&slim_db, &slim_tmp, use_zstd)?;
    fs::rename(&slim_tmp, &slim_arc)?;
    let _ = fs::remove_file(snap_dir.join(format!("chronicle-slim.db.{other_ext}")));

    let mut artifacts = Map::new();
    artifacts.insert(
        slim_rel,
        json!({
            "size_bytes": slim_sz,
            "sha256": sha256_file(&slim_arc)?,
            "uncompressed_bytes": slim_uncomp,
        }),
    );

    let replays_dir = vault.join("transcript-replays");
    let mut stage_replays = false;
    if include_replays {
        let multi = extract_all_harnesses(config, false, None, None);
        fs::create_dir_all(&replays_dir)?;
        let replay_rel = format!("transcript-replays/extracted-all-harnesses.jsonl.{ext}");
        let replay_arc = replays_dir.join(format!("extracted-all-harnesses.jsonl.{ext}"));
        let replay_tmp = replays_dir.join(format!(
            ".extracted-all-harnesses.jsonl.{ext}.tmp.{}",
            std::process::id()
        ));
        if use_zstd {
            let f = File::create(&replay_tmp)?;
            let mut enc = zstd::stream::Encoder::new(f, 3)?;
            for turn in &multi.turns {
                let line = serde_json::to_string(turn)?;
                enc.write_all(line.as_bytes())?;
                enc.write_all(b"\n")?;
            }
            enc.finish()?;
        } else {
            let f = File::create(&replay_tmp)?;
            let mut enc = GzEncoder::new(f, Compression::default());
            for turn in &multi.turns {
                let line = serde_json::to_string(turn)?;
                enc.write_all(line.as_bytes())?;
                enc.write_all(b"\n")?;
            }
            enc.finish()?;
        }
        let replay_fname = format!("extracted-all-harnesses.jsonl.{ext}");
        fs::rename(&replay_tmp, &replay_arc)?;
        // Prune any stale files inside `transcript-replays/` (e.g. legacy extension or leftover archives).
        if let Ok(entries) = fs::read_dir(&replays_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name();
                if name.to_str() != Some(replay_fname.as_str()) {
                    let p = entry.path();
                    if p.is_dir() {
                        let _ = fs::remove_dir_all(&p);
                    } else {
                        let _ = fs::remove_file(&p);
                    }
                }
            }
        }
        artifacts.insert(
            replay_rel,
            json!({
                "size_bytes": replay_arc.metadata()?.len(),
                "sha256": sha256_file(&replay_arc)?,
                "turn_counts": multi.counts,
            }),
        );
        stage_replays = true;
    } else if replays_dir.exists() {
        // When replays are toggled off, remove stale replay archives from disk.
        let _ = fs::remove_dir_all(&replays_dir);
    }

    let manifest = json!({
        "format_version": 1,
        "stamp": stamp,
        "created_at": created_at,
        "markdown_files": md_files,
        "db_counts": snap_info["counts"],
        "artifacts": artifacts,
    });
    let manifest_path = vault.join("MANIFEST.json");
    atomic_write_json(&manifest_path, &manifest)?;

    if config.backup.restrict_permissions {
        if vault_md.exists() {
            restrict_tree_permissions(&vault_md);
        }
        if snap_dir.exists() {
            restrict_tree_permissions(&snap_dir);
        }
        let replays_dir = vault.join("transcript-replays");
        if replays_dir.exists() {
            restrict_tree_permissions(&replays_dir);
        }
        restrict_tree_permissions(&manifest_path);
    }

    let git = |args: &[&str]| -> Result<std::process::Output> {
        Ok(vault_git_cmd(&vault, args).output()?)
    };

    let mut stage_paths = vec!["MANIFEST.json"];
    if include_md && vault_md.exists() {
        stage_paths.push("markdown");
    }
    if vault.join("snapshots").exists() {
        stage_paths.push("snapshots");
    }
    if vault.join("chronicle.db.gz").exists() {
        stage_paths.push("chronicle.db.gz");
    }
    if vault.join("chronicle-slim.db.gz").exists() {
        stage_paths.push("chronicle-slim.db.gz");
    }
    if stage_replays && replays_dir.exists() {
        stage_paths.push("transcript-replays");
    }
    let mut add_args = vec!["add", "-A", "--"];
    add_args.extend(stage_paths);
    let add_out = git(&add_args)?;
    if !add_out.status.success() {
        return Err(anyhow!(
            "git add failed: {}",
            String::from_utf8_lossy(&add_out.stderr).trim()
        ));
    }
    if !include_md {
        let rm_out = git(&["rm", "-rf", "--ignore-unmatch", "--", "markdown"])?;
        if !rm_out.status.success() {
            return Err(anyhow!(
                "git rm markdown failed: {}",
                String::from_utf8_lossy(&rm_out.stderr).trim()
            ));
        }
    }
    if !include_replays {
        let rm_out = git(&["rm", "-rf", "--ignore-unmatch", "--", "transcript-replays"])?;
        if !rm_out.status.success() {
            return Err(anyhow!(
                "git rm transcript-replays failed: {}",
                String::from_utf8_lossy(&rm_out.stderr).trim()
            ));
        }
    }
    // Branch on staged diff only (not global `git status --porcelain`) so unrelated dirty files
    // in the vault repo never cause `git commit` to fail with "nothing added to commit".
    let staged_clean = git(&["diff", "--cached", "--quiet"])
        .map(|o| o.status.success())
        .unwrap_or(false);
    let mut committed = false;
    if !staged_clean {
        let msg = format!(
            "backup({stamp}): {} ep, {} facts, {} raw turns",
            snap_info["counts"]["episodes"].as_i64().unwrap_or(0),
            snap_info["counts"]["facts"].as_i64().unwrap_or(0),
            snap_info["counts"]["raw_index"].as_i64().unwrap_or(0),
        );
        let c = git(&["commit", "-m", &msg])?;
        if !c.status.success() {
            return Err(anyhow!(
                "git commit failed: {}",
                String::from_utf8_lossy(&c.stderr)
            ));
        }
        committed = true;
    }

    let mut state = load_sync_state(config);
    let vault_key = vault.to_string_lossy().to_string();
    let mut prev = state["offsite_vault"]
        .get(&vault_key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    let keep_commits = config.backup.vault_keep_commits;
    let will_compact = keep_commits > 0
        && git(&["rev-list", "--count", "HEAD"])
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .trim()
                    .parse::<usize>()
                    .ok()
            })
            .is_some_and(|c| c > keep_commits);
    if will_compact {
        // Persist pending force-with-lease flag BEFORE `update-ref` so a crash mid-compaction
        // never leaves the vault wedged on non-fast-forward plain pushes!
        prev.insert("history_rewritten_pending_push".into(), json!(true));
        if let Some(ov) = state["offsite_vault"].as_object_mut() {
            ov.insert(vault_key.clone(), Value::Object(prev.clone()));
        }
        let _ = save_sync_state(config, &state);
    }

    let mut compact_error: Option<String> = None;
    let history_compacted = if keep_commits > 0 {
        match compact_vault_git_history(&vault, keep_commits) {
            Ok(v) => v,
            Err(e) => {
                compact_error = Some(e.to_string());
                eprintln!("[kiroku] WARNING: vault history compaction failed: {e:#}");
                false
            }
        }
    } else {
        false
    };

    let commit_sha = git(&["rev-parse", "--short", "HEAD"])
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

    let force_lease_needed = history_compacted
        || prev
            .get("history_rewritten_pending_push")
            .and_then(Value::as_bool)
            .unwrap_or(false);

    let mut pushed = false;
    let mut push_error: Option<String> = None;
    if push {
        let rem_out = git(&["remote"])?;
        let remotes: Vec<String> = String::from_utf8_lossy(&rem_out.stdout)
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();
        if let Some(first) = remotes.first() {
            let remote_url = git(&["remote", "get-url", first])
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();
            if is_cleartext_non_loopback_http_url(&remote_url) {
                push_error = Some(
                    "Refused to push plaintext vault over cleartext http:// remote; use https:// or ssh://"
                        .to_string(),
                );
            } else {
                // Note: DO NOT gate on `keep_commits > 0` here — if a prior offline run compacted
                // history and the user later set `vault_keep_commits = 0`, we still need one
                // `--force-with-lease` push to reconcile the already-rewritten local branch!
                let p_out = if force_lease_needed {
                    git(&["push", "--force-with-lease", "-u", first, "HEAD"])?
                } else {
                    git(&["push", "-u", first, "HEAD"])?
                };
                if p_out.status.success() {
                    pushed = true;
                } else {
                    push_error = Some(String::from_utf8_lossy(&p_out.stderr).trim().to_string());
                }
            }
        }
    }

    // Run reflog expire + gc AFTER `git push` so `refs/remotes/<remote>/<branch>` has already
    // advanced and no longer pins the pruned binary snapshot generation in local packs!
    if history_compacted || (force_lease_needed && pushed) {
        let _ = git(&["reflog", "expire", "--expire=now", "--all"]);
        let _ = git(&["gc", "--prune=now", "--quiet"]);
    }

    prev.insert("last_attempt_at".into(), json!(created_at));
    prev.insert("last_commit".into(), json!(commit_sha));
    prev.insert(
        "history_rewritten_pending_push".into(),
        json!(force_lease_needed && !pushed),
    );
    if push && push_error.is_some() {
        prev.insert("last_status".into(), json!("push_pending"));
        prev.insert("push_pending".into(), json!(true));
        prev.insert("last_error".into(), json!(push_error));
    } else {
        prev.insert("last_success_at".into(), json!(created_at));
        prev.insert("last_status".into(), json!("ok"));
        prev.insert("push_pending".into(), json!(false));
        prev.insert("last_error".into(), Value::Null);
    }
    state["offsite_vault"]
        .as_object_mut()
        .unwrap()
        .insert(vault_key, Value::Object(prev));
    let _ = save_sync_state(config, &state);

    Ok(json!({
        "vault_dir": vault.to_string_lossy(),
        "stamp": stamp,
        "markdown_files": md_files,
        "artifacts": artifacts,
        "committed": committed,
        "history_compacted": history_compacted,
        "compact_error": compact_error,
        "vault_keep_commits": keep_commits,
        "commit": commit_sha,
        "pushed": pushed,
        "push_pending": push && push_error.is_some(),
        "push_error": push_error,
    }))
}

pub fn restore_chronicle(
    config: &ChronicleConfig,
    snapshot_path: &Path,
    rebuild_index: bool,
    embed: bool,
) -> Result<Value> {
    let src = fs::canonicalize(snapshot_path)
        .with_context(|| format!("Snapshot path not found: {}", snapshot_path.display()))?;
    let mut expected_sha: Option<String> = None;

    // Resolve artifact + manifest cleanly across:
    //   1. Regular snapshot dir (`<snap>/manifest.json` + `chronicle[-slim].db.{zst,gz}`),
    //   2. Vault root dir (`<vault>/MANIFEST.json` + `snapshots/chronicle-slim.db.{zst,gz}`),
    //   3. Vault `snapshots/` dir (`../MANIFEST.json`), and
    //   4. Direct archive file path (verifying sibling `manifest.json` or parent `MANIFEST.json` when present).
    let db_artifact = if src.is_dir() {
        // NOTE: Check a single unified manifest path (handles both regular `manifest.json` and
        // vault `MANIFEST.json` cleanly even on case-insensitive macOS APFS / Windows NTFS!).
        let local_mpath = if src.join("manifest.json").is_file() {
            Some(src.join("manifest.json"))
        } else if src.join("MANIFEST.json").is_file() {
            Some(src.join("MANIFEST.json"))
        } else {
            None
        };
        let parent_vault_mpath = src
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|&n| n == "snapshots")
            .and_then(|_| src.parent().map(|p| p.join("MANIFEST.json")))
            .filter(|p| p.is_file());

        if let Some(mpath) = local_mpath {
            let txt = fs::read_to_string(&mpath).with_context(|| {
                format!("Failed to read manifest in snapshot {}", src.display())
            })?;
            let m: Value = serde_json::from_str(&txt).with_context(|| {
                format!(
                    "Corrupt or unparseable manifest in snapshot {}",
                    src.display()
                )
            })?;
            let mut chosen: Option<(PathBuf, String)> = None;
            for rel in [
                "chronicle.db.zst",
                "chronicle.db.gz",
                "chronicle-slim.db.zst",
                "chronicle-slim.db.gz",
                "chronicle.db",
                "snapshots/chronicle-slim.db.zst",
                "snapshots/chronicle-slim.db.gz",
            ] {
                let p = src.join(rel);
                if p.is_file()
                    && let Some(sha) = m["artifacts"][rel]["sha256"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    chosen = Some((p, sha.to_string()));
                    break;
                }
            }
            let (cand, sha) = chosen.ok_or_else(|| {
                anyhow!(
                    "manifest in {} has no matching verified chronicle archive (refusing unverified restore)",
                    src.display()
                )
            })?;
            expected_sha = Some(sha);
            cand
        } else if let Some(pmpath) = parent_vault_mpath {
            let txt = fs::read_to_string(&pmpath)
                .with_context(|| format!("Failed to read MANIFEST.json at {}", pmpath.display()))?;
            let m: Value = serde_json::from_str(&txt).with_context(|| {
                format!(
                    "Corrupt or unparseable MANIFEST.json at {}",
                    pmpath.display()
                )
            })?;
            let mut chosen: Option<(PathBuf, String)> = None;
            for fname in ["chronicle-slim.db.zst", "chronicle-slim.db.gz"] {
                let p = src.join(fname);
                let key = format!("snapshots/{fname}");
                if p.is_file()
                    && let Some(sha) = m["artifacts"][&key]["sha256"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                {
                    chosen = Some((p, sha.to_string()));
                    break;
                }
            }
            let (cand, sha) = chosen.ok_or_else(|| {
                anyhow!(
                    "MANIFEST.json at {} has no matching verified snapshot archive",
                    pmpath.display()
                )
            })?;
            expected_sha = Some(sha);
            cand
        } else if src.join("chronicle.db.zst").exists() {
            src.join("chronicle.db.zst")
        } else if src.join("chronicle.db.gz").exists() {
            src.join("chronicle.db.gz")
        } else if src.join("chronicle-slim.db.zst").exists() {
            src.join("chronicle-slim.db.zst")
        } else if src.join("chronicle-slim.db.gz").exists() {
            src.join("chronicle-slim.db.gz")
        } else if src.join("chronicle.db").exists() {
            src.join("chronicle.db")
        } else {
            return Err(anyhow!(
                "No chronicle.db(.zst|.gz) found in {}",
                src.display()
            ));
        }
    } else {
        // Direct file path: still verify sibling `manifest.json` or parent vault `MANIFEST.json` if present!
        if let Some(fname) = src.file_name().and_then(|s| s.to_str())
            && let Some(parent) = src.parent()
        {
            let sib_manifest = parent.join("manifest.json");
            let parent_vault_manifest = parent
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|&n| n == "snapshots")
                .and_then(|_| parent.parent().map(|p| p.join("MANIFEST.json")))
                .filter(|p| p.is_file());
            if sib_manifest.is_file() {
                let txt = fs::read_to_string(&sib_manifest)?;
                let m: Value = serde_json::from_str(&txt)?;
                if let Some(sha) = m["artifacts"][fname]["sha256"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    expected_sha = Some(sha.to_string());
                }
            } else if let Some(vm) = parent_vault_manifest {
                let txt = fs::read_to_string(&vm)?;
                let m: Value = serde_json::from_str(&txt)?;
                let key = format!("snapshots/{fname}");
                if let Some(sha) = m["artifacts"][&key]["sha256"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    expected_sha = Some(sha.to_string());
                }
            }
        }
        src
    };

    let actual_sha = sha256_file(&db_artifact)?;
    if let Some(ref exp) = expected_sha
        && exp != &actual_sha
    {
        return Err(anyhow!(
            "SHA-256 mismatch for {}: expected {exp}, got {actual_sha}",
            db_artifact.display()
        ));
    }

    fs::create_dir_all(&config.data_dir)?;
    // Stage on the SAME filesystem as chronicle.db so final swap is an atomic fs::rename!
    let td = tempfile::Builder::new()
        .prefix(".kiroku-restore-")
        .tempdir_in(&config.data_dir)?;
    let staged = td.path().join("restored.db");
    match db_artifact.extension().and_then(|s| s.to_str()) {
        Some("zst") => {
            unzstd_file(&db_artifact, &staged)?;
        }
        Some("gz") => {
            gunzip_file(&db_artifact, &staged)?;
        }
        _ => {
            fs::copy(&db_artifact, &staged)?;
        }
    }

    let (ep_cnt, total_items, emb_cnt, total_fts) = {
        let conn = Connection::open(&staged)?;
        let integ: String = conn.query_row("PRAGMA integrity_check", [], |r| r.get(0))?;
        if integ != "ok" {
            return Err(anyhow!("Restored DB failed integrity_check: {integ}"));
        }
        let ver: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if ver > crate::storage::CURRENT_SCHEMA_VERSION {
            return Err(anyhow!(
                "Snapshot schema version {ver} is newer than this Kiroku binary (supports up to v{}); upgrade Kiroku before restoring",
                crate::storage::CURRENT_SCHEMA_VERSION
            ));
        }
        let ep: i64 = conn.query_row("SELECT COUNT(*) FROM episodes", [], |r| r.get(0))?;
        let ch: i64 = conn
            .query_row("SELECT COUNT(*) FROM chapters", [], |r| r.get(0))
            .unwrap_or(0);
        let fa: i64 = conn
            .query_row("SELECT COUNT(*) FROM facts", [], |r| r.get(0))
            .unwrap_or(0);
        let rw: i64 = conn
            .query_row("SELECT COUNT(*) FROM raw_index", [], |r| r.get(0))
            .unwrap_or(0);
        let emb: i64 = conn.query_row("SELECT COUNT(*) FROM embeddings", [], |r| r.get(0))?;
        let ep_fts: i64 = conn
            .query_row("SELECT COUNT(*) FROM episodes_fts", [], |r| r.get(0))
            .unwrap_or(0);
        let ch_fts: i64 = conn
            .query_row("SELECT COUNT(*) FROM chapters_fts", [], |r| r.get(0))
            .unwrap_or(0);
        let fa_fts: i64 = conn
            .query_row("SELECT COUNT(*) FROM facts_fts", [], |r| r.get(0))
            .unwrap_or(0);
        // Contentless `raw_index_fts` stores document counts in `raw_index_fts_docsize`.
        let rw_fts: i64 = conn
            .query_row("SELECT COUNT(*) FROM raw_index_fts_docsize", [], |r| {
                r.get(0)
            })
            .or_else(|_| conn.query_row("SELECT COUNT(*) FROM raw_index_fts", [], |r| r.get(0)))
            .unwrap_or(0);
        (
            ep,
            ep + ch + fa + rw,
            emb,
            ep_fts + ch_fts + fa_fts + rw_fts,
        )
    };

    // CRITICAL: Acquire exclusive .restore.lock and stop the running daemon BEFORE taking the
    // pre-restore safety snapshot so zero acknowledged writes can commit in the gap!
    let _restore_lock = crate::daemon::FileLock::acquire_exclusive(
        &crate::daemon::restore_lock_path(&config.data_dir),
    )?;

    let daemon_stopped =
        crate::daemon::stop_daemon_if_running(&config.socket_path, &config.data_dir)?;

    let mut safety_backup: Option<String> = None;
    if config.db_path().exists() {
        let sdir = config
            .data_dir
            .join("backups")
            .join(format!("pre-restore-{}", utc_stamp()));
        fs::create_dir_all(&sdir)?;
        let sdb = sdir.join("chronicle.db");
        sqlite_online_backup(&config.db_path(), &sdb)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&sdir, fs::Permissions::from_mode(0o700));
            let _ = fs::set_permissions(&sdb, fs::Permissions::from_mode(0o600));
        }
        safety_backup = Some(sdb.to_string_lossy().to_string());
    }

    // Fail closed BEFORE touching the live DB if the live store is HMAC-protected and no key was supplied!
    let anchor_file = crate::integrity::anchor_path(&config.data_dir);
    if config.integrity_key.is_none() && crate::integrity::anchor_file_is_keyed(&anchor_file) {
        return Err(anyhow!(
            "Refusing unkeyed `kiroku restore` into an HMAC-protected store (missing KIROKU_INTEGRITY_KEY)."
        ));
    }

    for suffix in ["-wal", "-shm"] {
        let p = PathBuf::from(format!("{}{suffix}", config.db_path().to_string_lossy()));
        let _ = fs::remove_file(p);
    }
    // Atomic same-filesystem swap (no half-copied DB window!)
    fs::rename(&staged, config.db_path())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(config.db_path(), fs::Permissions::from_mode(0o600));
    }

    // Stage-rename existing `.integrity_heads.json` aside (instead of deleting it immediately) so if
    // opening the restored DB fails, BOTH the prior DB and prior anchor are rolled back cleanly!
    let anchor_backup = config.data_dir.join(".integrity_heads.pre-restore.tmp");
    let had_anchor = anchor_file.exists();
    if had_anchor {
        let _ = fs::rename(&anchor_file, &anchor_backup);
    }

    let store = match ChronicleStore::open_for_verified_restore(config.clone()) {
        Ok(s) => s,
        Err(e) => {
            // Roll back DB & anchor so a failed restore NEVER leaves the data dir unopenable!
            for suffix in ["-wal", "-shm"] {
                let p = PathBuf::from(format!("{}{suffix}", config.db_path().to_string_lossy()));
                let _ = fs::remove_file(p);
            }
            if let Some(ref sb) = safety_backup {
                let _ = fs::copy(sb, config.db_path());
            }
            if had_anchor && anchor_backup.exists() {
                let _ = fs::rename(&anchor_backup, &anchor_file);
            }
            return Err(e);
        }
    };
    let _ = fs::remove_file(&anchor_backup);

    let pre_verify = store.verify_integrity(None, true).ok();
    let internal_chain_ok = pre_verify
        .as_ref()
        .and_then(|v| v["anomalies"].as_array())
        .map(|arr| arr.iter().all(|a| a["kind"] == "anchor_missing"))
        .unwrap_or(false);
    if internal_chain_ok {
        let src_label = snapshot_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("backup");
        let _ = store.record_restore_checkpoint(src_label);
        let _ = store.sync_integrity_anchor_reset();
    }
    let epistemic_integrity = store.verify_integrity(None, true).ok();
    let rebuilt_fts = if rebuild_index && total_fts == 0 && total_items > 0 {
        store.rebuild_fts(VALID_SCOPES)?
    } else {
        json!({})
    };
    let embedded = if embed && emb_cnt == 0 && total_items > 0 {
        store.embed_missing(VALID_SCOPES, 64)?
    } else {
        0
    };
    let synced_md = store.sync_markdown_all()?;
    drop(store);
    // _restore_lock drops at end of function -> paused MCP clients immediately spawn ONE fresh daemon on restored DB!

    let is_slim_artifact = db_artifact
        .file_name()
        .and_then(|s| s.to_str())
        .is_some_and(|n| n.starts_with("chronicle-slim."));
    let was_slim = is_slim_artifact || (emb_cnt == 0 && total_items > 0);
    let reembed_hint = if was_slim && embedded == 0 {
        if !rebuild_index && total_fts == 0 && total_items > 0 {
            Some("kiroku rebuild-index && kiroku embed-missing")
        } else {
            Some("kiroku embed-missing")
        }
    } else {
        None
    };

    Ok(json!({
        "restored": true,
        "daemon_stopped": daemon_stopped,
        "source": db_artifact.to_string_lossy(),
        "sha256_verified": expected_sha.is_some(),
        "sha256": actual_sha,
        "integrity_check": "ok",
        "epistemic_integrity": epistemic_integrity,
        "pre_restore_safety_backup": safety_backup,
        "episodes": ep_cnt,
        "was_slim": was_slim,
        "reembed_hint": reembed_hint,
        "rebuilt_fts": rebuilt_fts,
        "embedded_missing": embedded,
        "markdown_synced": synced_md,
    }))
}

pub fn backup_status_report(config: &ChronicleConfig) -> Value {
    let mut state = load_sync_state(config);
    for section in ["chronicle", "transcript_replays"] {
        if let Some(obj) = state.get_mut(section).and_then(Value::as_object_mut) {
            for (k, v) in obj.iter_mut() {
                if let Some(entry) = v.as_object_mut() {
                    entry.insert(
                        "currently_mounted".into(),
                        json!(is_mount_available(Path::new(k))),
                    );
                }
            }
        }
    }
    let existing_sched = state.get("scheduler").cloned().unwrap_or_else(|| json!({}));
    let dests = configured_backup_dests(config);
    if let Some(obj) = state.as_object_mut() {
        obj.insert(
            "scheduler".into(),
            json!({
                "enabled": config.backup.enabled,
                "interval_hours": config.backup.interval_hours.max(1),
                "due_now": config.backup.enabled && backup_schedule_due(config),
                "dest_count": dests.len(),
                "keep_daily": config.backup.keep_daily,
                "keep_weekly": config.backup.keep_weekly,
                "keep_full_snapshots": config.backup.keep_full_snapshots,
                "compression": crate::config::normalize_backup_compression(&config.backup.compression),
                "pre_migration_retention_days": config.backup.pre_migration_retention_days,
                "include_slim": config.backup.include_slim,
                "include_transcripts": config.backup.include_transcripts,
                "vault_configured": config
                    .backup
                    .vault_dir
                    .as_deref()
                    .is_some_and(|s| !s.trim().is_empty()),
                "vault_keep_commits": config.backup.vault_keep_commits,
                "last_run_at": existing_sched.get("last_run_at").cloned().unwrap_or(Value::Null),
                "last_status": existing_sched.get("last_status").cloned().unwrap_or(Value::Null),
                "trigger": existing_sched.get("trigger").cloned().unwrap_or(Value::Null),
            }),
        );
    }
    state
}

/// Resolve backup destinations from `[backup]` config (defaulting to `<data_dir>/backups`).
pub fn configured_backup_dests(config: &ChronicleConfig) -> Vec<PathBuf> {
    let dests: Vec<PathBuf> = config
        .backup
        .dest
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(crate::config::expand_tilde)
        .collect();
    if dests.is_empty() {
        vec![config.data_dir.join("backups")]
    } else {
        dests
    }
}

/// Resolve transcript replay backup destinations from `[backup]` config (falling back to `dests`).
pub fn configured_transcript_dests(config: &ChronicleConfig, fallback: &[PathBuf]) -> Vec<PathBuf> {
    let dests: Vec<PathBuf> = config
        .backup
        .transcript_dest
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(crate::config::expand_tilde)
        .collect();
    if dests.is_empty() {
        fallback.to_vec()
    } else {
        dests
    }
}

/// Return the persisted `scheduler.last_run_at` (or latest `chronicle.*.last_success_at`) timestamp, if any.
pub fn last_backup_run_at(config: &ChronicleConfig) -> Option<String> {
    let state = load_sync_state(config);
    if let Some(ts) = state
        .get("scheduler")
        .and_then(|s| s.get("last_run_at"))
        .and_then(Value::as_str)
        && !ts.trim().is_empty()
    {
        return Some(ts.to_string());
    }
    state
        .get("chronicle")
        .and_then(Value::as_object)
        .and_then(|map| {
            map.values()
                .filter_map(|v| v.get("last_success_at").and_then(Value::as_str))
                .filter(|s| !s.trim().is_empty())
                .max()
                .map(str::to_string)
        })
}

/// Check whether a scheduled in-daemon backup is due right now:
/// - Immediately due if any configured external destination has `pending_catchup == true`
///   and its volume is now mounted (automatic reattach catch-up!).
/// - Otherwise due when `interval_hours` has elapsed since `scheduler.last_run_at`
///   (falling back to the latest `chronicle.*.last_success_at` so migrating from cron/launchd
///   never triggers a redundant immediate duplicate backup).
pub fn backup_schedule_due(config: &ChronicleConfig) -> bool {
    let state = load_sync_state(config);
    let dests = configured_backup_dests(config);
    let is_unmounted_catchup = |entry: &Value| -> bool {
        let pending = entry
            .get("pending_catchup")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let status = entry.get("last_status").and_then(Value::as_str);
        // Only fast-track catch-up after an unmounted skip (never after a mounted write error).
        pending && status != Some("error")
    };
    if let Some(ch_map) = state.get("chronicle").and_then(Value::as_object) {
        for d in &dests {
            let key = d.to_string_lossy();
            if let Some(entry) = ch_map.get(key.as_ref())
                && is_unmounted_catchup(entry)
                && is_mount_available(d)
            {
                return true;
            }
        }
    }
    if config.backup.include_transcripts
        && let Some(tr_map) = state.get("transcript_replays").and_then(Value::as_object)
    {
        for d in configured_transcript_dests(config, &dests) {
            let key = d.to_string_lossy();
            if let Some(entry) = tr_map.get(key.as_ref())
                && is_unmounted_catchup(entry)
                && is_mount_available(&d)
            {
                return true;
            }
        }
    }

    let Some(last_s) = last_backup_run_at(config) else {
        return true;
    };
    let Ok(last_dt) = chrono::DateTime::parse_from_rfc3339(&last_s) else {
        return true;
    };
    let elapsed_secs = (Utc::now() - last_dt.with_timezone(&Utc)).num_seconds();
    elapsed_secs >= (config.backup.interval_hours.max(1) as i64) * 3600
}

/// Cross-process single-flight lock for scheduled & CLI backups (`<data_dir>/.backup.lock`).
/// Uses `flock(LOCK_EX | LOCK_NB)` on Unix and `share_mode(0)` on Windows via [`crate::daemon::FileLock`].
pub struct BackupRunLock {
    _lock: crate::daemon::FileLock,
}

impl BackupRunLock {
    pub fn try_acquire(data_dir: &Path) -> Result<Option<Self>> {
        let lock_path = data_dir.join(".backup.lock");
        Ok(crate::daemon::FileLock::try_acquire_exclusive(&lock_path)?
            .map(|lock| Self { _lock: lock }))
    }
}

/// Run a full configured 3-2-1 backup cycle inside the daemon (single-flight locked, fail-forward).
pub fn run_scheduled_backup(config: &ChronicleConfig) -> Result<Value> {
    let Some(_lock) = BackupRunLock::try_acquire(&config.data_dir)? else {
        return Ok(json!({
            "skipped": true,
            "reason": "backup_already_running",
        }));
    };

    let dests = configured_backup_dests(config);
    let mut out = Map::new();
    let mut had_error = false;
    let mut had_partial = false;

    match backup_chronicle(
        config,
        &dests,
        config.backup.keep_daily.max(1),
        config.backup.keep_weekly.max(1),
        config.backup.include_slim,
    ) {
        Ok(v) => {
            if let Some(arr) = v.get("destinations").and_then(Value::as_array) {
                for item in arr {
                    match item.get("status").and_then(Value::as_str) {
                        Some("ok") => {
                            if config.backup.restrict_permissions
                                && let Some(dst) = item.get("destination").and_then(Value::as_str)
                            {
                                let snap_path = Path::new(dst);
                                restrict_tree_permissions(snap_path);
                                if let Some(chron_dir) = snap_path.parent() {
                                    restrict_tree_permissions(chron_dir);
                                }
                            }
                        }
                        Some("skipped_unmounted") => had_partial = true,
                        _ => had_error = true,
                    }
                }
            }
            out.insert("chronicle".into(), v);
        }
        Err(e) => {
            had_error = true;
            out.insert(
                "chronicle".into(),
                json!({ "status": "error", "error": e.to_string() }),
            );
        }
    }

    if config.backup.include_transcripts {
        let tr_dests = configured_transcript_dests(config, &dests);
        match backup_transcript_replays(config, &tr_dests) {
            Ok(v) => {
                if let Some(arr) = v.get("destinations").and_then(Value::as_array) {
                    for item in arr {
                        match item.get("status").and_then(Value::as_str) {
                            Some("ok") => {}
                            Some("skipped_unmounted") => had_partial = true,
                            _ => had_error = true,
                        }
                    }
                }
                out.insert("transcript_replays".into(), v);
            }
            Err(e) => {
                had_error = true;
                out.insert(
                    "transcript_replays".into(),
                    json!({ "status": "error", "error": e.to_string() }),
                );
            }
        }
    }

    if let Some(ref vraw) = config.backup.vault_dir
        && !vraw.trim().is_empty()
    {
        match sync_offsite_vault(
            config,
            &crate::config::expand_tilde(vraw.trim()),
            config.backup.vault_push,
            config.backup.vault_replays,
        ) {
            Ok(v) => {
                out.insert("offsite_vault".into(), v);
            }
            Err(e) => {
                had_partial = true;
                out.insert(
                    "offsite_vault".into(),
                    json!({ "status": "error", "error": e.to_string() }),
                );
            }
        }
    }

    let status = if had_error {
        "error"
    } else if had_partial {
        "partial"
    } else {
        "ok"
    };
    let ran_at = now_utc_iso();
    let mut state = load_sync_state(config);
    if let Some(obj) = state.as_object_mut() {
        obj.insert(
            "scheduler".into(),
            json!({
                "last_run_at": ran_at,
                "last_status": status,
                "trigger": "daemon",
            }),
        );
    }
    let _ = save_sync_state(config, &state);
    if !had_error && !had_partial {
        // Delayed post-migration backup cleanup & dead temp-file sweep (Issue #38):
        // strictly gated on grace window >= pre_migration_retention_days + clean verify + newer regular backup.
        if let Ok(gc_res) = run_stale_artifact_gc(config, true, false) {
            out.insert("delayed_gc".into(), gc_res);
        }
    }
    out.insert("scheduler_status".into(), json!(status));
    out.insert("ran_at".into(), json!(ran_at));
    Ok(Value::Object(out))
}

fn dir_or_file_size(p: &Path) -> u64 {
    if p.is_symlink() {
        return 0;
    }
    if p.is_file() {
        return fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0u64;
    if let Ok(rd) = fs::read_dir(p) {
        for e in rd.flatten() {
            total += dir_or_file_size(&e.path());
        }
    }
    total
}

fn entry_timestamp_utc(p: &Path) -> Option<chrono::DateTime<Utc>> {
    if p.is_dir() {
        let mpath = p.join("manifest.json");
        if let Ok(raw) = fs::read_to_string(&mpath)
            && let Ok(v) = serde_json::from_str::<Value>(&raw)
            && let Some(ts) = v["created_at"].as_str()
            && let Ok(dt) = chrono::DateTime::parse_from_rfc3339(ts)
        {
            return Some(dt.with_timezone(&Utc));
        }
    }
    fs::metadata(p)
        .ok()
        .and_then(|m| m.modified().ok())
        .map(chrono::DateTime::<Utc>::from)
}

fn verified_regular_backup_timestamp(
    snap_dir: &Path,
    verify_sha256: bool,
) -> Option<chrono::DateTime<Utc>> {
    let name = snap_dir.file_name().and_then(|s| s.to_str()).unwrap_or("");
    if name.starts_with('.') {
        return None;
    }
    let smeta = fs::symlink_metadata(snap_dir).ok()?;
    if smeta.file_type().is_symlink() || !smeta.is_dir() {
        return None;
    }
    let mpath = snap_dir.join("manifest.json");
    let raw = fs::read_to_string(&mpath).ok()?;
    let manifest: Value = serde_json::from_str(&raw).ok()?;
    if manifest["integrity_check"].as_str() != Some("ok") {
        return None;
    }
    let ts = manifest["created_at"].as_str()?;
    let dt = chrono::DateTime::parse_from_rfc3339(ts)
        .ok()?
        .with_timezone(&Utc);
    let arts = manifest["artifacts"].as_object()?;
    for cand_name in [
        "chronicle.db.zst",
        "chronicle.db.gz",
        "chronicle-slim.db.zst",
        "chronicle-slim.db.gz",
        "chronicle.db",
    ] {
        let Some(entry) = arts.get(cand_name) else {
            continue;
        };
        let Some(exp_sha) = entry["sha256"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let exp_size = entry["size_bytes"].as_u64().unwrap_or(0);
        let p = snap_dir.join(cand_name);
        let Ok(ameta) = fs::symlink_metadata(&p) else {
            continue;
        };
        if ameta.file_type().is_symlink() || !ameta.is_file() || ameta.len() == 0 {
            continue;
        }
        if exp_size > 0 && ameta.len() != exp_size {
            continue;
        }
        if !verify_sha256 || sha256_file(&p).ok().as_deref() == Some(exp_sha) {
            return Some(dt);
        }
    }
    None
}

fn latest_regular_backup_timestamp(
    config: &ChronicleConfig,
    verify_sha256: bool,
) -> Option<chrono::DateTime<Utc>> {
    let mut newest: Option<chrono::DateTime<Utc>> = None;
    let mut roots = vec![config.data_dir.join("backups").join("chronicle")];
    for d in configured_backup_dests(config) {
        let c = d.join("chronicle");
        if !roots.contains(&c) {
            roots.push(c);
        }
    }
    for root in roots {
        let Ok(rd) = fs::read_dir(&root) else {
            continue;
        };
        let mut snaps: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        // Sort newest-first so we verify at most ONE archive per root (and never scan 20+
        // older snapshots across external HDDs on `kiroku doctor`!).
        snaps.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
        for p in snaps {
            if let Some(dt) = verified_regular_backup_timestamp(&p, verify_sha256) {
                if newest.is_none_or(|cur| dt > cur) {
                    newest = Some(dt);
                }
                break;
            }
        }
        if verify_sha256 && newest.is_some() {
            // One SHA-256-verified newest snapshot on the primary local root is sufficient
            // unless we need a newer one from another root; break early to avoid spinning up
            // cold USB/HDD mirrors unnecessarily.
            break;
        }
    }
    newest
}

fn is_stale_temp_artifact(name: &str) -> bool {
    name.starts_with(".kiroku-backup-stage-")
        || name.starts_with(".kiroku-demote-")
        || name.starts_with(".kiroku-restore-")
        || name.starts_with(".staging-")
        || name.starts_with(".maintenance_cache.") && name.ends_with(".tmp")
        || name.starts_with(".latest.json.tmp.")
        || name.starts_with(".sync_state.json.tmp.")
        || name.starts_with(".manifest.json.tmp.")
}

fn trailing_pid_is_alive(name: &str) -> bool {
    #[cfg(unix)]
    {
        let tail = name
            .rsplit(['-', '.'])
            .next()
            .and_then(|s| s.parse::<libc::pid_t>().ok());
        if let Some(pid) = tail
            && pid > 1
        {
            let rc = unsafe { libc::kill(pid, 0) };
            if rc == 0 {
                return true;
            }
            if let Some(err) = std::io::Error::last_os_error().raw_os_error()
                && err == libc::EPERM
            {
                return true;
            }
        }
        false
    }
    #[cfg(not(unix))]
    {
        let _ = name;
        false
    }
}

fn safe_remove_non_symlink(p: &Path) -> bool {
    let Ok(meta) = fs::symlink_metadata(p) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return false;
    }
    if meta.is_dir() {
        fs::remove_dir_all(p).is_ok()
    } else {
        fs::remove_file(p).is_ok()
    }
}

/// Inspect stale artifacts under `<data_dir>` (`backups/pre-migration/`, dead `>1h` temp files,
/// and scratch `extracted/` directory) without deleting anything (Issue #38).
pub fn inspect_stale_artifacts(config: &ChronicleConfig) -> Value {
    run_stale_artifact_gc(config, false, false).unwrap_or_else(|e| {
        json!({
            "error": e.to_string(),
        })
    })
}

/// Inspect or safely prune stale artifacts under `<data_dir>` (Issue #38).
///
/// **Three Ironclad Safety Gates** for `backups/pre-migration/` auto-pruning:
/// 1. `config.backup.pre_migration_retention_days > 0` AND snapshot age >= retention days,
/// 2. Live `verify_integrity_for_agent(..., include_raw=true)` passes with `anomaly_count == 0`
///    (computed lazily ONLY when at least one pre-migration snapshot passes Gates 1 & 3 so
///    `kiroku doctor` stays fast ~50 ms when nothing is ripe for pruning!),
/// 3. At least one SHA-256-verified regular backup snapshot exists that is strictly newer than the pre-migration snapshot.
///
/// Never touches `models/`, active DB files, symlinks, live-lock staging dirs, or regular retained snapshots.
/// `extracted/` is ONLY removed when `apply && include_extracted` are both explicitly true.
pub fn run_stale_artifact_gc(
    config: &ChronicleConfig,
    apply: bool,
    include_extracted: bool,
) -> Result<Value> {
    let now = Utc::now();
    let retention_days = config.backup.pre_migration_retention_days;

    let mut pre_mig_total_bytes = 0u64;
    let mut pre_mig_eligible = Vec::new();
    let mut pre_mig_preserved = Vec::new();
    let mut pre_mig_pruned = Vec::new();
    let mut freed_bytes = 0u64;

    // Collect pre-migration entries first so we ONLY run SHA-256 backup hashing and O(raw_index)
    // integrity verification if at least one candidate actually passed Gate 1 (age >= retention_days)!
    let mut raw_pre_entries: Vec<(PathBuf, String, u64, Option<chrono::DateTime<Utc>>, u64)> =
        Vec::new();
    let pre_root = config.data_dir.join("backups").join("pre-migration");
    if pre_root.is_dir()
        && let Ok(rd) = fs::read_dir(&pre_root)
    {
        let mut paths: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        paths.sort();
        for p in paths {
            let Some(name) = p.file_name().and_then(|s| s.to_str()).map(str::to_string) else {
                continue;
            };
            if fs::symlink_metadata(&p)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
            {
                continue;
            }
            let sz = dir_or_file_size(&p);
            pre_mig_total_bytes += sz;
            let age_dt = entry_timestamp_utc(&p);
            let age_days = age_dt
                .map(|dt| (now - dt).num_seconds().max(0) as u64 / 86_400)
                .unwrap_or(0);
            raw_pre_entries.push((p, name, sz, age_dt, age_days));
        }
    }

    let has_aged_pre_mig = retention_days > 0
        && raw_pre_entries
            .iter()
            .any(|(_, _, _, _, age_days)| *age_days >= retention_days);
    // Only pay SHA-256 hashing of the newest regular backup when an aged pre-migration snapshot
    // is actually eligible for pruning (fast manifest+size check otherwise so `doctor` stays <100ms!).
    let latest_regular = latest_regular_backup_timestamp(config, has_aged_pre_mig);

    let pre_entries: Vec<(PathBuf, String, u64, u64, bool)> = raw_pre_entries
        .into_iter()
        .map(|(p, name, sz, age_dt, age_days)| {
            let has_newer_regular = age_dt.is_some_and(|dt| latest_regular.is_some_and(|r| r > dt));
            (p, name, sz, age_days, has_newer_regular)
        })
        .collect();

    let needs_integrity_verify = retention_days > 0
        && pre_entries
            .iter()
            .any(|(_, _, _, age_days, has_newer)| *age_days >= retention_days && *has_newer);

    let db_verified_clean: Option<bool> = if needs_integrity_verify {
        let ok = if config.db_path().is_file() {
            Connection::open_with_flags(
                config.db_path(),
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .ok()
            .and_then(|conn| {
                let _ = conn.busy_timeout(Duration::from_secs(5));
                crate::integrity::verify_integrity_for_agent(
                    &conn,
                    &config.data_dir,
                    config.integrity_key.as_deref(),
                    None,
                    true,
                    None,
                )
                .ok()
            })
            .is_some_and(|v| {
                v["ok"].as_bool() == Some(true) && v["anomaly_count"].as_u64() == Some(0)
            })
        } else {
            false
        };
        Some(ok)
    } else {
        None
    };

    for (p, name, sz, age_days, has_newer_regular) in pre_entries {
        let reason_blocked: Option<&str> = if retention_days == 0 {
            Some("retention_disabled")
        } else if age_days < retention_days {
            Some("within_grace_window")
        } else if !has_newer_regular {
            Some("no_newer_regular_backup")
        } else if db_verified_clean != Some(true) {
            Some("integrity_not_verified_clean")
        } else {
            None
        };

        if let Some(reason) = reason_blocked {
            pre_mig_preserved.push(json!({
                "name": name,
                "size_bytes": sz,
                "age_days": age_days,
                "reason": reason,
            }));
        } else {
            pre_mig_eligible.push(json!({
                "name": name,
                "size_bytes": sz,
                "age_days": age_days,
            }));
            if apply && safe_remove_non_symlink(&p) {
                freed_bytes += sz;
                pre_mig_pruned.push(name);
            }
        }
    }

    // Check active restore / backup locks before sweeping staging dirs so a slow live backup or
    // restore running >1h is NEVER deleted underneath an active process!
    let backup_lock_active =
        crate::daemon::FileLock::try_acquire_exclusive(&config.data_dir.join(".backup.lock"))
            .ok()
            .flatten()
            .is_none();
    let restore_lock_active = crate::daemon::FileLock::try_acquire_exclusive(
        &crate::daemon::restore_lock_path(&config.data_dir),
    )
    .ok()
    .flatten()
    .is_none();

    // Dead temporary files / abandoned staging dirs older than 1 hour
    let mut temp_candidates = Vec::new();
    let mut temp_total_bytes = 0u64;
    let mut temp_pruned = Vec::new();
    let temp_cutoff = now - chrono::Duration::hours(1);
    for scan_dir in [
        config.data_dir.clone(),
        config.data_dir.join("backups"),
        config.data_dir.join("backups").join("chronicle"),
    ] {
        let Ok(rd) = fs::read_dir(&scan_dir) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !is_stale_temp_artifact(name) {
                continue;
            }
            if fs::symlink_metadata(&p)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
            {
                continue;
            }
            if backup_lock_active
                && (name.starts_with(".kiroku-backup-stage-")
                    || name.starts_with(".kiroku-demote-")
                    || name.starts_with(".staging-"))
            {
                continue;
            }
            if restore_lock_active && name.starts_with(".kiroku-restore-") {
                continue;
            }
            if trailing_pid_is_alive(name) {
                continue;
            }
            if let Some(dt) = entry_timestamp_utc(&p)
                && dt < temp_cutoff
            {
                let sz = dir_or_file_size(&p);
                temp_total_bytes += sz;
                temp_candidates.push(json!({
                    "path": p.to_string_lossy(),
                    "size_bytes": sz,
                }));
                if apply && safe_remove_non_symlink(&p) {
                    freed_bytes += sz;
                    temp_pruned.push(p.to_string_lossy().to_string());
                }
            }
        }
    }

    // Scratch `extracted/` directory (reported always; deleted ONLY on explicit `--apply --include-extracted`)
    let extracted_dir = config.extracted_dir();
    let extracted_is_real_dir = fs::symlink_metadata(&extracted_dir)
        .map(|m| !m.file_type().is_symlink() && m.is_dir())
        .unwrap_or(false);
    let extracted_bytes = if extracted_is_real_dir {
        dir_or_file_size(&extracted_dir)
    } else {
        0
    };
    let mut extracted_pruned = false;
    if apply
        && include_extracted
        && extracted_is_real_dir
        && safe_remove_non_symlink(&extracted_dir)
    {
        freed_bytes += extracted_bytes;
        extracted_pruned = true;
    }

    Ok(json!({
        "applied": apply,
        "retention_days": retention_days,
        "db_verified_clean": db_verified_clean,
        "has_regular_backup": latest_regular.is_some(),
        "pre_migration": {
            "total_bytes": pre_mig_total_bytes,
            "eligible": pre_mig_eligible,
            "preserved": pre_mig_preserved,
            "pruned": pre_mig_pruned,
        },
        "stale_temp": {
            "total_bytes": temp_total_bytes,
            "candidates": temp_candidates,
            "pruned": temp_pruned,
        },
        "extracted_scratch": {
            "exists": extracted_is_real_dir,
            "size_bytes": extracted_bytes,
            "pruned": extracted_pruned,
        },
        "freed_bytes": freed_bytes,
    }))
}

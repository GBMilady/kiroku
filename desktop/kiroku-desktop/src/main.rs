#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kiroku_desktop_data::{
    AgentIdentity, AppUpdateInfo, AppUpdateInstallResult, AvatarSaveResult,
    BackfillDiscoverSnapshot, BackfillRunRequest, BackfillRunResult, BackupRunResult,
    BootPreflightStatus, CausalGraph, ChainVerifyResult, ChapterDetail, CliActionResult,
    ConfigSaveRequest, ConfigSaveResult, CoreRevisionRow, CoreSectionRow, CustomMcpApplyRequest,
    DaemonControlResult, DesktopStore, EmbedderCatalogSnapshot, EmbedderDownloadResult, EpisodeRow,
    FactRow, GraphNodeDetail, HmacProvisionRequest, HmacProvisionResult, HttpTokenCopyResult,
    HubNode, IndexProgressSnapshot, InitRequest, InitResult, ItemEvidenceDetails,
    LocateStoreResult, OpsSnapshot, OverviewStats, PickedAvatarImage, PostUpdateReconcileResult,
    PostUpdateState, RawTurnRow, RedactedConfigSnapshot, RigorSnapshot, SetupStatusSnapshot,
    SleepStateSnapshot, SplashSyncResult, SpotlightResponse, TailscaleStatus,
    clear_ephemeral_clipboard_on_exit, open_verified_github_url, read_avatar_source_image,
    run_live_event_loop_for_store,
};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};

const TRAY_MONO_TEMPLATE_PNG: &[u8] = include_bytes!("../icons/tray-mono-template.png");
const TRAY_MONO_LIGHT_PNG: &[u8] = include_bytes!("../icons/tray-mono-light.png");
const TRAY_MONO_DARK_PNG: &[u8] = include_bytes!("../icons/tray-mono-dark.png");
const TRAY_COLOR_LIGHT_PNG: &[u8] = include_bytes!("../icons/tray-color-light.png");
const TRAY_COLOR_DARK_PNG: &[u8] = include_bytes!("../icons/tray-color-dark.png");

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct DesktopPrefs {
    #[serde(default = "default_system")]
    ui_theme: String, // "system" | "dark" | "light"
    #[serde(default = "default_monochrome")]
    tray_style: String, // "monochrome" | "colored"
    #[serde(default = "default_system")]
    tray_mode: String, // "system" | "dark" | "light"
}

fn default_system() -> String {
    "system".to_string()
}

fn default_monochrome() -> String {
    "monochrome".to_string()
}

impl Default for DesktopPrefs {
    fn default() -> Self {
        Self {
            ui_theme: default_system(),
            tray_style: default_monochrome(),
            tray_mode: default_system(),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct StatusBadgeState {
    kind: String, // "none" | "update" | "alert"
    tooltip: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
struct AppearanceSnapshot {
    ui_theme: String,
    tray_style: String,
    tray_mode: String,
    os_app_theme: String,
    os_tray_theme: String,
    platform: &'static str,
}

#[derive(Debug, Clone, serde::Serialize)]
struct OsThemeEvent {
    os_app_theme: String,
    os_tray_theme: String,
}

struct AppState {
    store: DesktopStore,
    prefs: Mutex<DesktopPrefs>,
    badge: Mutex<StatusBadgeState>,
}

fn prefs_path(data_dir: &std::path::Path) -> std::path::PathBuf {
    data_dir.join(".desktop_prefs.json")
}

fn normalize_ui_theme(v: &str) -> String {
    match v {
        "dark" | "light" | "system" => v.to_string(),
        _ => "system".to_string(),
    }
}

fn normalize_tray_style(v: &str) -> String {
    match v {
        "colored" | "monochrome" => v.to_string(),
        _ => "monochrome".to_string(),
    }
}

fn normalize_tray_mode(v: &str) -> String {
    match v {
        "dark" | "light" | "system" => v.to_string(),
        _ => "system".to_string(),
    }
}

fn load_desktop_prefs(data_dir: &std::path::Path) -> DesktopPrefs {
    let p = prefs_path(data_dir);
    let Ok(raw) = std::fs::read_to_string(&p) else {
        return DesktopPrefs::default();
    };
    let mut parsed: DesktopPrefs = serde_json::from_str(&raw).unwrap_or_default();
    parsed.ui_theme = normalize_ui_theme(&parsed.ui_theme);
    parsed.tray_style = normalize_tray_style(&parsed.tray_style);
    parsed.tray_mode = normalize_tray_mode(&parsed.tray_mode);
    parsed
}

fn save_desktop_prefs(data_dir: &std::path::Path, prefs: &DesktopPrefs) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(data_dir);
    let p = prefs_path(data_dir);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = data_dir.join(format!(
        ".desktop_prefs.{}.{}.tmp",
        std::process::id(),
        nonce
    ));
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        if let Ok(mut f) = opts.open(&tmp)
            && f.write_all(json.as_bytes()).is_ok()
            && f.sync_all().is_ok()
        {
            drop(f);
            let _ = std::fs::rename(&tmp, &p);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// Spawn a host utility command cleanly across platforms:
/// - Windows: applies `CREATE_NO_WINDOW` (`0x08000000`) so background probes never flash a console.
/// - Linux: scrubs AppImage `LD_LIBRARY_PATH` / GIO / GTK overrides so system utilities run cleanly.
fn host_command(program: impl AsRef<std::ffi::OsStr>) -> std::process::Command {
    #[allow(unused_mut)]
    let mut cmd = std::process::Command::new(program);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(target_os = "linux")]
    {
        cmd.env_remove("LD_LIBRARY_PATH")
            .env_remove("GIO_MODULE_DIR")
            .env_remove("GSETTINGS_SCHEMA_DIR")
            .env_remove("GTK_PATH")
            .env_remove("GTK_EXE_PREFIX")
            .env_remove("GDK_PIXBUF_MODULE_FILE")
            .env_remove("GDK_PIXBUF_MODULEDIR");
    }
    cmd
}

/// Cross-OS system appearance detector.
/// On Windows, `for_tray == true` reads `SystemUsesLightTheme` (taskbar/tray) while
/// `for_tray == false` reads `AppsUseLightTheme` (application surfaces).
fn detect_os_theme_dark(for_tray: bool) -> bool {
    #[cfg(target_os = "macos")]
    {
        let _ = for_tray;
        let out = host_command("defaults")
            .args(["read", "-g", "AppleInterfaceStyle"])
            .output();
        matches!(
            out,
            Ok(o) if o.status.success()
                && String::from_utf8_lossy(&o.stdout).trim().eq_ignore_ascii_case("dark")
        )
    }

    #[cfg(target_os = "windows")]
    {
        let key = if for_tray {
            "SystemUsesLightTheme"
        } else {
            "AppsUseLightTheme"
        };
        let out = host_command("reg")
            .args([
                "query",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
                "/v",
                key,
            ])
            .output();
        if let Ok(o) = out
            && o.status.success()
        {
            let txt = String::from_utf8_lossy(&o.stdout);
            if txt.contains("0x0") {
                return true;
            }
            if txt.contains("0x1") {
                return false;
            }
        }
        true
    }

    #[cfg(target_os = "linux")]
    {
        let _ = for_tray;
        if let Ok(o) = host_command("gsettings")
            .args(["get", "org.gnome.desktop.interface", "color-scheme"])
            .output()
            && o.status.success()
        {
            let txt = String::from_utf8_lossy(&o.stdout).to_lowercase();
            if txt.contains("prefer-dark") {
                return true;
            }
            if txt.contains("prefer-light") || txt.contains("default") {
                return false;
            }
        }
        if let Ok(o) = host_command("gsettings")
            .args(["get", "org.gnome.desktop.interface", "gtk-theme"])
            .output()
            && o.status.success()
        {
            let txt = String::from_utf8_lossy(&o.stdout).to_lowercase();
            return txt.contains("dark");
        }
        if let Ok(home) = std::env::var("HOME")
            && let Ok(kde) = std::fs::read_to_string(format!("{home}/.config/kdeglobals"))
        {
            for line in kde.lines() {
                if let Some(rest) = line.strip_prefix("ColorScheme=") {
                    return rest.to_lowercase().contains("dark");
                }
            }
        }
        true
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        let _ = for_tray;
        true
    }
}

fn appearance_snapshot(prefs: &DesktopPrefs) -> AppearanceSnapshot {
    AppearanceSnapshot {
        ui_theme: prefs.ui_theme.clone(),
        tray_style: prefs.tray_style.clone(),
        tray_mode: prefs.tray_mode.clone(),
        os_app_theme: if detect_os_theme_dark(false) {
            "dark".to_string()
        } else {
            "light".to_string()
        },
        os_tray_theme: if detect_os_theme_dark(true) {
            "dark".to_string()
        } else {
            "light".to_string()
        },
        platform: std::env::consts::OS,
    }
}

fn composite_dot_rgba(
    rgba: &mut [u8],
    dims: (u32, u32),
    center: (f32, f32),
    dot_r: f32,
    halo_r: f32,
    dot_rgb: [u8; 3],
) {
    let (width, height) = dims;
    let (cx, cy) = center;
    for y in 0..height {
        for x in 0..width {
            let dx = x as f32 + 0.5 - cx;
            let dy = y as f32 + 0.5 - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            let idx = ((y * width + x) * 4) as usize;
            if dist <= dot_r + 0.8 {
                let cov = ((dot_r + 0.8 - dist) / 1.4).clamp(0.0, 1.0);
                // Knock out underlying pixels inside the dot then draw clean anti-aliased dot
                let dst_a = (rgba[idx + 3] as f32 / 255.0) * (1.0 - cov);
                let out_a = cov + dst_a;
                if out_a > 0.001 {
                    for c in 0..3 {
                        let premul = dot_rgb[c] as f32 * cov + rgba[idx + c] as f32 * dst_a;
                        rgba[idx + c] = (premul / out_a).round().clamp(0.0, 255.0) as u8;
                    }
                    rgba[idx + 3] = (out_a * 255.0).round().clamp(0.0, 255.0) as u8;
                }
            } else if dist <= halo_r {
                // Subtle transparent cutout ring around the dot so it stays crisp over the top-right bracket
                let ring_t =
                    ((dist - (dot_r + 0.8)) / (halo_r - (dot_r + 0.8)).max(0.5)).clamp(0.0, 1.0);
                let keep = ring_t * ring_t;
                rgba[idx + 3] = ((rgba[idx + 3] as f32) * keep).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
}

fn build_tray_image(
    prefs: &DesktopPrefs,
    badge_kind: &str,
) -> Result<(Image<'static>, bool), String> {
    let has_badge = matches!(badge_kind, "update" | "alert");
    let os_dark = detect_os_theme_dark(true);
    let dark_bar = match prefs.tray_mode.as_str() {
        "dark" => true,
        "light" => false,
        _ => os_dark,
    };

    let (base_bytes, use_template): (&[u8], bool) =
        match (prefs.tray_style.as_str(), prefs.tray_mode.as_str()) {
            ("monochrome", "system") => {
                #[cfg(target_os = "macos")]
                {
                    if has_badge {
                        // Disable template mode only while a colored status dot is active so macOS
                        // preserves the cyan/amber dot color while matching the menu bar contrast.
                        (
                            if dark_bar {
                                TRAY_MONO_LIGHT_PNG
                            } else {
                                TRAY_MONO_DARK_PNG
                            },
                            false,
                        )
                    } else {
                        (TRAY_MONO_TEMPLATE_PNG, true)
                    }
                }
                #[cfg(not(target_os = "macos"))]
                {
                    (
                        if dark_bar {
                            TRAY_MONO_LIGHT_PNG
                        } else {
                            TRAY_MONO_DARK_PNG
                        },
                        false,
                    )
                }
            }
            ("monochrome", "dark") => (TRAY_MONO_LIGHT_PNG, false),
            ("monochrome", "light") => (TRAY_MONO_DARK_PNG, false),
            ("colored", _) => (
                if dark_bar {
                    TRAY_COLOR_LIGHT_PNG
                } else {
                    TRAY_COLOR_DARK_PNG
                },
                false,
            ),
            _ => (
                TRAY_MONO_TEMPLATE_PNG,
                cfg!(target_os = "macos") && !has_badge,
            ),
        };

    let decoded = Image::from_bytes(base_bytes).map_err(|e| e.to_string())?;
    let w = decoded.width();
    let h = decoded.height();
    let mut rgba = decoded.rgba().to_vec();

    if has_badge {
        let dot_rgb = match badge_kind {
            "alert" => [249, 115, 22], // crisp tactical orange-amber
            _ => {
                if dark_bar {
                    [34, 211, 238] // luminous cyan on dark bar
                } else {
                    [2, 132, 199] // deep cobalt-cyan on light bar
                }
            }
        };
        let cx = w as f32 * 0.82;
        let cy = h as f32 * 0.18;
        let dot_r = w as f32 * 0.145;
        let halo_r = w as f32 * 0.21;
        composite_dot_rgba(&mut rgba, (w, h), (cx, cy), dot_r, halo_r, dot_rgb);
    }

    Ok((Image::new_owned(rgba, w, h), use_template))
}

#[cfg(target_os = "windows")]
fn build_windows_overlay_dot(badge_kind: &str) -> Image<'static> {
    let size = 16u32;
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let dot_rgb = match badge_kind {
        "alert" => [249, 115, 22],
        _ => [34, 211, 238],
    };
    // Crisp dark rim + bright colored center dot for Windows 11 taskbar overlay
    composite_dot_rgba(&mut rgba, (size, size), (8.0, 8.0), 6.8, 7.6, [12, 18, 28]);
    composite_dot_rgba(&mut rgba, (size, size), (8.0, 8.0), 5.2, 5.2, dot_rgb);
    Image::new_owned(rgba, size, size)
}

fn apply_tray_and_dock_visuals(
    app: &tauri::AppHandle,
    prefs: &DesktopPrefs,
    badge: &StatusBadgeState,
) {
    if let Some(tray) = app.tray_by_id("kiroku-tray") {
        if let Ok((img, is_template)) = build_tray_image(prefs, &badge.kind) {
            #[cfg(target_os = "macos")]
            {
                if is_template {
                    let _ = tray.set_icon_templated(Some(img));
                } else {
                    let _ = tray.set_icon(Some(img));
                }
            }
            #[cfg(not(target_os = "macos"))]
            {
                let _ = is_template;
                let _ = tray.set_icon(Some(img));
            }
        }
        let tip = badge
            .tooltip
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("Kiroku Chronicle");
        let _ = tray.set_tooltip(Some(tip));
    }

    if let Some(win) = app.get_webview_window("main") {
        let _has_badge = matches!(badge.kind.as_str(), "update" | "alert");
        #[cfg(target_os = "macos")]
        {
            let label = match badge.kind.as_str() {
                "alert" => Some("!".to_string()),
                "update" => Some("•".to_string()),
                _ => None,
            };
            let _ = win.set_badge_label(label);
        }
        #[cfg(target_os = "linux")]
        {
            let _ = win.set_badge_count(if _has_badge { Some(1) } else { None });
        }
        #[cfg(target_os = "windows")]
        {
            if _has_badge {
                let _ = win.set_overlay_icon(Some(build_windows_overlay_dot(&badge.kind)));
            } else {
                let _ = win.set_overlay_icon(None);
            }
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        let _ = (win, _has_badge);
    }
}

fn apply_native_window_theme(window: &tauri::WebviewWindow, ui_theme: &str) {
    let target = match ui_theme {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None, // System sync across macOS, Windows, and Linux
    };
    let _ = window.set_theme(target);
}

#[tauri::command]
fn show_main_window(window: tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
fn set_window_theme(window: tauri::WebviewWindow, theme: String) {
    apply_native_window_theme(&window, &theme);
}

#[tauri::command]
fn get_appearance_prefs(state: State<'_, AppState>) -> AppearanceSnapshot {
    let prefs = state.prefs.lock().map(|g| g.clone()).unwrap_or_default();
    appearance_snapshot(&prefs)
}

#[tauri::command]
fn set_appearance_prefs(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, AppState>,
    ui_theme: Option<String>,
    tray_style: Option<String>,
    tray_mode: Option<String>,
) -> AppearanceSnapshot {
    let updated = {
        let mut guard = state.prefs.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(t) = ui_theme {
            guard.ui_theme = normalize_ui_theme(&t);
        }
        if let Some(s) = tray_style {
            guard.tray_style = normalize_tray_style(&s);
        }
        if let Some(m) = tray_mode {
            guard.tray_mode = normalize_tray_mode(&m);
        }
        guard.clone()
    };
    save_desktop_prefs(&state.store.data_dir(), &updated);
    apply_native_window_theme(&window, &updated.ui_theme);
    let badge = state.badge.lock().map(|g| g.clone()).unwrap_or_default();
    apply_tray_and_dock_visuals(&app, &updated, &badge);
    appearance_snapshot(&updated)
}

#[derive(Debug, Clone, serde::Serialize)]
struct AutostartStatus {
    app_enabled: bool,
    daemon_enabled: bool,
    app_mechanism: String,
    daemon_mechanism: String,
    app_entry_path: String,
    daemon_entry_path: String,
    daemon_bin_resolved: Option<String>,
}

#[cfg(target_os = "macos")]
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

fn current_app_executable() -> Result<std::path::PathBuf, String> {
    #[cfg(target_os = "linux")]
    if let Some(appimage) = std::env::var_os("APPIMAGE")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_file() && !p.to_string_lossy().starts_with("/tmp/.mount_"))
    {
        return Ok(appimage);
    }
    std::env::current_exe().map_err(|e| format!("unable to resolve app executable: {e}"))
}

#[cfg(target_os = "macos")]
fn macos_launch_agents_dir() -> Result<std::path::PathBuf, String> {
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    Ok(std::path::PathBuf::from(home).join("Library/LaunchAgents"))
}

#[cfg(target_os = "linux")]
fn linux_xdg_config_dir() -> Result<std::path::PathBuf, String> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME")
        && !xdg.trim().is_empty()
    {
        return Ok(std::path::PathBuf::from(xdg));
    }
    let home = std::env::var("HOME").map_err(|_| "HOME is not set".to_string())?;
    Ok(std::path::PathBuf::from(home).join(".config"))
}

#[cfg(target_os = "windows")]
fn windows_run_key_present(value_name: &str) -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("reg")
        .args([
            "query",
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
            "/v",
            value_name,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    matches!(out, Ok(o) if o.status.success())
}

#[cfg(target_os = "windows")]
fn windows_set_run_key(value_name: &str, command: Option<&str>) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = match command {
        Some(cmd) => std::process::Command::new("reg")
            .args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                value_name,
                "/t",
                "REG_SZ",
                "/d",
                cmd,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output(),
        None => std::process::Command::new("reg")
            .args([
                "delete",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                "/v",
                value_name,
                "/f",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output(),
    }
    .map_err(|e| format!("failed to invoke reg.exe: {e}"))?;
    if command.is_some() && !out.status.success() {
        return Err(format!(
            "reg add failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn probe_autostart_status(store: &DesktopStore) -> AutostartStatus {
    let daemon_bin = {
        let raw = store.resolve_kiroku_binary();
        #[cfg(target_os = "linux")]
        let raw = raw.map(|p| {
            let s = p.to_string_lossy();
            let in_appimage = std::env::var_os("APPIMAGE").is_some_and(|v| !v.is_empty());
            if (in_appimage
                || s.starts_with("/tmp/.mount_")
                || s.starts_with("/tmp/appimage_extracted_"))
                && let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty())
            {
                let persistent = std::path::PathBuf::from(home).join(".local/bin/kiroku");
                if persistent.is_file() {
                    return persistent;
                }
            }
            p
        });
        raw.map(|p| p.display().to_string())
    };

    #[cfg(target_os = "macos")]
    {
        let agents = macos_launch_agents_dir().unwrap_or_default();
        let app_plist = agents.join("dev.kiroku.chronicle.plist");
        let daemon_plist = agents.join("com.kiroku.daemon.plist");
        let plist_enabled = |p: &std::path::Path| -> bool {
            let Ok(raw) = std::fs::read_to_string(p) else {
                return false;
            };
            !raw.contains("<key>Disabled</key>\n    <true/>")
                && !raw.contains("<key>Disabled</key><true/>")
        };
        AutostartStatus {
            app_enabled: plist_enabled(&app_plist),
            daemon_enabled: plist_enabled(&daemon_plist),
            app_mechanism: "macOS LaunchAgent".to_string(),
            daemon_mechanism: "macOS LaunchAgent".to_string(),
            app_entry_path: app_plist.display().to_string(),
            daemon_entry_path: daemon_plist.display().to_string(),
            daemon_bin_resolved: daemon_bin,
        }
    }

    #[cfg(target_os = "windows")]
    {
        AutostartStatus {
            app_enabled: windows_run_key_present("KirokuChronicle"),
            daemon_enabled: windows_run_key_present("KirokuDaemon"),
            app_mechanism: "Windows Startup Registry (HKCU\\...\\Run)".to_string(),
            daemon_mechanism: "Windows Startup Registry (HKCU\\...\\Run)".to_string(),
            app_entry_path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\KirokuChronicle"
                .to_string(),
            daemon_entry_path: r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run\KirokuDaemon"
                .to_string(),
            daemon_bin_resolved: daemon_bin,
        }
    }

    #[cfg(target_os = "linux")]
    {
        let cfg = linux_xdg_config_dir().unwrap_or_default();
        let app_entry = cfg.join("autostart/dev.kiroku.chronicle.desktop");
        let sysd_unit = cfg.join("systemd/user/kiroku-daemon.service");
        let daemon_xdg = cfg.join("autostart/kiroku-daemon.desktop");
        let sysd_enabled = host_command("systemctl")
            .args(["--user", "is-enabled", "kiroku-daemon.service"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let use_sysd = sysd_enabled || sysd_unit.exists();
        AutostartStatus {
            app_enabled: app_entry.exists(),
            daemon_enabled: sysd_enabled || daemon_xdg.exists(),
            app_mechanism: "Linux XDG Autostart".to_string(),
            daemon_mechanism: if use_sysd {
                "Linux systemd --user".to_string()
            } else {
                "Linux XDG Autostart".to_string()
            },
            app_entry_path: app_entry.display().to_string(),
            daemon_entry_path: if use_sysd {
                sysd_unit.display().to_string()
            } else {
                daemon_xdg.display().to_string()
            },
            daemon_bin_resolved: daemon_bin,
        }
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
    {
        AutostartStatus {
            app_enabled: false,
            daemon_enabled: false,
            app_mechanism: "Unsupported OS".to_string(),
            daemon_mechanism: "Unsupported OS".to_string(),
            app_entry_path: String::new(),
            daemon_entry_path: String::new(),
            daemon_bin_resolved: daemon_bin,
        }
    }
}

fn apply_autostart_toggle(
    store: &DesktopStore,
    target: &str,
    enabled: bool,
) -> Result<AutostartStatus, String> {
    let data_dir = store.data_dir();
    match target {
        "app" => {
            #[cfg(target_os = "macos")]
            {
                let agents = macos_launch_agents_dir()?;
                let plist = agents.join("dev.kiroku.chronicle.plist");
                if enabled {
                    let exe = current_app_executable()?;
                    std::fs::create_dir_all(&agents)
                        .map_err(|e| format!("failed to create LaunchAgents dir: {e}"))?;
                    let body = format!(
                        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>dev.kiroku.chronicle</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
    </array>
    <key>ProcessType</key>
    <string>Interactive</string>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#,
                        exe = xml_escape(&exe.display().to_string())
                    );
                    std::fs::write(&plist, body)
                        .map_err(|e| format!("failed to write {}: {e}", plist.display()))?;
                } else {
                    let _ = std::process::Command::new("launchctl")
                        .args(["unload", "-w"])
                        .arg(&plist)
                        .output();
                    if plist.exists() {
                        std::fs::remove_file(&plist)
                            .map_err(|e| format!("failed to remove {}: {e}", plist.display()))?;
                    }
                }
            }
            #[cfg(target_os = "windows")]
            {
                if enabled {
                    let exe = current_app_executable()?;
                    let cmd = format!("\"{}\"", exe.display());
                    windows_set_run_key("KirokuChronicle", Some(&cmd))?;
                } else {
                    windows_set_run_key("KirokuChronicle", None)?;
                }
            }
            #[cfg(target_os = "linux")]
            {
                let cfg = linux_xdg_config_dir()?;
                let dir = cfg.join("autostart");
                let entry = dir.join("dev.kiroku.chronicle.desktop");
                if enabled {
                    let exe = current_app_executable()?;
                    std::fs::create_dir_all(&dir)
                        .map_err(|e| format!("failed to create autostart dir: {e}"))?;
                    let body = format!(
                        "[Desktop Entry]\nType=Application\nName=Kiroku Chronicle\nComment=Epistemic autobiographical memory engine desktop companion\nExec=\"{}\"\nIcon=kiroku-chronicle\nTerminal=false\nX-GNOME-Autostart-enabled=true\n",
                        exe.display()
                    );
                    std::fs::write(&entry, body)
                        .map_err(|e| format!("failed to write {}: {e}", entry.display()))?;
                } else if entry.exists() {
                    std::fs::remove_file(&entry)
                        .map_err(|e| format!("failed to remove {}: {e}", entry.display()))?;
                }
            }
        }
        "daemon" => {
            #[cfg(target_os = "macos")]
            {
                let agents = macos_launch_agents_dir()?;
                let plist = agents.join("com.kiroku.daemon.plist");
                if enabled {
                    let kiroku_bin = store.resolve_kiroku_binary().ok_or_else(|| {
                        "kiroku server binary not found on PATH or alongside app".to_string()
                    })?;
                    let logs_dir = data_dir.join("logs");
                    let _ = std::fs::create_dir_all(&logs_dir);
                    std::fs::create_dir_all(&agents)
                        .map_err(|e| format!("failed to create LaunchAgents dir: {e}"))?;
                    let path_env = std::env::var("PATH").unwrap_or_else(|_| {
                        "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin".to_string()
                    });
                    let body = format!(
                        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.kiroku.daemon</string>
    <key>ProgramArguments</key>
    <array>
        <string>{bin}</string>
        <string>daemon</string>
    </array>
    <key>EnvironmentVariables</key>
    <dict>
        <key>PATH</key>
        <string>{path_env}</string>
        <key>KIROKU_DATA_DIR</key>
        <string>{data_dir}</string>
    </dict>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <dict>
        <key>SuccessfulExit</key>
        <false/>
    </dict>
    <key>ThrottleInterval</key>
    <integer>10</integer>
    <key>StandardOutPath</key>
    <string>{stdout_log}</string>
    <key>StandardErrorPath</key>
    <string>{stderr_log}</string>
</dict>
</plist>
"#,
                        bin = xml_escape(&kiroku_bin.display().to_string()),
                        path_env = xml_escape(&path_env),
                        data_dir = xml_escape(&data_dir.display().to_string()),
                        stdout_log =
                            xml_escape(&logs_dir.join("daemon.stdout.log").display().to_string()),
                        stderr_log =
                            xml_escape(&logs_dir.join("daemon.stderr.log").display().to_string()),
                    );
                    std::fs::write(&plist, body)
                        .map_err(|e| format!("failed to write {}: {e}", plist.display()))?;
                    let uid = unsafe { libc::geteuid() };
                    let domain = format!("gui/{uid}");
                    let _ = std::process::Command::new("launchctl")
                        .args(["bootout", &domain])
                        .arg(&plist)
                        .output();
                    let bs = std::process::Command::new("launchctl")
                        .args(["bootstrap", &domain])
                        .arg(&plist)
                        .output();
                    if !bs.as_ref().is_ok_and(|o| o.status.success()) {
                        let _ = std::process::Command::new("launchctl")
                            .args(["load", "-w"])
                            .arg(&plist)
                            .output();
                    }
                } else {
                    let uid = unsafe { libc::geteuid() };
                    let domain = format!("gui/{uid}");
                    let bo = std::process::Command::new("launchctl")
                        .args(["bootout", &domain])
                        .arg(&plist)
                        .output();
                    if !bo.as_ref().is_ok_and(|o| o.status.success()) {
                        let _ = std::process::Command::new("launchctl")
                            .args(["unload", "-w"])
                            .arg(&plist)
                            .output();
                    }
                    if plist.exists() {
                        std::fs::remove_file(&plist)
                            .map_err(|e| format!("failed to remove {}: {e}", plist.display()))?;
                    }
                }
            }
            #[cfg(target_os = "windows")]
            {
                if enabled {
                    let kiroku_bin = store.resolve_kiroku_binary().ok_or_else(|| {
                        "kiroku.exe server binary not found on PATH or alongside app".to_string()
                    })?;
                    let cmd = format!(
                        "\"{}\" daemon --data-dir \"{}\"",
                        kiroku_bin.display(),
                        data_dir.display()
                    );
                    windows_set_run_key("KirokuDaemon", Some(&cmd))?;
                } else {
                    windows_set_run_key("KirokuDaemon", None)?;
                }
            }
            #[cfg(target_os = "linux")]
            {
                let cfg = linux_xdg_config_dir()?;
                let sysd_dir = cfg.join("systemd/user");
                let unit = sysd_dir.join("kiroku-daemon.service");
                let xdg_dir = cfg.join("autostart");
                let xdg_entry = xdg_dir.join("kiroku-daemon.desktop");
                let has_sysd = host_command("systemctl")
                    .args(["--user", "is-active", "default.target"])
                    .output()
                    .is_ok_and(|o| o.status.success())
                    || host_command("systemctl")
                        .args(["--user", "show-environment"])
                        .output()
                        .is_ok_and(|o| o.status.success());
                if enabled {
                    let kiroku_bin = store
                        .resolve_persistent_daemon_binary()
                        .map_err(|e| e.to_string())?;
                    if has_sysd {
                        std::fs::create_dir_all(&sysd_dir)
                            .map_err(|e| format!("failed to create systemd user dir: {e}"))?;
                        let body = format!(
                            "[Unit]\nDescription=Kiroku Autobiographical Memory Daemon\nAfter=default.target\n\n[Service]\nType=simple\nEnvironment=\"KIROKU_DATA_DIR={}\"\nExecStart=\"{}\" daemon\nRestart=on-failure\nRestartSec=5\n\n[Install]\nWantedBy=default.target\n",
                            data_dir.display(),
                            kiroku_bin.display()
                        );
                        std::fs::write(&unit, body)
                            .map_err(|e| format!("failed to write {}: {e}", unit.display()))?;
                        let _ = host_command("systemctl")
                            .args(["--user", "daemon-reload"])
                            .output();
                        let _ = host_command("systemctl")
                            .args(["--user", "enable", "kiroku-daemon.service"])
                            .output();
                    } else {
                        std::fs::create_dir_all(&xdg_dir)
                            .map_err(|e| format!("failed to create autostart dir: {e}"))?;
                        let body = format!(
                            "[Desktop Entry]\nType=Application\nName=Kiroku Daemon\nExec=env KIROKU_DATA_DIR=\"{}\" \"{}\" daemon\nTerminal=false\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
                            data_dir.display(),
                            kiroku_bin.display()
                        );
                        std::fs::write(&xdg_entry, body)
                            .map_err(|e| format!("failed to write {}: {e}", xdg_entry.display()))?;
                    }
                } else {
                    if unit.exists() {
                        let _ = host_command("systemctl")
                            .args(["--user", "disable", "kiroku-daemon.service"])
                            .output();
                        let _ = std::fs::remove_file(&unit);
                        let _ = host_command("systemctl")
                            .args(["--user", "daemon-reload"])
                            .output();
                    }
                    if xdg_entry.exists() {
                        let _ = std::fs::remove_file(&xdg_entry);
                    }
                }
            }
        }
        other => return Err(format!("unknown autostart target: {other}")),
    }
    Ok(probe_autostart_status(store))
}

#[tauri::command(async)]
fn get_autostart_status(state: State<'_, AppState>) -> AutostartStatus {
    probe_autostart_status(&state.store)
}

#[tauri::command(async)]
fn set_autostart_enabled(
    state: State<'_, AppState>,
    target: String,
    enabled: bool,
) -> Result<AutostartStatus, String> {
    apply_autostart_toggle(&state.store, &target, enabled)
}

#[tauri::command]
fn set_status_badge(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    kind: String,
    tooltip: Option<String>,
) {
    let norm = match kind.as_str() {
        "alert" | "update" => kind,
        _ => "none".to_string(),
    };
    let badge = {
        let mut guard = state.badge.lock().unwrap_or_else(|e| e.into_inner());
        guard.kind = norm;
        guard.tooltip = tooltip.filter(|s| !s.trim().is_empty());
        guard.clone()
    };
    let prefs = state.prefs.lock().map(|g| g.clone()).unwrap_or_default();
    apply_tray_and_dock_visuals(&app, &prefs, &badge);
}

#[tauri::command(async)]
fn get_overview(state: State<'_, AppState>) -> Result<OverviewStats, String> {
    state.store.overview().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_index_progress(state: State<'_, AppState>) -> Result<IndexProgressSnapshot, String> {
    state.store.get_index_progress().map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(async)]
fn list_episodes(
    state: State<'_, AppState>,
    query: Option<String>,
    author: Option<String>,
    category: Option<String>,
    epistemic_status: Option<String>,
    dream_only: Option<bool>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<Vec<EpisodeRow>, String> {
    state
        .store
        .list_episodes_filtered(
            query.as_deref(),
            author.as_deref(),
            category.as_deref(),
            epistemic_status.as_deref(),
            dream_only.unwrap_or(false),
            limit.unwrap_or(120),
            offset.unwrap_or(0),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_sleep_state(state: State<'_, AppState>) -> Result<SleepStateSnapshot, String> {
    state.store.read_sleep_state().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn list_chapters(
    state: State<'_, AppState>,
    author: Option<String>,
    query: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<Vec<ChapterDetail>, String> {
    state
        .store
        .list_chapters(
            author.as_deref(),
            query.as_deref(),
            limit.unwrap_or(100),
            offset.unwrap_or(0),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_top_hubs(state: State<'_, AppState>, limit: Option<usize>) -> Result<Vec<HubNode>, String> {
    state
        .store
        .top_hubs(limit.unwrap_or(12).clamp(1, 200))
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_causal_graph(
    state: State<'_, AppState>,
    center_id: Option<String>,
    max_hops: Option<u8>,
) -> Result<CausalGraph, String> {
    state
        .store
        .causal_graph_with_hops(center_id.as_deref(), max_hops.unwrap_or(2).clamp(1, 4))
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_full_graph(state: State<'_, AppState>) -> Result<CausalGraph, String> {
    state.store.full_constellation().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_graph_node(
    state: State<'_, AppState>,
    kind: Option<String>,
    id: String,
) -> Result<Option<GraphNodeDetail>, String> {
    state
        .store
        .get_graph_node(kind.as_deref(), &id)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn list_core_sections(state: State<'_, AppState>) -> Result<Vec<CoreSectionRow>, String> {
    state.store.list_core_sections().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_core_history(
    state: State<'_, AppState>,
    scope: String,
    section: String,
) -> Result<Vec<CoreRevisionRow>, String> {
    state
        .store
        .core_section_history(&scope, &section)
        .map_err(|e| e.to_string())
}

#[allow(clippy::too_many_arguments)]
#[tauri::command(async)]
fn list_facts(
    state: State<'_, AppState>,
    include_retired: bool,
    epistemic_status: Option<String>,
    query: Option<String>,
    latest_only: Option<bool>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<Vec<FactRow>, String> {
    state
        .store
        .list_facts_ledger(
            include_retired,
            epistemic_status.as_deref(),
            query.as_deref(),
            latest_only.unwrap_or(false),
            limit.unwrap_or(200),
            offset.unwrap_or(0),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_fact_history(
    state: State<'_, AppState>,
    subject: String,
    predicate: String,
    scope: Option<String>,
) -> Result<Vec<FactRow>, String> {
    state
        .store
        .fact_history(&subject, &predicate, scope.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_ops_snapshot(state: State<'_, AppState>) -> Result<OpsSnapshot, String> {
    state.store.ops_snapshot().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn list_raw_turns(
    state: State<'_, AppState>,
    query: Option<String>,
    limit: Option<usize>,
    offset: Option<usize>,
) -> Result<Vec<RawTurnRow>, String> {
    state
        .store
        .list_raw_turns(query.as_deref(), limit.unwrap_or(100), offset.unwrap_or(0))
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_raw_turn_content(state: State<'_, AppState>, id: String) -> Result<String, String> {
    state.store.raw_turn_content(&id).map_err(|e| e.to_string())
}

// `async` runs the full-chronicle scan off the main thread, so typing never blocks the window.
#[tauri::command(async)]
fn spotlight_search(
    state: State<'_, AppState>,
    query: String,
    kind: Option<String>,
    limit: Option<usize>,
) -> Result<SpotlightResponse, String> {
    state
        .store
        .spotlight_search(&query, kind.as_deref(), limit.unwrap_or(60))
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_chapter_detail(state: State<'_, AppState>, id: String) -> Result<ChapterDetail, String> {
    state.store.chapter_detail(&id).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_config_redacted(state: State<'_, AppState>) -> Result<RedactedConfigSnapshot, String> {
    state
        .store
        .read_config_redacted()
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_rigor_snapshot(state: State<'_, AppState>) -> Result<RigorSnapshot, String> {
    state.store.rigor_snapshot().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_item_evidence(
    state: State<'_, AppState>,
    item_type: String,
    item_id: String,
) -> Result<ItemEvidenceDetails, String> {
    state
        .store
        .item_evidence_details(&item_type, &item_id)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_agent_identities(state: State<'_, AppState>) -> Result<Vec<AgentIdentity>, String> {
    state.store.agent_identities().map_err(|e| e.to_string())
}

#[tauri::command(async)]
async fn pick_avatar_image_file(
    window: tauri::WebviewWindow,
) -> Result<Option<PickedAvatarImage>, String> {
    let picked = rfd::AsyncFileDialog::new()
        .set_title("Choose Avatar Image")
        .add_filter(
            "Images (PNG, JPG, WebP, GIF)",
            &["png", "jpg", "jpeg", "webp", "gif"],
        )
        .set_parent(&window)
        .pick_file()
        .await;
    let Some(handle) = picked else {
        return Ok(None);
    };
    read_avatar_source_image(handle.path())
        .map(Some)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn save_agent_avatar(
    state: State<'_, AppState>,
    agent_id: String,
    png_base64: String,
) -> Result<AvatarSaveResult, String> {
    state
        .store
        .save_agent_avatar(&agent_id, &png_base64)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn remove_agent_avatar(state: State<'_, AppState>, agent_id: String) -> Result<bool, String> {
    state
        .store
        .remove_agent_avatar(&agent_id)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_embedder_catalog(state: State<'_, AppState>) -> Result<EmbedderCatalogSnapshot, String> {
    state.store.embedder_catalog().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn download_embedder_model(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    preset: String,
) -> Result<EmbedderDownloadResult, String> {
    state
        .store
        .download_embedder_model_with_progress(&preset, move |prog| {
            let _ = app.emit("kiroku-model-download-progress", &prog);
        })
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn uninstall_embedder_model(
    state: State<'_, AppState>,
    preset: String,
) -> Result<CliActionResult, String> {
    state
        .store
        .uninstall_embedder_model(&preset)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn save_config_patch(
    state: State<'_, AppState>,
    req: ConfigSaveRequest,
) -> Result<ConfigSaveResult, String> {
    state
        .store
        .save_config_patch(&req)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_setup_status(state: State<'_, AppState>) -> Result<SetupStatusSnapshot, String> {
    state.store.setup_status().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn boot_preflight(state: State<'_, AppState>) -> BootPreflightStatus {
    state.store.boot_preflight()
}

#[derive(Debug, Clone, serde::Serialize)]
struct BootProgressEvent {
    step: usize,
    total: usize,
    label: String,
    status: String,
    detail: String,
}

#[tauri::command]
async fn run_splash_upgrade_sync(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    ignore_env_override: Option<bool>,
) -> Result<SplashSyncResult, String> {
    let store = state.store.clone();
    let ignore_env = ignore_env_override.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        store.run_splash_upgrade_sync(ignore_env, |step, total, label, status, detail| {
            let _ = app.emit(
                "boot_progress",
                BootProgressEvent {
                    step,
                    total,
                    label: label.to_string(),
                    status: status.to_string(),
                    detail: detail.to_string(),
                },
            );
        })
    })
    .await
    .map_err(|e| format!("splash upgrade sync task failed: {e}"))
}

#[tauri::command]
async fn locate_existing_store(
    window: tauri::WebviewWindow,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: Option<String>,
) -> Result<LocateStoreResult, String> {
    let target_path = match path {
        Some(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                return Ok(LocateStoreResult {
                    ok: false,
                    cancelled: false,
                    data_dir: None,
                    db_path: None,
                    error: Some("Store directory path cannot be empty.".to_string()),
                });
            }
            std::path::PathBuf::from(trimmed)
        }
        None => {
            let picked = rfd::AsyncFileDialog::new()
                .set_title("Locate Existing Kiroku Store")
                .set_parent(&window)
                .pick_folder()
                .await;
            let Some(folder) = picked else {
                return Ok(LocateStoreResult {
                    ok: false,
                    cancelled: true,
                    data_dir: None,
                    db_path: None,
                    error: None,
                });
            };
            folder.path().to_path_buf()
        }
    };

    let res = state.store.locate_and_repoint_store(&target_path);
    if res.ok {
        let new_data_dir = state.store.data_dir();
        let new_prefs = load_desktop_prefs(&new_data_dir);
        let daemon_live = state.store.probe_daemon_status();
        let new_badge = if daemon_live.0 {
            StatusBadgeState {
                kind: "none".to_string(),
                tooltip: None,
            }
        } else {
            StatusBadgeState {
                kind: "alert".to_string(),
                tooltip: Some("Kiroku Chronicle — Daemon Offline".to_string()),
            }
        };
        {
            let mut guard = state.prefs.lock().unwrap_or_else(|e| e.into_inner());
            *guard = new_prefs.clone();
        }
        {
            let mut bguard = state.badge.lock().unwrap_or_else(|e| e.into_inner());
            *bguard = new_badge.clone();
        }
        apply_tray_and_dock_visuals(&app, &new_prefs, &new_badge);
    }
    Ok(res)
}

#[tauri::command]
fn open_local_path(state: State<'_, AppState>, target: String) -> Result<(), String> {
    state
        .store
        .open_allowed_local_path(&target)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_kiroku_init(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    req: InitRequest,
) -> Result<InitResult, String> {
    state
        .store
        .run_kiroku_init_with_progress(&req, move |prog| {
            let _ = app.emit("kiroku-model-download-progress", &prog);
        })
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn apply_harness_mcp(
    state: State<'_, AppState>,
    harness: String,
    agent_id: String,
    budget: i64,
) -> Result<CliActionResult, String> {
    state
        .store
        .apply_harness_mcp(&harness, &agent_id, budget)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn apply_custom_mcp_json(
    state: State<'_, AppState>,
    req: CustomMcpApplyRequest,
) -> Result<CliActionResult, String> {
    state
        .store
        .apply_custom_mcp_json(&req)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_sync_harnesses(
    state: State<'_, AppState>,
    init_markers: bool,
) -> Result<CliActionResult, String> {
    state
        .store
        .run_sync_harnesses(init_markers)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn discover_backfill(state: State<'_, AppState>) -> Result<BackfillDiscoverSnapshot, String> {
    state.store.discover_backfill().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_backfill_prepare(
    state: State<'_, AppState>,
    req: BackfillRunRequest,
) -> Result<BackfillRunResult, String> {
    state
        .store
        .run_backfill_prepare(&req)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_chain_verify(
    state: State<'_, AppState>,
    skip_raw: bool,
) -> Result<ChainVerifyResult, String> {
    state
        .store
        .run_chain_verify(skip_raw)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_backup_now(state: State<'_, AppState>) -> Result<BackupRunResult, String> {
    state.store.run_backup_now().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn detect_tailscale(state: State<'_, AppState>) -> TailscaleStatus {
    state.store.detect_tailscale()
}

#[tauri::command(async)]
fn copy_http_token_ephemeral(state: State<'_, AppState>) -> Result<HttpTokenCopyResult, String> {
    state
        .store
        .copy_http_token_ephemeral()
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn provision_hmac_key(
    state: State<'_, AppState>,
    req: HmacProvisionRequest,
) -> Result<HmacProvisionResult, String> {
    state
        .store
        .provision_hmac_key(&req)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_sync_markdown(state: State<'_, AppState>) -> Result<CliActionResult, String> {
    state.store.run_sync_markdown().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_embed_missing(
    state: State<'_, AppState>,
    rechunk: Option<bool>,
) -> Result<CliActionResult, String> {
    state
        .store
        .run_embed_missing(rechunk.unwrap_or(false))
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn daemon_control(
    state: State<'_, AppState>,
    action: String,
) -> Result<DaemonControlResult, String> {
    state
        .store
        .daemon_control(&action)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_sleep_now(
    state: State<'_, AppState>,
    agent: Option<String>,
    dry_run: bool,
) -> Result<CliActionResult, String> {
    state
        .store
        .run_sleep_now(agent.as_deref(), dry_run)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_doctor(state: State<'_, AppState>) -> Result<CliActionResult, String> {
    state.store.run_doctor().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_check_update(state: State<'_, AppState>) -> Result<CliActionResult, String> {
    state.store.run_check_update().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn check_app_update(state: State<'_, AppState>, force: bool) -> Result<AppUpdateInfo, String> {
    state
        .store
        .check_app_update(force)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn install_app_update(
    state: State<'_, AppState>,
    tag: String,
) -> Result<AppUpdateInstallResult, String> {
    state
        .store
        .install_app_update(&tag)
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn check_post_update_state(state: State<'_, AppState>) -> Result<PostUpdateState, String> {
    state
        .store
        .check_post_update_state()
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn run_post_update_reconcile(
    state: State<'_, AppState>,
) -> Result<PostUpdateReconcileResult, String> {
    state
        .store
        .run_post_update_reconcile()
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn acknowledge_post_update(state: State<'_, AppState>) -> Result<(), String> {
    state
        .store
        .acknowledge_post_update()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_github_release_url(url: String) -> Result<(), String> {
    open_verified_github_url(&url).map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct BuildInfo {
    title: &'static str,
    detail: &'static str,
    channel: &'static str,
    debug_tools: bool,
}

#[tauri::command]
fn get_build_label() -> BuildInfo {
    let channel = env!("KIROKU_BUILD_CHANNEL");
    // Preview / internal debug commands exist ONLY in local debug builds on the dev channel.
    // Release, beta, and nightly builds compile debug_tools to false.
    let debug_tools = cfg!(debug_assertions) && channel == "dev";
    BuildInfo {
        title: env!("KIROKU_BUILD_TITLE"),
        detail: env!("KIROKU_BUILD_DETAIL"),
        channel,
        debug_tools,
    }
}

/// Guard against the known WebKitGTK 2.42+ blank/corrupted GPU canvas bug under
/// proprietary NVIDIA drivers on Wayland when the user hasn't explicitly configured it.
#[cfg(target_os = "linux")]
fn configure_linux_webkit_env() {
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some() {
        return;
    }
    let on_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some()
        || std::env::var("XDG_SESSION_TYPE")
            .map(|v| v.eq_ignore_ascii_case("wayland"))
            .unwrap_or(false);
    let has_nvidia = std::path::Path::new("/proc/driver/nvidia/version").exists();
    if on_wayland && has_nvidia {
        // SAFETY: Called at the start of main() before spawning any threads or initializing GTK.
        unsafe {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
}

fn clamp_window_to_monitor(win: &tauri::WebviewWindow) {
    let monitor = win
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| win.primary_monitor().ok().flatten());
    let Some(mon) = monitor else { return };
    let scale = mon.scale_factor().max(1.0);
    let avail_w = (mon.size().width as f64 / scale - 48.0).max(1024.0);
    let avail_h = (mon.size().height as f64 / scale - 80.0).max(680.0);
    // Keep the roomy 1500x980 floor / 1620x1040 launch on large displays while clamping cleanly
    // on 1080p@125%/150% Windows & Linux laptops so the bottom tab bar never clips off-screen.
    let min_w = 1500.0_f64.min(avail_w);
    let min_h = 980.0_f64.min(avail_h);
    let init_w = 1620.0_f64.min(avail_w.max(min_w));
    let init_h = 1040.0_f64.min(avail_h.max(min_h));
    let _ = win.set_min_size(Some(tauri::LogicalSize::new(min_w, min_h)));
    let _ = win.set_size(tauri::LogicalSize::new(init_w, init_h));
    let _ = win.center();
}

fn main() {
    #[cfg(target_os = "linux")]
    configure_linux_webkit_env();

    let store = DesktopStore::open_default();
    let initial_data_dir = store.data_dir();
    let initial_prefs = load_desktop_prefs(&initial_data_dir);
    let initial_daemon = store.probe_daemon_status();
    let initial_badge = if initial_daemon.0 {
        StatusBadgeState {
            kind: "none".to_string(),
            tooltip: None,
        }
    } else {
        StatusBadgeState {
            kind: "alert".to_string(),
            tooltip: Some("Kiroku Chronicle — Daemon Offline".to_string()),
        }
    };
    let live_stop = Arc::new(AtomicBool::new(false));
    let live_stop_for_tray = Arc::clone(&live_stop);
    let live_stop_for_exit = Arc::clone(&live_stop);
    let live_store = store.clone();

    let app_instance = tauri::Builder::default()
        .manage(AppState {
            store,
            prefs: Mutex::new(initial_prefs.clone()),
            badge: Mutex::new(initial_badge.clone()),
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::Focused(focused) => {
                let app = window.app_handle().clone();
                let is_focused = *focused;
                let _ = app.emit("kiroku-window-focus", is_focused);
                if is_focused {
                    // Probe OS appearance off the main UI thread so focusing under heavy load never stalls.
                    std::thread::spawn(move || {
                        if let Some(state) = app.try_state::<AppState>() {
                            let prefs = state.prefs.lock().map(|g| g.clone()).unwrap_or_default();
                            if prefs.tray_mode == "system" {
                                let badge =
                                    state.badge.lock().map(|g| g.clone()).unwrap_or_default();
                                apply_tray_and_dock_visuals(&app, &prefs, &badge);
                            }
                        }
                    });
                }
            }
            tauri::WindowEvent::ThemeChanged(_) => {
                let app = window.app_handle().clone();
                std::thread::spawn(move || {
                    if let Some(state) = app.try_state::<AppState>() {
                        let prefs = state.prefs.lock().map(|g| g.clone()).unwrap_or_default();
                        let badge = state.badge.lock().map(|g| g.clone()).unwrap_or_default();
                        if prefs.tray_mode == "system" {
                            apply_tray_and_dock_visuals(&app, &prefs, &badge);
                        }
                        let snap = appearance_snapshot(&prefs);
                        let _ = app.emit(
                            "kiroku-os-theme-changed",
                            OsThemeEvent {
                                os_app_theme: snap.os_app_theme,
                                os_tray_theme: snap.os_tray_theme,
                            },
                        );
                    }
                });
            }
            _ => {}
        })
        .setup(move |app| {
            if let Some(win) = app.get_webview_window("main") {
                apply_native_window_theme(&win, &initial_prefs.ui_theme);
                clamp_window_to_monitor(&win);
                // Safety fallback: never leave the main window hidden if frontend startup stalls.
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(2500));
                    if !win.is_visible().unwrap_or(true) {
                        let _ = win.show();
                        let _ = win.set_focus();
                    }
                });
            }

            // Native OS Menu-Bar / System Tray (macOS menu bar, Windows taskbar, Linux AppIndicator).
            // Best-effort on Linux: stock GNOME, Sway, Hyprland, and WSLg without StatusNotifierWatcher
            // or libayatana-appindicator log a warning and continue cleanly without crashing startup!
            let initial_status_label = if initial_daemon.0 {
                format!(
                    "Daemon: Online{}",
                    initial_daemon
                        .1
                        .as_deref()
                        .map(|p| format!(" (PID {p})"))
                        .unwrap_or_default()
                )
            } else {
                "Daemon: Offline".to_string()
            };
            let tray_setup_res = (|| -> tauri::Result<MenuItem<tauri::Wry>> {
                let item_toggle = MenuItem::with_id(
                    app,
                    "toggle",
                    "Show / Hide Kiroku Chronicle",
                    true,
                    None::<&str>,
                )?;
                let sep1 = PredefinedMenuItem::separator(app)?;
                let item_status = MenuItem::with_id(
                    app,
                    "status",
                    initial_status_label,
                    false,
                    None::<&str>,
                )?;
                let item_restart = MenuItem::with_id(
                    app,
                    "restart_daemon",
                    "Restart Daemon",
                    true,
                    None::<&str>,
                )?;
                let item_verify = MenuItem::with_id(
                    app,
                    "verify_chain",
                    "Verify Integrity Chain",
                    true,
                    None::<&str>,
                )?;
                let item_backup =
                    MenuItem::with_id(app, "run_backup", "Run Backup Now", true, None::<&str>)?;
                let item_reload = MenuItem::with_id(
                    app,
                    "reload_window",
                    "Reload Window",
                    true,
                    None::<&str>,
                )?;
                let sep2 = PredefinedMenuItem::separator(app)?;
                let item_quit = MenuItem::with_id(
                    app,
                    "quit",
                    "Quit Kiroku Chronicle",
                    true,
                    None::<&str>,
                )?;
                let tray_menu = Menu::with_items(
                    app,
                    &[
                        &item_toggle,
                        &sep1,
                        &item_status,
                        &item_restart,
                        &item_verify,
                        &item_backup,
                        &item_reload,
                        &sep2,
                        &item_quit,
                    ],
                )?;

                let stop_on_quit = Arc::clone(&live_stop_for_tray);
                let mut tray_builder = TrayIconBuilder::with_id("kiroku-tray")
                    .tooltip("Kiroku Chronicle")
                    .menu(&tray_menu)
                    .show_menu_on_left_click(false)
                    .on_menu_event(move |app, event| match event.id.as_ref() {
                        "toggle" => {
                            if let Some(w) = app.get_webview_window("main") {
                                if w.is_visible().unwrap_or(false)
                                    && w.is_focused().unwrap_or(false)
                                {
                                    let _ = w.hide();
                                } else {
                                    let _ = w.unminimize();
                                    let _ = w.show();
                                    let _ = w.set_focus();
                                }
                            }
                        }
                        "restart_daemon" | "verify_chain" | "run_backup" => {
                            if let Some(w) = app.get_webview_window("main") {
                                let _ = w.unminimize();
                                let _ = w.show();
                                let _ = w.set_focus();
                            }
                            let _ = app.emit("kiroku-tray-action", event.id.as_ref());
                        }
                        "reload_window" => {
                            if let Some(w) = app.get_webview_window("main") {
                                let _ = w.unminimize();
                                let _ = w.show();
                                let _ = w.set_focus();
                                let _ = w.reload();
                            }
                        }
                        "quit" => {
                            stop_on_quit.store(true, Ordering::SeqCst);
                            clear_ephemeral_clipboard_on_exit();
                            app.exit(0);
                        }
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                            && let Some(w) = tray.app_handle().get_webview_window("main")
                        {
                            let _ = w.unminimize();
                            let _ = w.show();
                            let _ = w.set_focus();
                        }
                    });
                if let Ok((img, is_template)) =
                    build_tray_image(&initial_prefs, &initial_badge.kind)
                {
                    #[cfg(target_os = "macos")]
                    {
                        if is_template {
                            tray_builder = tray_builder.icon_templated(img);
                        } else {
                            tray_builder = tray_builder.icon(img);
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    {
                        let _ = is_template;
                        tray_builder = tray_builder.icon(img);
                    }
                } else if let Some(icon) = app.default_window_icon().cloned() {
                    tray_builder = tray_builder.icon(icon);
                }
                let _tray = tray_builder.build(app)?;
                Ok(item_status)
            })();

            let status_item = match tray_setup_res {
                Ok(item) => {
                    apply_tray_and_dock_visuals(app.handle(), &initial_prefs, &initial_badge);
                    Some(item)
                }
                Err(e) => {
                    eprintln!(
                        "[kiroku-chronicle] Warning: system tray unavailable ({e}); continuing without tray icon."
                    );
                    None
                }
            };

            // Live backend socket / HTTP SSE subscriber -> pushes instant UI updates &
            // keeps the native tray daemon status line synchronized (and follows `locate_existing_store` repoints!).
            let app_handle = app.handle().clone();
            let stop_flag = Arc::clone(&live_stop);
            std::thread::spawn(move || {
                run_live_event_loop_for_store(live_store, stop_flag, move |ev| {
                    if let Some(ref si) = status_item {
                        let label = if ev.daemon_online {
                            format!(
                                "Daemon: Online{}",
                                ev.daemon_pid
                                    .as_deref()
                                    .map(|p| format!(" (PID {p})"))
                                    .unwrap_or_default()
                            )
                        } else {
                            "Daemon: Offline".to_string()
                        };
                        let _ = si.set_text(label);
                    }
                    let _ = app_handle.emit("kiroku-live-event", &ev);
                });
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            show_main_window,
            set_window_theme,
            get_appearance_prefs,
            set_appearance_prefs,
            get_autostart_status,
            set_autostart_enabled,
            set_status_badge,
            get_overview,
            get_index_progress,
            list_episodes,
            list_chapters,
            get_top_hubs,
            get_causal_graph,
            get_full_graph,
            get_graph_node,
            list_core_sections,
            get_core_history,
            list_facts,
            get_fact_history,
            get_ops_snapshot,
            list_raw_turns,
            get_raw_turn_content,
            spotlight_search,
            get_chapter_detail,
            get_config_redacted,
            get_rigor_snapshot,
            get_sleep_state,
            get_item_evidence,
            get_agent_identities,
            pick_avatar_image_file,
            save_agent_avatar,
            remove_agent_avatar,
            get_embedder_catalog,
            download_embedder_model,
            uninstall_embedder_model,
            save_config_patch,
            boot_preflight,
            run_splash_upgrade_sync,
            locate_existing_store,
            open_local_path,
            get_setup_status,
            run_kiroku_init,
            apply_harness_mcp,
            apply_custom_mcp_json,
            run_sync_harnesses,
            discover_backfill,
            run_backfill_prepare,
            run_chain_verify,
            run_backup_now,
            detect_tailscale,
            copy_http_token_ephemeral,
            provision_hmac_key,
            run_sync_markdown,
            run_embed_missing,
            daemon_control,
            run_sleep_now,
            run_doctor,
            run_check_update,
            check_app_update,
            install_app_update,
            check_post_update_state,
            run_post_update_reconcile,
            acknowledge_post_update,
            open_github_release_url,
            get_build_label,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Kiroku Desktop");

    app_instance.run(move |_app, event| {
        if matches!(event, tauri::RunEvent::Exit) {
            live_stop_for_exit.store(true, Ordering::SeqCst);
            clear_ephemeral_clipboard_on_exit();
        }
    });
}

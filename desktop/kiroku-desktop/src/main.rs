#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kiroku_desktop_data::{
    AgentIdentity, BackfillDiscoverSnapshot, BackfillRunRequest, BackfillRunResult, CausalGraph,
    ChainVerifyResult, ChapterDetail, CliActionResult, ConfigSaveRequest, ConfigSaveResult,
    CoreSectionRow, DesktopStore, EmbedderCatalogSnapshot, EmbedderDownloadResult, EpisodeRow,
    FactRow, HubNode, InitRequest, InitResult, ItemEvidenceDetails, OpsSnapshot, OverviewStats,
    RawTurnRow, RedactedConfigSnapshot, RigorSnapshot, SetupStatusSnapshot, SpotlightResponse,
};
use tauri::{Manager, State};

struct AppState {
    store: DesktopStore,
}

#[tauri::command]
fn show_main_window(window: tauri::WebviewWindow) {
    let _ = window.show();
    let _ = window.set_focus();
}

#[tauri::command]
fn set_window_theme(window: tauri::WebviewWindow, theme: String) {
    let target = match theme.as_str() {
        "light" => Some(tauri::Theme::Light),
        _ => Some(tauri::Theme::Dark),
    };
    let _ = window.set_theme(target);
}

#[tauri::command(async)]
fn get_overview(state: State<'_, AppState>) -> Result<OverviewStats, String> {
    state.store.overview().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn list_episodes(
    state: State<'_, AppState>,
    query: Option<String>,
    author: Option<String>,
    category: Option<String>,
    epistemic_status: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<EpisodeRow>, String> {
    state
        .store
        .list_episodes(
            query.as_deref(),
            author.as_deref(),
            category.as_deref(),
            epistemic_status.as_deref(),
            limit.unwrap_or(120),
        )
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_top_hubs(state: State<'_, AppState>) -> Result<Vec<HubNode>, String> {
    state.store.top_hubs(12).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_causal_graph(
    state: State<'_, AppState>,
    center_id: Option<String>,
) -> Result<CausalGraph, String> {
    state
        .store
        .causal_graph(center_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_full_graph(state: State<'_, AppState>) -> Result<CausalGraph, String> {
    state.store.full_constellation().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn list_core_sections(state: State<'_, AppState>) -> Result<Vec<CoreSectionRow>, String> {
    state.store.list_core_sections().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn list_facts(state: State<'_, AppState>, include_retired: bool) -> Result<Vec<FactRow>, String> {
    state
        .store
        .list_facts(include_retired)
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
) -> Result<Vec<RawTurnRow>, String> {
    state
        .store
        .list_raw_turns(query.as_deref(), limit.unwrap_or(100))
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
fn get_embedder_catalog(state: State<'_, AppState>) -> Result<EmbedderCatalogSnapshot, String> {
    state.store.embedder_catalog().map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn download_embedder_model(
    state: State<'_, AppState>,
    preset: String,
) -> Result<EmbedderDownloadResult, String> {
    state
        .store
        .download_embedder_model(&preset)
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
fn run_kiroku_init(state: State<'_, AppState>, req: InitRequest) -> Result<InitResult, String> {
    state.store.run_kiroku_init(&req).map_err(|e| e.to_string())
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
fn run_backup_now(state: State<'_, AppState>) -> Result<CliActionResult, String> {
    state.store.run_backup_now().map_err(|e| e.to_string())
}

#[derive(serde::Serialize)]
struct BuildInfo {
    title: &'static str,
    detail: &'static str,
}

#[tauri::command]
fn get_build_label() -> BuildInfo {
    BuildInfo {
        title: env!("KIROKU_BUILD_TITLE"),
        detail: env!("KIROKU_BUILD_DETAIL"),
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
    tauri::Builder::default()
        .manage(AppState { store })
        .setup(|app| {
            if let Some(win) = app.get_webview_window("main") {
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
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            show_main_window,
            set_window_theme,
            get_overview,
            list_episodes,
            get_top_hubs,
            get_causal_graph,
            get_full_graph,
            list_core_sections,
            list_facts,
            get_ops_snapshot,
            list_raw_turns,
            get_raw_turn_content,
            spotlight_search,
            get_chapter_detail,
            get_config_redacted,
            get_rigor_snapshot,
            get_item_evidence,
            get_agent_identities,
            get_embedder_catalog,
            download_embedder_model,
            save_config_patch,
            get_setup_status,
            run_kiroku_init,
            apply_harness_mcp,
            run_sync_harnesses,
            discover_backfill,
            run_backfill_prepare,
            run_chain_verify,
            run_backup_now,
            get_build_label,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kiroku Desktop");
}

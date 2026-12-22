#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kiroku_desktop_data::{
    AgentIdentity, CausalGraph, ChapterDetail, ConfigSaveRequest, ConfigSaveResult, CoreSectionRow,
    DesktopStore, EmbedderCatalogSnapshot, EmbedderDownloadResult, EpisodeRow, FactRow, HubNode,
    ItemEvidenceDetails, OpsSnapshot, OverviewStats, RawTurnRow, RedactedConfigSnapshot,
    RigorSnapshot, SpotlightResponse,
};
use tauri::State;

struct AppState {
    store: DesktopStore,
}

#[tauri::command]
fn get_overview(state: State<'_, AppState>) -> Result<OverviewStats, String> {
    state.store.overview().map_err(|e| e.to_string())
}

#[tauri::command]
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

#[tauri::command]
fn get_top_hubs(state: State<'_, AppState>) -> Result<Vec<HubNode>, String> {
    state.store.top_hubs(12).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_causal_graph(
    state: State<'_, AppState>,
    center_id: Option<String>,
) -> Result<CausalGraph, String> {
    state
        .store
        .causal_graph(center_id.as_deref())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_full_graph(state: State<'_, AppState>) -> Result<CausalGraph, String> {
    state.store.full_constellation().map_err(|e| e.to_string())
}

#[tauri::command]
fn list_core_sections(state: State<'_, AppState>) -> Result<Vec<CoreSectionRow>, String> {
    state.store.list_core_sections().map_err(|e| e.to_string())
}

#[tauri::command]
fn list_facts(state: State<'_, AppState>, include_retired: bool) -> Result<Vec<FactRow>, String> {
    state
        .store
        .list_facts(include_retired)
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_ops_snapshot(state: State<'_, AppState>) -> Result<OpsSnapshot, String> {
    state.store.ops_snapshot().map_err(|e| e.to_string())
}

#[tauri::command]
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

#[tauri::command]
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

#[tauri::command]
fn get_chapter_detail(state: State<'_, AppState>, id: String) -> Result<ChapterDetail, String> {
    state.store.chapter_detail(&id).map_err(|e| e.to_string())
}

#[tauri::command]
fn get_config_redacted(state: State<'_, AppState>) -> Result<RedactedConfigSnapshot, String> {
    state
        .store
        .read_config_redacted()
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn get_rigor_snapshot(state: State<'_, AppState>) -> Result<RigorSnapshot, String> {
    state.store.rigor_snapshot().map_err(|e| e.to_string())
}

#[tauri::command]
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

#[tauri::command]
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

fn main() {
    let store = DesktopStore::open_default();
    tauri::Builder::default()
        .manage(AppState { store })
        .invoke_handler(tauri::generate_handler![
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
            get_build_label,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Kiroku Desktop");
}

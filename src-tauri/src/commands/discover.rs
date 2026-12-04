//! The catalogue and articles. The webview names ids and slugs.

use tauri::{AppHandle, State};

use tekworks_core::error::AppResult;
use tekworks_core::tools::{
    Article, ArticleSummary, CatalogueDetail, CatalogueTool, Paged, catalogue,
};

use crate::commands::account::authed;
use crate::commands::app::open_in_browser;
use crate::state::AppState;

#[tauri::command]
pub async fn discover_tools(
    app: AppHandle,
    state: State<'_, AppState>,
    cursor: Option<String>,
    query: Option<String>,
) -> AppResult<Paged<CatalogueTool>> {
    authed(
        &app,
        &state,
        state.tools.discover(cursor.as_deref(), query.as_deref()),
    )
    .await
}

#[tauri::command]
pub async fn discover_tool(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<CatalogueDetail> {
    authed(&app, &state, state.tools.discover_tool(&tool_id)).await
}

#[tauri::command]
pub async fn discover_open_repo(
    app: AppHandle,
    state: State<'_, AppState>,
    tool_id: String,
) -> AppResult<()> {
    let url = authed(&app, &state, state.tools.repo_url(&tool_id)).await?;
    open_in_browser(&app, &url)
}

#[tauri::command]
pub async fn discover_articles(
    app: AppHandle,
    state: State<'_, AppState>,
    cursor: Option<String>,
) -> AppResult<Paged<ArticleSummary>> {
    authed(
        &app,
        &state,
        catalogue::articles(&state.api, cursor.as_deref()),
    )
    .await
}

#[tauri::command]
pub async fn discover_article(
    app: AppHandle,
    state: State<'_, AppState>,
    slug: String,
) -> AppResult<Article> {
    authed(&app, &state, catalogue::article(&state.api, &slug)).await
}

#[tauri::command]
pub async fn discover_open_article(
    app: AppHandle,
    state: State<'_, AppState>,
    slug: String,
) -> AppResult<()> {
    let url = authed(&app, &state, catalogue::article_url(&state.api, &slug)).await?;
    open_in_browser(&app, &url)
}

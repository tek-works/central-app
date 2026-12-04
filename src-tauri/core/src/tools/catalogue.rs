//! The server's tools and articles. What it says is displayed; what gets
//! installed is decided by the signed package itself.

use serde::{Deserialize, Serialize};
use url::Url;

use super::manifest::{Permission, PermissionInfo};
use crate::api::ApiClient;
pub use crate::catalogue::Access;
pub(super) use crate::catalogue::{List, Summary, Version, tool, tools};
use crate::catalogue::{check_cursor, check_tool_id};
use crate::error::{AppError, AppResult};

// ------------------------------------------------------------------ From the server

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ServerArticle {
    slug: String,
    title: String,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    published_at: String,
    #[serde(default)]
    image_url: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    body: String,
    #[serde(default)]
    url: Option<String>,
}

// ------------------------------------------------------------------ To the webview

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueVersion {
    pub version: String,
    pub min_app_version: String,
    pub permissions: Vec<PermissionInfo>,
    pub size: u64,
    pub released_at: String,
    pub notes: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogueTool {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub author: String,
    pub access: Access,
    pub entitled: bool,
    pub addon_for: Option<String>,
    pub addon_for_name: Option<String>,
    pub icon_url: Option<String>,
    pub has_repo: bool,
    pub latest: CatalogueVersion,
    pub installed_version: Option<String>,
    pub update_available: bool,
    pub compatible: bool,
    pub can_download: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogueDetail {
    #[serde(flatten)]
    pub tool: CatalogueTool,
    pub description: String,
    pub versions: Vec<CatalogueVersion>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArticleSummary {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub author: String,
    pub published_at: String,
    pub image_url: Option<String>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Article {
    #[serde(flatten)]
    pub summary: ArticleSummary,
    pub body: String,
    pub can_open: bool,
}

// ------------------------------------------------------------------ Mapping

/// An address to hand to the webview or the browser: https, or on the API's
/// own origin (a dev server), without credentials.
pub(super) fn safe_url(base: &str, raw: Option<&str>) -> Option<String> {
    let url = Url::parse(raw?).ok()?;
    let ours = url.origin().ascii_serialization() == base;

    ((url.scheme() == "https" || ours)
        && matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| url.to_string())
}

pub(super) fn newer(candidate: &str, than: &str) -> bool {
    crate::updater::is_newer(candidate, than)
}

/// Whether this app can run a version, including knowing all it asks for.
pub(super) fn runs_here(version: &Version, app: &str) -> bool {
    let app = semver::Version::parse(app).ok();
    let needs = semver::Version::parse(&version.min_app_version).ok();

    matches!((app, needs), (Some(app), Some(needs)) if app >= needs)
        && version
            .permissions
            .iter()
            .all(|p| Permission::parse(p).is_some())
}

pub(super) fn version_view(v: &Version) -> CatalogueVersion {
    CatalogueVersion {
        version: v.version.clone(),
        min_app_version: v.min_app_version.clone(),
        permissions: v
            .permissions
            .iter()
            .filter_map(|p| Permission::parse(p))
            .map(Permission::info)
            .collect(),
        size: v.size,
        released_at: v.released_at.clone(),
        notes: v.notes.clone(),
    }
}

pub(super) fn tool_view(
    base: &str,
    app: &str,
    s: &Summary,
    installed: Option<&str>,
    addon_for_name: Option<String>,
) -> CatalogueTool {
    CatalogueTool {
        id: s.id.clone(),
        name: s.name.clone(),
        summary: s.summary.clone(),
        author: s.author.clone(),
        access: s.access,
        entitled: s.entitled,
        addon_for: s.addon_for.clone(),
        addon_for_name,
        icon_url: safe_url(base, s.icon_url.as_deref()),
        has_repo: repo_url(s).is_some(),
        latest: version_view(&s.latest),
        installed_version: installed.map(str::to_string),
        update_available: installed.is_some_and(|i| newer(&s.latest.version, i)),
        compatible: runs_here(&s.latest, app),
        can_download: s.access == Access::Free || s.entitled,
    }
}

/// The repository address, https only.
pub(super) fn repo_url(s: &Summary) -> Option<String> {
    let url = Url::parse(s.repo_url.as_deref()?).ok()?;

    (url.scheme() == "https" && url.username().is_empty() && url.password().is_none())
        .then(|| url.to_string())
}

fn article_view(base: &str, a: &ServerArticle) -> ArticleSummary {
    ArticleSummary {
        slug: a.slug.clone(),
        title: a.title.clone(),
        summary: a.summary.clone(),
        author: a.author.clone(),
        published_at: a.published_at.clone(),
        image_url: safe_url(base, a.image_url.as_deref()),
        tags: a.tags.clone(),
    }
}

// ------------------------------------------------------------------ Requests

fn check_slug(slug: &str) -> AppResult<()> {
    let ok = !slug.is_empty()
        && slug.len() <= 120
        && slug
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');

    ok.then_some(())
        .ok_or_else(|| AppError::new("not_found", "No such article."))
}

pub(super) async fn package(
    api: &ApiClient,
    id: &str,
    version: &str,
    max: u64,
) -> AppResult<Vec<u8>> {
    check_tool_id(id)?;
    if semver::Version::parse(version).is_err() {
        return Err(AppError::invalid("Bad version."));
    }
    api.download(&["tools", id, "versions", version, "download"], max)
        .await
}

pub async fn articles(api: &ApiClient, cursor: Option<&str>) -> AppResult<Paged<ArticleSummary>> {
    check_cursor(cursor)?;
    let params: Vec<(&str, &str)> = cursor.map(|c| ("cursor", c)).into_iter().collect();
    let (list, _): (List<ServerArticle>, _) = api.catalogue(&["articles"], &params).await?;

    Ok(Paged {
        items: list
            .items
            .iter()
            .filter(|a| check_slug(&a.slug).is_ok())
            .map(|a| article_view(api.base(), a))
            .collect(),
        next_cursor: list.next_cursor,
    })
}

async fn fetch_article(api: &ApiClient, slug: &str) -> AppResult<ServerArticle> {
    check_slug(slug)?;
    let (article, _): (ServerArticle, _) = api.catalogue(&["articles", slug], &[]).await?;

    Ok(article)
}

pub async fn article(api: &ApiClient, slug: &str) -> AppResult<Article> {
    let a = fetch_article(api, slug).await?;

    Ok(Article {
        summary: article_view(api.base(), &a),
        can_open: safe_url(api.base(), a.url.as_deref()).is_some(),
        body: a.body,
    })
}

/// Where "Open on website" goes: only a page of the website itself.
pub async fn article_url(api: &ApiClient, slug: &str) -> AppResult<String> {
    let url = fetch_article(api, slug).await?.url;
    url.as_deref()
        .and_then(|u| {
            // Absolute on our origin, or a site path.
            crate::site::site_path_url(api.base(), u).or_else(|| {
                safe_url(api.base(), Some(u)).filter(|u| {
                    Url::parse(u).is_ok_and(|u| u.origin().ascii_serialization() == api.base())
                })
            })
        })
        .ok_or_else(|| AppError::new("not_found", "That article has no page."))
}

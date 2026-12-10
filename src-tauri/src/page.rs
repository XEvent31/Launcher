//! A project's page in the launcher: what Modrinth or CurseForge says about a
//! mod, pack, shader or world, in one shape for the interface.

use serde::Serialize;

#[derive(Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ProjectPage {
    /// modrinth or curseforge
    pub source: &'static str,
    pub id: String,
    pub title: String,
    pub summary: String,
    /// the long description: Markdown from Modrinth, HTML from CurseForge
    pub body: String,
    pub body_is_html: bool,
    pub icon: Option<String>,
    pub authors: Vec<String>,
    pub downloads: u64,
    pub followers: Option<u64>,
    pub updated: String,
    pub categories: Vec<String>,
    pub loaders: Vec<String>,
    pub gallery: Vec<Shot>,
    pub links: Vec<Link>,
    /// the project's page on its site
    pub page: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shot {
    /// the largest copy the site has: the original upload where there is one
    pub url: String,
    /// a smaller copy shown until the large one has loaded
    pub preview: String,
    pub thumb: String,
    pub title: Option<String>,
    pub description: Option<String>,
}

#[derive(Serialize)]
pub struct Link {
    /// source, issues, wiki, discord or donate
    pub kind: &'static str,
    pub url: String,
}

/// A link when the site gave a non-empty http(s) address for it.
pub fn link(kind: &'static str, url: Option<&str>) -> Option<Link> {
    let url = url?.trim();
    (url.starts_with("https://") || url.starts_with("http://")).then(|| Link { kind, url: url.to_string() })
}

/// Text that is there and not blank.
pub fn some_text(s: Option<&str>) -> Option<String> {
    s.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

//! Discover's search over Modrinth and CurseForge at once. A project both
//! sites have is shown once, from Modrinth, when Modrinth's copy fits the
//! instance just as well.

use crate::curseforge::{self, norm};
use crate::modrinth;
use crate::net;
use crate::state::AppState;
use anyhow::Result;
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::HashSet;

/// Results from each site on one page.
const EACH: u32 = 10;

/// One result, from either site.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    /// "modrinth" or "curseforge"
    pub source: &'static str,
    pub id: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub icon: Option<String>,
    pub downloads: u64,
    pub updated: String,
    pub url: Option<String>,
    pub blocked: bool,
    #[serde(skip)]
    created: String,
    #[serde(skip)]
    slug: String,
}

#[derive(Serialize)]
pub struct Page {
    pub hits: Vec<Row>,
    pub pages: u64,
}

fn mr_row(h: &Value) -> Row {
    let s = |k: &str| h[k].as_str().unwrap_or("").to_string();
    Row {
        source: "modrinth",
        id: s("project_id"),
        title: s("title"),
        author: s("author"),
        description: s("description"),
        icon: h["icon_url"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
        downloads: h["downloads"].as_u64().unwrap_or(0),
        updated: s("date_modified"),
        url: None,
        blocked: false,
        created: s("date_created"),
        slug: s("slug"),
    }
}

fn cf_row(h: curseforge::Hit) -> Row {
    Row {
        source: "curseforge",
        id: h.id,
        title: h.title,
        author: h.author,
        description: h.description,
        icon: h.icon,
        downloads: h.downloads,
        updated: h.updated,
        url: h.url,
        blocked: h.blocked,
        created: h.created,
        slug: h.slug,
    }
}

/// Whether a Modrinth project serves the same thing a CurseForge hit would:
/// the same kind, and a version for the instance when there is one.
fn fits(p: &Value, kind: &str, game_version: Option<&str>, loader: Option<&str>) -> bool {
    if p["project_type"].as_str() != Some(kind) {
        return false;
    }
    let has = |k: &str, v: &str| p[k].as_array().is_some_and(|l| l.iter().any(|x| x.as_str() == Some(v)));
    if let Some(v) = game_version {
        if !has("game_versions", v) {
            return false;
        }
    }
    if let Some(l) = loader.filter(|_| kind == "mod" || kind == "modpack") {
        if !(has("loaders", l) || (l == "quilt" && has("loaders", "fabric"))) {
            return false;
        }
    }
    true
}

/// The slugs a CurseForge project may have on Modrinth: its own, and its name
/// written as one ("Just Enough Items" is "just-enough-items").
fn slug_guesses(h: &Row) -> Vec<String> {
    let dashed: String = h
        .title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let mut out = vec![h.slug.to_lowercase()];
    if !dashed.is_empty() && dashed != out[0] {
        out.push(dashed);
    }
    out
}

/// Takes out the CurseForge hits Modrinth has too, by slug or by name.
async fn drop_twins(st: &AppState, mr: &[Row], cf: Vec<Row>, kind: &str, game_version: Option<&str>, loader: Option<&str>) -> Vec<Row> {
    if cf.is_empty() {
        return cf;
    }
    let mut seen: HashSet<String> = mr.iter().map(|r| norm(&r.title)).collect();
    seen.extend(mr.iter().map(|r| r.slug.to_lowercase()));
    let guesses: Vec<String> = cf.iter().flat_map(slug_guesses).collect::<HashSet<_>>().into_iter().collect();
    // Modrinth's /projects takes slugs as well as ids
    let url = format!("{}/projects?ids={}", modrinth::API, modrinth::enc(&json!(guesses)));
    if let Ok(list) = net::get_json::<Vec<Value>>(&st.http, &url).await {
        for p in list.iter().filter(|p| fits(p, kind, game_version, loader)) {
            if let Some(s) = p["slug"].as_str() {
                seen.insert(s.to_lowercase());
            }
            if let Some(t) = p["title"].as_str() {
                seen.insert(norm(t));
            }
        }
    }
    cf.into_iter()
        .filter(|r| {
            let twin = slug_guesses(r).iter().any(|s| seen.contains(s)) || seen.contains(&norm(&r.title));
            // the same project twice on CurseForge's own page is left as it is
            !twin
        })
        .collect()
}

/// Puts both sites' results in one list, in the order asked for.
fn merge(mr: Vec<Row>, cf: Vec<Row>, sort: &str) -> Vec<Row> {
    let mut out = Vec::with_capacity(mr.len() + cf.len());
    match sort {
        "downloads" => {
            out.extend(mr);
            out.extend(cf);
            out.sort_by_key(|r| std::cmp::Reverse(r.downloads));
        }
        "newest" | "updated" => {
            out.extend(mr);
            out.extend(cf);
            let key = |r: &Row| if sort == "newest" { r.created.clone() } else { r.updated.clone() };
            // both sites write ISO 8601 times, which sort as text
            out.sort_by_key(|r| std::cmp::Reverse(key(r)));
        }
        // relevance and follows: each site's own order, taking turns
        _ => {
            let (mut a, mut b) = (mr.into_iter(), cf.into_iter());
            loop {
                match (a.next(), b.next()) {
                    (None, None) => break,
                    (x, y) => out.extend(x.into_iter().chain(y)),
                }
            }
        }
    }
    // the same name twice on a page (a project listed under two slugs)
    let mut names = HashSet::new();
    out.retain(|r| names.insert(norm(&r.title)));
    out
}

/// One page of Discover's results for mods, modpacks, resource packs and shaders.
#[allow(clippy::too_many_arguments)]
pub async fn search(
    st: &AppState,
    query: &str,
    kind: &str,
    game_version: Option<&str>,
    loader: Option<&str>,
    page: u32,
    sort: &str,
    category: Option<&str>,
) -> Result<Page> {
    let loader = loader.filter(|l| *l != "vanilla");
    let offset = page * EACH;
    let (mr, cf) = tokio::join!(
        modrinth::search(st, query, kind, game_version, loader, offset, EACH, sort, category),
        curseforge::search(st, query, kind, game_version, loader, category, offset, EACH, sort),
    );
    // one site down is not the end of the search
    let (mr_hits, mr_total) = match &mr {
        Ok(v) => (
            v["hits"].as_array().map(|l| l.iter().map(mr_row).collect()).unwrap_or_default(),
            v["total_hits"].as_u64().unwrap_or(0),
        ),
        Err(_) => (Vec::new(), 0),
    };
    let (cf_hits, cf_total) = match cf {
        Ok((hits, total)) => (hits.into_iter().map(cf_row).collect(), total),
        Err(e) => {
            if let Err(m) = mr {
                return Err(m.context(e.to_string()));
            }
            (Vec::new(), 0)
        }
    };
    let cf_hits = drop_twins(st, &mr_hits, cf_hits, kind, game_version, loader).await;
    let pages = mr_total.max(cf_total).div_ceil(EACH as u64);
    Ok(Page { hits: merge(mr_hits, cf_hits, sort), pages })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(source: &'static str, title: &str, downloads: u64) -> Row {
        Row {
            source,
            id: title.into(),
            title: title.into(),
            author: String::new(),
            description: String::new(),
            icon: None,
            downloads,
            updated: String::new(),
            url: None,
            blocked: false,
            created: String::new(),
            slug: title.to_lowercase(),
        }
    }

    #[test]
    fn merging() {
        let mr = vec![row("modrinth", "Sodium", 9), row("modrinth", "Lithium", 5)];
        let cf = vec![row("curseforge", "JEI", 7), row("curseforge", "sodium!", 1)];
        let titles = |l: Vec<Row>| l.into_iter().map(|r| r.title).collect::<Vec<_>>();
        assert_eq!(titles(merge(mr.clone(), cf.clone(), "relevance")), ["Sodium", "JEI", "Lithium"]);
        assert_eq!(titles(merge(mr, cf, "downloads")), ["Sodium", "JEI", "Lithium"]);
    }

    #[test]
    fn guesses() {
        let mut r = row("curseforge", "Just Enough Items (JEI)", 0);
        r.slug = "jei".into();
        assert_eq!(slug_guesses(&r), ["jei", "just-enough-items-jei"]);
    }

    #[test]
    fn fitting() {
        let p = json!({"project_type": "mod", "game_versions": ["1.20.1"], "loaders": ["fabric"]});
        assert!(fits(&p, "mod", Some("1.20.1"), Some("quilt")));
        assert!(!fits(&p, "mod", Some("1.20.1"), Some("forge")));
        assert!(!fits(&p, "mod", Some("1.21"), None));
        assert!(!fits(&p, "modpack", None, None));
    }
}

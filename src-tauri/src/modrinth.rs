use crate::instances::{self, content_dir, index_key, ContentMeta, Instance, ModpackRef};
use crate::net::{self, Dl};
use crate::state::AppState;
use crate::task::Task;
use crate::util::now_ms;
use anyhow::{anyhow, bail, Context, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Component, Path, PathBuf};

pub const API: &str = "https://api.modrinth.com/v2";

pub fn enc(v: &Value) -> String {
    urlencoding::encode(&v.to_string()).into_owned()
}

/// A project's page: its description, gallery, links and who made it.
pub async fn project_page(st: &AppState, id: &str) -> Result<crate::page::ProjectPage> {
    use crate::page::{link, some_text, ProjectPage, Shot};
    let id_enc = urlencoding::encode(id);
    let (url, members_url) = (format!("{API}/project/{id_enc}"), format!("{API}/project/{id_enc}/members"));
    let (project, members) = futures::join!(net::get_json::<Value>(&st.http, &url), net::get_json::<Value>(&st.http, &members_url));
    let p = project?;
    let strs = |v: &Value| -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|s| s.as_str()).map(str::to_string).collect()).unwrap_or_default()
    };

    // the featured picture first, then in the order the author gave
    let mut shots: Vec<&Value> = p["gallery"].as_array().map(|g| g.iter().collect()).unwrap_or_default();
    shots.sort_by_key(|s| (s["featured"] != true, s["ordering"].as_i64().unwrap_or(0)));
    let gallery = shots
        .into_iter()
        .filter_map(|s| {
            // url is Modrinth's compressed copy, raw_url the picture as uploaded
            let small = s["url"].as_str()?.to_string();
            let raw = s["raw_url"].as_str().filter(|r| !r.is_empty()).map(str::to_string);
            Some(Shot {
                url: raw.unwrap_or_else(|| small.clone()),
                preview: small.clone(),
                thumb: small,
                title: some_text(s["title"].as_str()),
                description: some_text(s["description"].as_str()),
            })
        })
        .collect();

    let mut people: Vec<Value> = members.ok().and_then(|m: Value| m.as_array().cloned()).unwrap_or_default();
    people.sort_by_key(|m| m["ordering"].as_i64().unwrap_or(0));
    let authors = people.iter().filter_map(|m| m["user"]["username"].as_str()).map(str::to_string).collect();

    let mut links: Vec<_> = [
        link("source", p["source_url"].as_str()),
        link("issues", p["issues_url"].as_str()),
        link("wiki", p["wiki_url"].as_str()),
        link("discord", p["discord_url"].as_str()),
    ]
    .into_iter()
    .flatten()
    .collect();
    if let Some(d) = p["donation_urls"].as_array().and_then(|d| d.first()) {
        links.extend(link("donate", d["url"].as_str()));
    }

    let mut categories = strs(&p["categories"]);
    categories.extend(strs(&p["additional_categories"]));
    let slug = p["slug"].as_str().unwrap_or(id);
    let kind = p["project_type"].as_str().unwrap_or("project");
    Ok(ProjectPage {
        source: "modrinth",
        id: p["id"].as_str().unwrap_or(id).to_string(),
        title: p["title"].as_str().unwrap_or("").to_string(),
        summary: p["description"].as_str().unwrap_or("").to_string(),
        body: p["body"].as_str().unwrap_or("").to_string(),
        body_is_html: false,
        html: String::new(),
        icon: some_text(p["icon_url"].as_str()),
        authors,
        downloads: p["downloads"].as_u64().unwrap_or(0),
        followers: p["followers"].as_u64(),
        updated: p["updated"].as_str().unwrap_or("").to_string(),
        categories,
        loaders: strs(&p["loaders"]),
        gallery,
        links,
        page: Some(format!("https://modrinth.com/{kind}/{slug}")),
    })
}

#[expect(clippy::too_many_arguments, reason = "one argument a search filter")]
pub async fn search(
    st: &AppState,
    query: &str,
    project_type: &str,
    game_version: Option<&str>,
    loader: Option<&str>,
    offset: u32,
    limit: u32,
    sort: &str,
    category: Option<&str>,
) -> Result<Value> {
    let mut facets = vec![json!([format!("project_type:{project_type}")])];
    if let Some(c) = category.filter(|c| !c.is_empty()) {
        facets.push(json!([format!("categories:{c}")]));
    }
    if let Some(v) = game_version {
        facets.push(json!([format!("versions:{v}")]));
    }
    if let Some(l) = loader {
        if (project_type == "mod" || project_type == "modpack") && l != "vanilla" {
            let mut cats = vec![format!("categories:{l}")];
            if l == "quilt" {
                cats.push("categories:fabric".into());
            }
            facets.push(json!(cats));
        }
    }
    let url = format!(
        "{API}/search?query={}&facets={}&offset={offset}&limit={limit}&index={}",
        urlencoding::encode(query),
        enc(&Value::Array(facets)),
        if sort.is_empty() { "relevance" } else { sort }
    );
    net::get_json(&st.http, &url).await
}

/// Modrinth's categories for one kind of project ("mod", "resourcepack",
/// "shader", "modpack", "datapack"), by name; loaders and resolutions left out.
pub async fn categories(st: &AppState, project_type: &str) -> Result<Vec<String>> {
    let all: Vec<Value> =
        net::get_json_cached(&st.http, &format!("{API}/tag/category"), &st.paths.cache().join("modrinth-categories.json"), std::time::Duration::from_secs(86400))
            .await?;
    // datapacks are listed under the mod categories
    let wanted = if project_type == "datapack" { "mod" } else { project_type };
    let mut names: Vec<String> = all
        .iter()
        .filter(|c| c["project_type"] == wanted && c["header"] == "categories")
        .filter_map(|c| c["name"].as_str().map(str::to_string))
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

pub async fn project_info(st: &AppState, id: &str) -> Result<Value> {
    net::get_json(&st.http, &format!("{API}/project/{id}")).await
}

fn loaders_for(project_type: &str, loader: &str) -> Option<Value> {
    match project_type {
        "mod" => Some(if loader == "quilt" { json!(["quilt", "fabric"]) } else { json!([loader]) }),
        "resourcepack" => Some(json!(["minecraft"])),
        "datapack" => Some(json!(["datapack"])),
        _ => None,
    }
}

async fn versions_for(st: &AppState, project_id: &str, inst: &Instance, project_type: &str) -> Result<Vec<Value>> {
    let mut url = format!(
        "{API}/project/{project_id}/version?game_versions={}",
        enc(&json!([inst.mc_version]))
    );
    if let Some(l) = loaders_for(project_type, &inst.loader) {
        url.push_str(&format!("&loaders={}", enc(&l)));
    }
    net::get_json(&st.http, &url).await
}

pub(crate) fn pick(versions: &[Value]) -> Option<&Value> {
    versions
        .iter()
        .find(|v| v["version_type"] == "release")
        .or_else(|| versions.first())
}

pub(crate) fn primary_file(v: &Value) -> Option<&Value> {
    let files = v["files"].as_array()?;
    files.iter().find(|f| f["primary"] == true).or_else(|| files.first())
}

/// Downloads one Modrinth version into the instance, replacing any older file
/// of the same project. Keeps a disabled project disabled.
async fn put_version(
    st: &AppState,
    game: &Path,
    index: &mut HashMap<String, ContentMeta>,
    version: &Value,
    ptype: &str,
    project: Option<&Value>,
) -> Result<String> {
    let pid = version["project_id"].as_str().context("project id")?.to_string();
    let file = primary_file(version).context("version has no files")?;
    let filename = file["filename"].as_str().context("file name")?.to_string();
    if !crate::util::plain_name(&filename) {
        bail!("invalid file name from Modrinth");
    }
    let dir_name = content_dir(ptype)?;
    let dir = game.join(dir_name);
    // the new file first: a failed download leaves the old one in place
    let sha1 = file["hashes"]["sha1"].as_str().map(str::to_string);
    let url = file["url"].as_str().context("file url")?.to_string();
    net::fetch(
        &st.http,
        &Dl { url: url.clone(), path: dir.join(&filename), sha1: sha1.clone(), size: file["size"].as_u64() },
    )
    .await?;
    let old: Vec<String> = index
        .iter()
        .filter(|(k, m)| m.project_id == pid && k.starts_with(&format!("{dir_name}/")))
        .map(|(k, _)| k.clone())
        .collect();
    let mut was_disabled = false;
    for k in &old {
        let f = k.split_once('/').map(|x| x.1).unwrap_or(k);
        if dir.join(format!("{f}.disabled")).exists() {
            was_disabled = true;
        }
        // Windows names ignore case: "foo.jar" → "Foo.jar" was an overwrite
        if !f.eq_ignore_ascii_case(&filename) {
            let _ = tokio::fs::remove_file(dir.join(f)).await;
            let _ = tokio::fs::remove_file(dir.join(format!("{f}.disabled"))).await;
        }
        index.remove(k);
    }
    if was_disabled {
        let _ = tokio::fs::rename(dir.join(&filename), dir.join(format!("{filename}.disabled"))).await;
    }
    let fetched;
    let proj = match project {
        Some(p) => p,
        None => {
            fetched = project_info(st, &pid).await.unwrap_or(Value::Null);
            &fetched
        }
    };
    let title = proj["title"].as_str().unwrap_or(&filename).to_string();
    index.insert(
        index_key(dir_name, &filename),
        ContentMeta {
            project_id: pid,
            version_id: version["id"].as_str().unwrap_or_default().to_string(),
            title: title.clone(),
            version_number: version["version_number"].as_str().unwrap_or_default().to_string(),
            icon_url: proj["icon_url"].as_str().map(str::to_string),
            sha1: sha1.unwrap_or_default(),
            url: Some(url),
            cf_id: None,
            ..Default::default()
        },
    );
    Ok(title)
}

/// Installs a project into an instance with its required dependencies.
/// Returns the titles that were installed.
pub async fn install(
    st: &AppState,
    instance_id: &str,
    project_id: &str,
    project_type: &str,
    task: &Task,
) -> Result<Vec<String>> {
    let inst = instances::get(st, instance_id).await?;
    let game = st.paths.game_dir(instance_id);
    let mut index = instances::load_index(st, instance_id).await;
    let mut installed = Vec::new();
    let mut queue = vec![(project_id.to_string(), project_type.to_string())];
    let mut seen = HashSet::new();

    while let Some((pid, ptype)) = queue.pop() {
        if !seen.insert(pid.clone()) {
            continue;
        }
        task.stage(&format!("resolve:{pid}"));
        let versions = versions_for(st, &pid, &inst, &ptype).await?;
        let Some(version) = pick(&versions) else {
            if pid == project_id {
                bail!("NO_COMPATIBLE_VERSION");
            }
            continue;
        };
        if pid != project_id && index.values().any(|m| m.project_id == pid) {
            continue; // dependency already present
        }
        if let Some(f) = primary_file(version).and_then(|f| f["filename"].as_str()) {
            task.stage(&format!("download:{f}"));
        }
        installed.push(put_version(st, &game, &mut index, version, &ptype, None).await?);

        if let Some(deps) = version["dependencies"].as_array() {
            for d in deps {
                if d["dependency_type"] != "required" {
                    continue;
                }
                let dep_pid = match d["project_id"].as_str() {
                    Some(p) => p.to_string(),
                    None => match d["version_id"].as_str() {
                        Some(vid) => {
                            let v: Value = net::get_json(&st.http, &format!("{API}/version/{vid}")).await?;
                            v["project_id"].as_str().unwrap_or_default().to_string()
                        }
                        None => continue,
                    },
                };
                if !dep_pid.is_empty() && !index.values().any(|m| m.project_id == dep_pid) {
                    queue.push((dep_pid, "mod".into()));
                }
            }
        }
    }
    instances::save_index(st, instance_id, &index).await?;
    Ok(installed)
}

/// Installs a Modrinth datapack into one world of the instance, in its
/// datapacks folder. Returns the datapack's title.
pub async fn install_datapack(st: &AppState, instance_id: &str, world: &str, project_id: &str, task: &Task) -> Result<String> {
    if !crate::util::plain_name(world) {
        bail!("NO_WORLD");
    }
    let world_dir = st.paths.game_dir(instance_id).join("saves").join(world);
    if !world_dir.join("level.dat").exists() {
        bail!("NO_WORLD");
    }
    let inst = instances::get(st, instance_id).await?;
    task.stage("resolve");
    let versions = versions_for(st, project_id, &inst, "datapack").await?;
    let version = pick(&versions).context("NO_COMPATIBLE_VERSION")?;
    let file = primary_file(version).context("version has no files")?;
    let filename = file["filename"].as_str().context("file name")?.to_string();
    if !crate::util::plain_name(&filename) {
        bail!("invalid file name from Modrinth");
    }
    task.stage(&format!("download:{filename}"));
    let dl = Dl {
        url: file["url"].as_str().context("file url")?.to_string(),
        path: world_dir.join("datapacks").join(&filename),
        sha1: file["hashes"]["sha1"].as_str().map(str::to_string),
        size: file["size"].as_u64(),
    };
    net::fetch(&st.http, &dl).await?;
    let project = project_info(st, project_id).await.unwrap_or(Value::Null);
    Ok(project["title"].as_str().unwrap_or(&filename).to_string())
}

// ---- identify, update ----

fn sha1_file(path: &Path) -> Result<String> {
    use sha1::{Digest, Sha1};
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha1::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(hex::encode(h.finalize()))
}

/// Fills the content index for files added by hand, by asking Modrinth which
/// version has the same sha1. Files Modrinth does not know are remembered so
/// they are not hashed again.
pub async fn identify(st: &AppState, instance_id: &str, kind: &str) -> Result<()> {
    let dir_name = content_dir(kind)?;
    let dir = st.paths.game_dir(instance_id).join(dir_name);
    let mut index = instances::load_index(st, instance_id).await;
    let Ok(mut rd) = tokio::fs::read_dir(&dir).await else { return Ok(()) };
    let mut todo: Vec<(String, PathBuf)> = Vec::new();
    let mut named_inside = false;
    while let Some(e) = rd.next_entry().await? {
        let name = e.file_name().to_string_lossy().to_string();
        let lower = name.to_lowercase();
        let wanted = lower.ends_with(".jar") || lower.ends_with(".zip") || lower.ends_with(".disabled");
        if !wanted || !e.path().is_file() {
            continue;
        }
        let key = index_key(dir_name, &name);
        match index.get_mut(&key) {
            // hashed before, Modrinth did not know it, and it has no name yet
            // (Kerto before 2.2.4 did not look inside jars): only the jar is read
            Some(m) if !m.sha1.is_empty() && m.project_id.is_empty() && m.title.is_empty() => {
                let path = e.path();
                if let Ok(Some(j)) = tokio::task::spawn_blocking(move || crate::jarmeta::read(&path)).await {
                    m.title = j.name;
                    m.version_number = j.version;
                    named_inside = true;
                }
            }
            Some(m) if !m.sha1.is_empty() => {}
            _ => todo.push((key, e.path())),
        }
    }
    if todo.is_empty() {
        if named_inside {
            instances::save_index(st, instance_id, &index).await?;
        }
        return Ok(());
    }
    let hashed: Vec<(String, String)> = tokio::task::spawn_blocking(move || {
        todo.into_iter().filter_map(|(k, p)| sha1_file(&p).ok().map(|h| (k, h))).collect()
    })
    .await?;
    let hashes: Vec<&String> = hashed.iter().map(|(_, h)| h).collect();
    let found: HashMap<String, Value> = st
        .http
        .post(format!("{API}/version_files"))
        .json(&json!({ "hashes": hashes, "algorithm": "sha1" }))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let ids: Vec<String> = found
        .values()
        .filter_map(|v| v["project_id"].as_str().map(str::to_string))
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let projects: HashMap<String, Value> = if ids.is_empty() {
        HashMap::new()
    } else {
        let list: Vec<Value> = net::get_json(&st.http, &format!("{API}/projects?ids={}", enc(&json!(ids)))).await?;
        list.into_iter().filter_map(|p| Some((p["id"].as_str()?.to_string(), p))).collect()
    };
    for (key, hash) in hashed {
        let existing = index.get(&key).cloned();
        let meta = match found.get(&hash) {
            Some(v) => {
                let pid = v["project_id"].as_str().unwrap_or_default().to_string();
                let p = projects.get(&pid);
                let url = v["files"]
                    .as_array()
                    .and_then(|fs| fs.iter().find(|f| f["hashes"]["sha1"] == hash.as_str()))
                    .and_then(|f| f["url"].as_str())
                    .map(str::to_string);
                ContentMeta {
                    title: p.and_then(|p| p["title"].as_str()).unwrap_or_default().to_string(),
                    icon_url: p.and_then(|p| p["icon_url"].as_str()).map(str::to_string),
                    version_id: v["id"].as_str().unwrap_or_default().to_string(),
                    version_number: v["version_number"].as_str().unwrap_or_default().to_string(),
                    project_id: pid,
                    sha1: hash,
                    url,
                    cf_id: None,
                    ..Default::default()
                }
            }
            None => {
                let mut m = ContentMeta { sha1: hash, ..existing.unwrap_or_default() };
                if m.title.is_empty() {
                    let path = dir.join(key.split_once('/').map(|(_, f)| f).unwrap_or(&key));
                    // the file may sit there switched off
                    let path = if path.exists() { path } else { path.with_file_name(format!("{}.disabled", path.file_name().unwrap_or_default().to_string_lossy())) };
                    if let Ok(Some(j)) = tokio::task::spawn_blocking(move || crate::jarmeta::read(&path)).await {
                        m.title = j.name;
                        m.version_number = j.version;
                    }
                }
                m
            }
        };
        index.insert(key, meta);
    }
    instances::save_index(st, instance_id, &index).await
}

#[derive(serde::Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Update {
    pub file: String,
    pub title: String,
    pub from: String,
    pub to: String,
}

async fn latest_by_hash(st: &AppState, inst: &Instance, kind: &str, hashes: &[String]) -> Result<HashMap<String, Value>> {
    let mut body = json!({ "hashes": hashes, "algorithm": "sha1", "game_versions": [inst.mc_version] });
    if let Some(l) = loaders_for(kind, &inst.loader) {
        body["loaders"] = l;
    }
    Ok(st
        .http
        .post(format!("{API}/version_files/update"))
        .json(&body)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Content in this folder with a newer version for the instance's Minecraft
/// version and loader.
pub async fn check_updates(st: &AppState, instance_id: &str, kind: &str) -> Result<Vec<Update>> {
    identify(st, instance_id, kind).await?;
    let inst = instances::get(st, instance_id).await?;
    let dir_name = content_dir(kind)?;
    let index = instances::load_index(st, instance_id).await;
    let prefix = format!("{dir_name}/");
    let entries: Vec<(&String, &ContentMeta)> = index
        .iter()
        .filter(|(k, m)| k.starts_with(&prefix) && !m.project_id.is_empty() && !m.sha1.is_empty())
        .collect();
    if entries.is_empty() {
        return Ok(vec![]);
    }
    let hashes: Vec<String> = entries.iter().map(|(_, m)| m.sha1.clone()).collect();
    let latest = latest_by_hash(st, &inst, kind, &hashes).await?;
    let mut out = Vec::new();
    for (key, meta) in entries {
        if let Some(v) = latest.get(&meta.sha1) {
            if v["id"].as_str() != Some(meta.version_id.as_str()) {
                out.push(Update {
                    file: key.split_once('/').map(|x| x.1.to_string()).unwrap_or_default(),
                    title: meta.title.clone(),
                    from: meta.version_number.clone(),
                    to: v["version_number"].as_str().unwrap_or_default().to_string(),
                });
            }
        }
    }
    out.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(out)
}

/// Updates the given files, or every file with an update when `files` is empty.
pub async fn update(st: &AppState, instance_id: &str, kind: &str, files: Vec<String>, task: &Task) -> Result<u32> {
    let inst = instances::get(st, instance_id).await?;
    let dir_name = content_dir(kind)?;
    let game = st.paths.game_dir(instance_id);
    let mut index = instances::load_index(st, instance_id).await;
    let prefix = format!("{dir_name}/");
    let wanted: HashSet<String> = files.iter().map(|f| index_key(dir_name, f)).collect();
    let targets: Vec<(String, ContentMeta)> = index
        .iter()
        .filter(|(k, m)| {
            k.starts_with(&prefix)
                && !m.project_id.is_empty()
                && !m.sha1.is_empty()
                && (wanted.is_empty() || wanted.contains(*k))
        })
        .map(|(k, m)| (k.clone(), m.clone()))
        .collect();
    // nothing from Modrinth among them (CurseForge's go through cfupdate.rs)
    if targets.is_empty() {
        return Ok(0);
    }
    let hashes: Vec<String> = targets.iter().map(|(_, m)| m.sha1.clone()).collect();
    task.stage("resolve:updates");
    let latest = latest_by_hash(st, &inst, kind, &hashes).await?;
    let total = targets.len() as u64;
    let mut renamed = Vec::new();
    let mut failed = None;
    for (i, (key, meta)) in targets.iter().enumerate() {
        let Some(v) = latest.get(&meta.sha1) else { continue };
        if v["id"].as_str() == Some(meta.version_id.as_str()) {
            continue;
        }
        let proj = json!({ "title": meta.title, "icon_url": meta.icon_url });
        task.stage(&format!("download:{}", meta.title));
        task.progress(i as u64, total);
        if let Err(e) = put_version(st, &game, &mut index, v, kind, Some(&proj)).await {
            failed = Some(e);
            break;
        }
        let new = primary_file(v).and_then(|f| f["filename"].as_str()).unwrap_or_default();
        renamed.push((key.clone(), index_key(dir_name, new)));
    }
    // what was replaced so far is remembered, also when one failed
    instances::save_index(st, instance_id, &index).await?;
    instances::rename_pack_files(st, instance_id, &renamed).await?;
    match failed {
        Some(e) => Err(e),
        None => Ok(renamed.len() as u32),
    }
}

// ---- export ----

fn sha512_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha512};
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha512::new();
    std::io::copy(&mut f, &mut h)?;
    Ok(hex::encode(h.finalize()))
}

/// Writes the instance as a Modrinth modpack: files Modrinth hosts become
/// downloads, everything else the pack needs (configs, unknown jars) goes in
/// as overrides.
pub async fn export_mrpack(st: &AppState, instance_id: &str, out: PathBuf, task: &Task) -> Result<()> {
    for kind in ["mod", "resourcepack", "shader"] {
        let _ = identify(st, instance_id, kind).await;
    }
    let inst = instances::get(st, instance_id).await?;
    let index = instances::load_index(st, instance_id).await;
    let game = st.paths.game_dir(instance_id);
    let loader_key = match inst.loader.as_str() {
        "fabric" => Some("fabric-loader"),
        "quilt" => Some("quilt-loader"),
        "forge" => Some("forge"),
        "neoforge" => Some("neoforge"),
        _ => None,
    };
    task.stage("export");
    tokio::task::spawn_blocking(move || -> Result<()> {
        use std::io::Write;
        let mut files = Vec::new();
        let mut overrides: Vec<String> = Vec::new();
        for dir in ["mods", "resourcepacks", "shaderpacks"] {
            let Ok(rd) = std::fs::read_dir(game.join(dir)) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".disabled") || !e.path().is_file() {
                    continue;
                }
                let rel = format!("{dir}/{name}");
                match index.get(&rel).filter(|m| m.url.is_some() && !m.sha1.is_empty()) {
                    Some(m) => files.push(json!({
                        "path": rel,
                        "hashes": { "sha1": m.sha1, "sha512": sha512_file(&e.path())? },
                        "env": { "client": "required", "server": if dir == "mods" { "required" } else { "unsupported" } },
                        "downloads": [m.url],
                        "fileSize": e.metadata()?.len(),
                    })),
                    None => overrides.push(rel),
                }
            }
        }
        for extra in ["config", "defaultconfigs", "kubejs", "scripts"] {
            for f in instances::list_files(&game.join(extra))? {
                overrides.push(format!("{extra}/{f}"));
            }
        }
        if game.join("options.txt").exists() {
            overrides.push("options.txt".into());
        }
        let mut deps = serde_json::Map::new();
        deps.insert("minecraft".into(), json!(inst.mc_version));
        if let (Some(k), Some(v)) = (loader_key, &inst.loader_version) {
            deps.insert(k.into(), json!(v));
        }
        let manifest = json!({
            "formatVersion": 1,
            "game": "minecraft",
            "versionId": "1.0.0",
            "name": inst.name,
            "files": files,
            "dependencies": deps,
        });
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&out)?);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("modrinth.index.json", opts)?;
        zip.write_all(serde_json::to_string_pretty(&manifest)?.as_bytes())?;
        for rel in overrides {
            zip.start_file(format!("overrides/{rel}"), opts)?;
            let mut f = std::fs::File::open(game.join(&rel))?;
            std::io::copy(&mut f, &mut zip)?;
        }
        zip.finish()?;
        Ok(())
    })
    .await??;
    Ok(())
}

// ---- modpacks (.mrpack) ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackIndex {
    name: String,
    #[serde(default)]
    files: Vec<PackFile>,
    dependencies: HashMap<String, String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackFile {
    path: String,
    hashes: HashMap<String, String>,
    env: Option<HashMap<String, String>>,
    downloads: Vec<String>,
    file_size: Option<u64>,
}

pub(crate) fn safe_join(base: &Path, rel: &str) -> Result<PathBuf> {
    let rel = Path::new(rel);
    // every part a plain name: no "..", no drive, no NTFS stream
    let plain = |c: Component| matches!(c, Component::Normal(n) if crate::util::plain_name(&n.to_string_lossy()));
    if rel.as_os_str().is_empty() || !rel.components().all(plain) {
        bail!("unsafe path in modpack: {}", rel.display());
    }
    Ok(base.join(rel))
}

pub async fn install_mrpack(
    st: &AppState,
    pack: &Path,
    name_override: Option<String>,
    modpack: Option<ModpackRef>,
    icon_url: Option<String>,
    task: &Task,
) -> Result<Instance> {
    task.stage("modpack:read");
    let read = read_mrpack(pack)?;
    let name = name_override.unwrap_or_else(|| read.index.name.clone());
    let mut inst = instances::create(st, &name, &read.mc, &read.loader, read.loader_version.clone()).await?;
    inst.modpack = modpack;
    inst.icon_url = icon_url;
    instances::save(st, &inst).await?;
    let owned = apply_mrpack(st, pack, &read, &inst, false, task).await?;
    if let Some(m) = inst.modpack.as_mut() {
        m.files = crate::packupdate::content_only(owned);
        instances::save(st, &inst).await?;
    }
    Ok(inst)
}

/// What a .mrpack asks for.
pub(crate) struct MrPack {
    index: PackIndex,
    pub mc: String,
    pub loader: String,
    pub loader_version: Option<String>,
}

pub(crate) fn read_mrpack(pack: &Path) -> Result<MrPack> {
    let index: PackIndex = {
        let mut zip = zip::ZipArchive::new(std::fs::File::open(pack)?)?;
        let mut s = String::new();
        zip.by_name("modrinth.index.json")
            .context("not a Modrinth modpack")?
            .read_to_string(&mut s)?;
        serde_json::from_str(&s)?
    };
    let mc = index.dependencies.get("minecraft").context("modpack without Minecraft version")?.clone();
    let (loader, loader_version) = [
        ("fabric-loader", "fabric"),
        ("quilt-loader", "quilt"),
        ("neoforge", "neoforge"),
        ("forge", "forge"),
    ]
    .iter()
    .find_map(|(k, l)| index.dependencies.get(*k).map(|v| (l.to_string(), Some(v.clone()))))
    .unwrap_or(("vanilla".into(), None));
    Ok(MrPack { index, mc, loader, loader_version })
}

const MR_OVERRIDES: [&str; 2] = ["overrides/", "client-overrides/"];

fn client_side(f: &PackFile) -> bool {
    !f.env.as_ref().and_then(|e| e.get("client")).is_some_and(|s| s == "unsupported")
}

/// Puts a pack's files into an instance. With `update`, the player's own
/// settings, servers and worlds are left as they are. Gives back every file
/// the pack owns, as a path under the game folder.
pub(crate) async fn apply_mrpack(st: &AppState, pack: &Path, read: &MrPack, inst: &Instance, update: bool, task: &Task) -> Result<std::collections::BTreeSet<String>> {
    let game = st.paths.game_dir(&inst.id);
    task.stage("modpack:files");
    let mut dls = Vec::new();
    let mut owned = std::collections::BTreeSet::new();
    for f in read.index.files.iter().filter(|f| client_side(f)) {
        let url = f.downloads.first().cloned().ok_or_else(|| anyhow!("no download for {}", f.path))?;
        let mut path = safe_join(&game, &f.path)?;
        // a mod the player turned off stays off
        let off = PathBuf::from(format!("{}.disabled", path.display()));
        if update && off.exists() {
            path = off;
        }
        owned.insert(f.path.clone());
        dls.push(Dl { url, path, sha1: f.hashes.get("sha1").cloned(), size: f.file_size });
    }
    let conc = st.settings.read().await.concurrency;
    net::fetch_all(&st.http, dls, conc, |d, t| task.progress(d, t)).await?;

    task.stage("modpack:overrides");
    let (pack, game2) = (pack.to_path_buf(), game.clone());
    let put = tokio::task::spawn_blocking(move || extract_overrides(&pack, &game2, &MR_OVERRIDES, update)).await??;
    owned.extend(put);
    Ok(owned)
}

/// Every file a .mrpack owns, as a path under the game folder, without unpacking it.
pub(crate) fn mrpack_paths(pack: &Path) -> Result<std::collections::BTreeSet<String>> {
    let read = read_mrpack(pack)?;
    let mut out: std::collections::BTreeSet<String> = read.index.files.iter().filter(|f| client_side(f)).map(|f| f.path.clone()).collect();
    out.extend(override_paths(pack, &MR_OVERRIDES)?);
    Ok(out)
}

/// A file the player makes their own, which an update leaves alone: the
/// game's settings, the server list and the worlds.
pub(crate) fn players_own(rel: &str) -> bool {
    rel == "servers.dat"
        || rel.starts_with("saves/")
        || (!rel.contains('/') && rel.starts_with("options") && rel.ends_with(".txt"))
}

/// The files under these folders of a modpack, as paths under the game folder.
pub(crate) fn override_paths(pack: &Path, prefixes: &[&str]) -> Result<Vec<String>> {
    let zip = zip::ZipArchive::new(std::fs::File::open(pack)?)?;
    let mut out = Vec::new();
    for prefix in prefixes {
        for name in zip.file_names() {
            if let Some(rel) = name.strip_prefix(prefix) {
                if !rel.is_empty() && !name.ends_with('/') {
                    out.push(rel.to_string());
                }
            }
        }
    }
    Ok(out)
}

/// Unpacks the files under these folders of a modpack into the game folder;
/// on an update, not the player's own files. Gives back what it wrote.
pub(crate) fn extract_overrides(pack: &Path, game: &Path, prefixes: &[&str], update: bool) -> Result<Vec<String>> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(pack)?)?;
    let mut wrote = Vec::new();
    for prefix in prefixes {
        for i in 0..zip.len() {
            let mut e = zip.by_index(i)?;
            let name = e.name().to_string();
            let Some(rel) = name.strip_prefix(prefix) else { continue };
            if rel.is_empty() || e.is_dir() || (update && players_own(rel)) {
                continue;
            }
            let mut out = safe_join(game, rel)?;
            let off = PathBuf::from(format!("{}.disabled", out.display()));
            if update && off.exists() {
                out = off;
            }
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut f = std::fs::File::create(&out)?;
            std::io::copy(&mut e, &mut f)?;
            wrote.push(rel.to_string());
        }
    }
    Ok(wrote)
}

/// Downloads a modpack version from Modrinth and creates an instance from it.
pub async fn install_modpack(st: &AppState, project_id: &str, task: &Task) -> Result<Instance> {
    task.stage("modpack:fetch");
    let proj = project_info(st, project_id).await?;
    let versions: Vec<Value> = net::get_json(&st.http, &format!("{API}/project/{project_id}/version")).await?;
    let version = pick(&versions).context("modpack has no versions")?;
    let file = primary_file(version).context("modpack version has no file")?;
    let path = st
        .paths
        .cache()
        .join("modpacks")
        .join(format!("{}-{}.mrpack", project_id, now_ms()));
    net::fetch(
        &st.http,
        &Dl {
            url: file["url"].as_str().context("url")?.to_string(),
            path: path.clone(),
            sha1: file["hashes"]["sha1"].as_str().map(str::to_string),
            size: None,
        },
    )
    .await?;
    let title = proj["title"].as_str().unwrap_or("Modpack").to_string();
    let r = install_mrpack(
        st,
        &path,
        Some(title.clone()),
        Some(ModpackRef {
            source: "modrinth".into(),
            project_id: project_id.to_string(),
            version_id: version["id"].as_str().unwrap_or_default().to_string(),
            title,
            files: Vec::new(),
        }),
        proj["icon_url"].as_str().map(str::to_string),
        task,
    )
    .await;
    let _ = tokio::fs::remove_file(&path).await;
    r
}

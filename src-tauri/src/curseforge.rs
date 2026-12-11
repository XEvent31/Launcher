//! CurseForge: worlds, and the mods, resource packs and datapacks a world
//! needs. Modrinth has no worlds, so they come from here.

use crate::instances::{self, Instance};
use crate::manual;
use crate::net::{self, Dl};
use crate::state::AppState;
use crate::task::Task;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

const API: &str = "https://api.curseforge.com/v1";
pub(crate) const MINECRAFT: u32 = 432;
const CLASS_MODS: i64 = 6;
const CLASS_RESOURCE_PACKS: i64 = 12;
const CLASS_WORLDS: i64 = 17;
const CLASS_DATAPACKS: i64 = 6945;
/// A file's dependency that has to be there for it to work.
const REQUIRED: i64 = 3;

/// The key built into the app (see build.rs), masked.
static EMBEDDED_KEY: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/cf_key.bin"));

/// Keep in step with `mask` in build.rs.
fn mask(i: usize) -> u8 {
    (i as u8).wrapping_mul(73).wrapping_add(0x5c) ^ 0xa7
}

/// The key the user set in Settings, else the one built in.
async fn key(st: &AppState) -> Result<String> {
    let own = st.settings.read().await.curseforge_key.trim().to_string();
    if !own.is_empty() {
        return Ok(own);
    }
    let built: Vec<u8> = EMBEDDED_KEY.iter().enumerate().map(|(i, b)| b ^ mask(i)).collect();
    let built = String::from_utf8(built).unwrap_or_default();
    if built.is_empty() {
        bail!("CF_NO_KEY");
    }
    Ok(built)
}

pub(crate) async fn get(st: &AppState, path: &str) -> Result<Value> {
    let resp = st.http.get(format!("{API}{path}")).header("x-api-key", key(st).await?).send().await?;
    match resp.status().as_u16() {
        200..=299 => Ok(resp.json().await?),
        401 | 403 => bail!("CF_KEY_REJECTED"),
        code => bail!("CurseForge: HTTP {code}"),
    }
}

pub(crate) fn loader_type(loader: &str) -> Option<u32> {
    Some(match loader {
        "forge" => 1,
        "fabric" => 4,
        "quilt" => 5,
        "neoforge" => 6,
        _ => return None,
    })
}

// ---- search ----

/// One world in the search results, in the shape the interface shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldHit {
    id: String,
    title: String,
    author: String,
    description: String,
    icon: Option<String>,
    downloads: u64,
    updated: String,
    url: Option<String>,
    /// the author does not allow downloads outside CurseForge
    blocked: bool,
}

#[derive(Serialize)]
pub struct WorldResults {
    hits: Vec<WorldHit>,
    total: u64,
}

pub async fn search_worlds(st: &AppState, query: &str, game_version: Option<&str>, offset: u32, sort: &str) -> Result<WorldResults> {
    // CurseForge's sort fields: 2 popularity, 3 last updated, 6 downloads, 11 release date
    let field = match sort {
        "downloads" => 6,
        "newest" => 11,
        "updated" => 3,
        _ => 2,
    };
    let mut url = format!(
        "/mods/search?gameId={MINECRAFT}&classId={CLASS_WORLDS}&searchFilter={}&sortField={field}&sortOrder=desc&index={offset}&pageSize=20",
        urlencoding::encode(query)
    );
    if let Some(v) = game_version {
        url.push_str(&format!("&gameVersion={}", urlencoding::encode(v)));
    }
    let r = get(st, &url).await?;
    let hits = r["data"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(|m| WorldHit {
                    id: m["id"].as_u64().unwrap_or(0).to_string(),
                    title: m["name"].as_str().unwrap_or("").to_string(),
                    author: m["authors"][0]["name"].as_str().unwrap_or("").to_string(),
                    description: m["summary"].as_str().unwrap_or("").to_string(),
                    icon: m["logo"]["thumbnailUrl"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
                    downloads: m["downloadCount"].as_f64().unwrap_or(0.0) as u64,
                    updated: m["dateModified"].as_str().unwrap_or("").to_string(),
                    url: m["links"]["websiteUrl"].as_str().map(str::to_string),
                    blocked: m["allowModDistribution"] == json!(false),
                })
                .collect()
        })
        .unwrap_or_default();
    // CurseForge serves at most the first 10 000 results
    let total = r["pagination"]["totalCount"].as_u64().unwrap_or(0).min(10_000);
    Ok(WorldResults { hits, total })
}

/// A project's page: its description (HTML), screenshots, links and authors.
pub async fn project_page(st: &AppState, mod_id: u64) -> Result<crate::page::ProjectPage> {
    use crate::page::{link, some_text, ProjectPage, Shot};
    let (path, desc_path) = (format!("/mods/{mod_id}"), format!("/mods/{mod_id}/description"));
    let (project, description) = futures::join!(get(st, &path), get(st, &desc_path));
    let p = &project?["data"];
    let names = |v: &Value, key: &str| -> Vec<String> {
        v.as_array().map(|a| a.iter().filter_map(|x| x[key].as_str()).map(str::to_string).collect()).unwrap_or_default()
    };
    let gallery = p["screenshots"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|s| {
                    let url = s["url"].as_str()?.to_string();
                    let thumb = s["thumbnailUrl"].as_str().unwrap_or(&url).to_string();
                    Some(Shot {
                        preview: thumb.clone(),
                        thumb,
                        url,
                        title: some_text(s["title"].as_str()),
                        description: some_text(s["description"].as_str()),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let links = [
        link("source", p["links"]["sourceUrl"].as_str()),
        link("issues", p["links"]["issuesUrl"].as_str()),
        link("wiki", p["links"]["wikiUrl"].as_str()),
    ]
    .into_iter()
    .flatten()
    .collect();
    Ok(ProjectPage {
        source: "curseforge",
        id: mod_id.to_string(),
        title: p["name"].as_str().unwrap_or("").to_string(),
        summary: p["summary"].as_str().unwrap_or("").to_string(),
        body: description.ok().and_then(|d| d["data"].as_str().map(str::to_string)).unwrap_or_default(),
        body_is_html: true,
        html: String::new(),
        // the full logo: the page shows it larger than the list's thumbnail
        icon: some_text(p["logo"]["url"].as_str()).or_else(|| some_text(p["logo"]["thumbnailUrl"].as_str())),
        authors: names(&p["authors"], "name"),
        downloads: p["downloadCount"].as_f64().unwrap_or(0.0) as u64,
        followers: None,
        updated: p["dateModified"].as_str().unwrap_or("").to_string(),
        categories: names(&p["categories"], "name"),
        loaders: vec![],
        gallery,
        links,
        page: some_text(p["links"]["websiteUrl"].as_str()),
    })
}

// ---- files ----

pub(crate) async fn files(st: &AppState, mod_id: u64, game_version: Option<&str>, loader: Option<u32>) -> Result<Vec<Value>> {
    let mut url = format!("/mods/{mod_id}/files?pageSize=50");
    if let Some(v) = game_version {
        url.push_str(&format!("&gameVersion={}", urlencoding::encode(v)));
    }
    if let Some(l) = loader {
        url.push_str(&format!("&modLoaderType={l}"));
    }
    let r = get(st, &url).await?;
    let mut list: Vec<Value> = r["data"].as_array().cloned().unwrap_or_default();
    list.retain(|f| f["isAvailable"] != json!(false));
    // newest first
    list.sort_by(|a, b| b["fileDate"].as_str().unwrap_or("").cmp(a["fileDate"].as_str().unwrap_or("")));
    Ok(list)
}

/// The newest release, else the newest file of any kind.
pub(crate) fn pick(files: &[Value]) -> Option<&Value> {
    files.iter().find(|f| f["releaseType"] == 1).or_else(|| files.first())
}

pub(crate) fn sha1_of(file: &Value) -> Option<String> {
    file["hashes"].as_array()?.iter().find(|h| h["algo"] == 1)?["value"].as_str().map(str::to_string)
}

pub(crate) fn file_name(file: &Value) -> Result<String> {
    let name = file["fileName"].as_str().context("file name")?.to_string();
    if !crate::util::plain_name(&name) {
        bail!("invalid file name from CurseForge");
    }
    Ok(name)
}

fn required(file: &Value) -> Vec<u64> {
    file["dependencies"]
        .as_array()
        .map(|d| d.iter().filter(|d| d["relationType"] == REQUIRED).filter_map(|d| d["modId"].as_u64()).collect())
        .unwrap_or_default()
}

// ---- worlds ----

/// Something a world needs that could not be installed for it.
#[derive(Serialize)]
pub struct Missing {
    name: String,
    url: Option<String>,
    /// blocked: the author allows no downloads outside CurseForge; no_file: nothing
    /// for this version; needs_loader: a mod, but the instance is vanilla;
    /// unsupported: a kind of project that cannot go next to a world (a modpack)
    reason: String,
}

#[derive(Serialize)]
pub struct WorldInstall {
    /// the folder the world went into, under saves
    world: String,
    /// what was installed with it
    installed: Vec<String>,
    missing: Vec<Missing>,
    /// the instance the world went into, when it is not the one asked for as it was:
    /// its loader or version changed, or it was made for this world
    pub instance: Option<Instance>,
    /// "changed" or "created", with `instance`
    change: Option<&'static str>,
}

/// A Minecraft version and the loader to run with it.
#[derive(Clone, PartialEq, Debug)]
struct Target {
    version: String,
    loader: String,
}

fn loader_of(t: i64) -> Option<&'static str> {
    Some(match t {
        1 => "forge",
        4 => "fabric",
        5 => "quilt",
        6 => "neoforge",
        _ => return None,
    })
}

/// "1.21.1" as numbers, for ordering; None for snapshots and loader names.
fn version_key(v: &str) -> Option<Vec<u32>> {
    v.split('.').map(|p| p.parse().ok()).collect()
}

/// Whether mods with files for these targets run on this instance.
fn runs_on(targets: &[Target], version: &str, loader: &str) -> bool {
    targets.iter().any(|t| t.version == version && (t.loader == loader || (loader == "quilt" && t.loader == "fabric")))
}

/// The versions and loaders every one of these mods has a file for.
fn common_targets(mods: &[Value]) -> Vec<Target> {
    let of = |m: &Value| -> Vec<Target> {
        m["latestFilesIndexes"]
            .as_array()
            .map(|l| {
                l.iter()
                    .filter_map(|i| {
                        Some(Target {
                            version: i["gameVersion"].as_str()?.to_string(),
                            loader: loader_of(i["modLoader"].as_i64()?)?.to_string(),
                        })
                    })
                    .filter(|t| version_key(&t.version).is_some())
                    .collect()
            })
            .unwrap_or_default()
    };
    let Some((first, rest)) = mods.split_first() else { return vec![] };
    let mut all = of(first);
    all.dedup();
    for m in rest {
        let these = of(m);
        all.retain(|t| these.contains(t));
    }
    all
}

/// The target needing the least change: the instance's own version first, then
/// its loader, then what the world file names, then the newest version.
fn best_target(targets: &[Target], inst: &Instance, world_file: &Value) -> Option<Target> {
    let named: Vec<String> = world_file["gameVersions"]
        .as_array()
        .map(|v| v.iter().filter_map(|s| s.as_str()).map(str::to_lowercase).collect())
        .unwrap_or_default();
    targets
        .iter()
        .max_by_key(|t| {
            (
                t.version == inst.mc_version,
                t.loader == inst.loader,
                named.contains(&t.version.to_lowercase()),
                named.contains(&t.loader),
                version_key(&t.version),
            )
        })
        .cloned()
}

/// The mods among these project ids, as CurseForge describes them.
async fn mod_projects(st: &AppState, ids: &[u64]) -> Result<Vec<Value>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let resp = st
        .http
        .post(format!("{API}/mods"))
        .header("x-api-key", key(st).await?)
        .json(&json!({ "modIds": ids }))
        .send()
        .await?
        .error_for_status()?;
    let r: Value = resp.json().await?;
    Ok(r["data"].as_array().cloned().unwrap_or_default().into_iter().filter(|p| p["classId"] == CLASS_MODS).collect())
}

fn has_files(dir: &Path, ends: &[&str]) -> bool {
    std::fs::read_dir(dir).is_ok_and(|rd| {
        rd.flatten().any(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            ends.iter().any(|s| n.ends_with(s))
        })
    })
}

/// Whether an instance can take another version and loader as it is: not
/// while it runs or belongs to a modpack, not with mods of its own (they would
/// not run on another loader), and not with worlds when the version changes
/// (they may not survive it).
async fn fits_in_place(st: &AppState, inst: &Instance, t: &Target) -> bool {
    let game = st.paths.game_dir(&inst.id);
    let (mods_dir, saves_dir) = (game.join("mods"), game.join("saves"));
    let running = st.running.lock().await.contains_key(&inst.id) || st.busy.lock().await.contains(&inst.id);
    let (has_mods, has_worlds) = tokio::task::spawn_blocking(move || {
        (has_files(&mods_dir, &[".jar", ".jar.disabled"]), has_files(&saves_dir, &[""]))
    })
    .await
    .unwrap_or((true, true));
    !running && inst.modpack.is_none() && !has_mods && (t.version == inst.mc_version || !has_worlds)
}

/// Downloads a CurseForge world into the instance, then whatever it needs:
/// mods into mods, resource packs into resourcepacks, datapacks into the
/// world's own datapacks folder. Files their authors keep off other apps are
/// downloaded by the user on CurseForge's site (see manual.rs), all in one
/// go, before anything changes.
pub async fn install_world(app: &AppHandle, st: &AppState, instance_id: &str, mod_id: u64, task: &Task) -> Result<WorldInstall> {
    let mut inst = instances::get(st, instance_id).await?;
    let project = get(st, &format!("/mods/{mod_id}")).await?["data"].take();
    let title = project["name"].as_str().unwrap_or("world").to_string();

    task.stage("resolve");
    // a world made for this version; else the newest one (an older world is upgraded when opened)
    let mut list = files(st, mod_id, Some(&inst.mc_version), None).await?;
    if list.is_empty() {
        list = files(st, mod_id, None, None).await?;
    }
    let mut file = pick(&list).context("NO_COMPATIBLE_VERSION")?.clone();

    // The mods the world needs may not run on this instance. Then find the version
    // and loader they all run on, and the world's file for that version.
    let mods = mod_projects(st, &required(&file)).await.unwrap_or_default();
    let targets = common_targets(&mods);
    let mut target = None;
    if !mods.is_empty() && !runs_on(&targets, &inst.mc_version, &inst.loader) {
        if let Some(t) = best_target(&targets, &inst, &file) {
            if t.version != inst.mc_version {
                if let Some(f) = pick(&files(st, mod_id, Some(&t.version), None).await.unwrap_or_default()) {
                    file = f.clone();
                }
            }
            target = Some(t);
        }
    }

    // What the world goes into: the instance as it is, the instance changed, or a
    // new one. Decided now, done only once every file is in hand.
    let plan = match target {
        Some(t) => Some((fits_in_place(st, &inst, &t).await, t)),
        None => None,
    };
    let (version, loader) = match &plan {
        Some((_, t)) => (t.version.clone(), t.loader.clone()),
        None => (inst.mc_version.clone(), inst.loader.clone()),
    };
    // a new instance has nothing yet
    let existing = match &plan {
        Some((false, _)) => None,
        _ => Some(st.paths.game_dir(&inst.id)),
    };
    let (needs, mut missing) = resolve_needs(st, &version, &loader, &file, existing.as_deref(), task).await;

    // the files with no download link, all asked for at once
    let cache = st.paths.cache().join("curseforge");
    let world_page = project["links"]["websiteUrl"].as_str();
    let mut wants = Vec::new();
    if file["downloadUrl"].as_str().is_none() {
        wants.push(want(&title, world_page, &file, true)?);
    }
    for n in needs.iter().filter(|n| n.file["downloadUrl"].as_str().is_none()) {
        wants.push(want(&n.name, n.page.as_deref(), &n.file, false)?);
    }
    let by_hand = if wants.is_empty() {
        HashMap::new()
    } else {
        task.stage("manual");
        manual::obtain(app, &title, wants, &cache.join("manual")).await?
    };

    let world_id = file["id"].as_u64().unwrap_or(0);
    let zip = match by_hand.get(&world_id) {
        Some(p) => p.clone(),
        None => {
            let tmp = cache.join(format!("{world_id}.zip"));
            obtain(st, task, &file, &tmp).await?;
            tmp
        }
    };

    // Only now, with the files in hand, change an instance or make one.
    let mut change = None;
    if let Some((in_place, t)) = plan {
        if in_place {
            inst = instances::change_version(st, &inst.id, &t.version, &t.loader, None).await?;
            change = Some("changed");
        } else {
            // titles run long: "Infinite Lucky SkyBlock | Classic SkyBlock | 26.2!!!"
            let short = title.split(" | ").next().unwrap_or(&title).split(" [").next().unwrap_or(&title).trim();
            let short = if short.is_empty() { title.as_str() } else { short };
            let mut made = instances::create(st, short, &t.version, &t.loader, None).await?;
            made.icon_url = project["logo"]["thumbnailUrl"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
            instances::save(st, &made).await?;
            inst = made;
            change = Some("created");
        }
    }

    task.stage("extract");
    let saves = st.paths.game_dir(&inst.id).join("saves");
    let (zip2, saves2, fallback) = (zip.clone(), saves.clone(), title.clone());
    let world = tokio::task::spawn_blocking(move || extract_world(&zip2, &saves2, &fallback)).await??;
    let _ = tokio::fs::remove_file(&zip).await;

    let (installed, more) = place_needs(st, &inst, needs, &by_hand, &saves.join(&world), task).await;
    missing.extend(more);
    Ok(WorldInstall { world, installed, missing, change, instance: change.map(|_| inst) })
}

/// A file for the user to download on CurseForge's site.
pub(crate) fn want(name: &str, page: Option<&str>, file: &Value, required: bool) -> Result<manual::Want> {
    let file_id = file["id"].as_u64().context("file id")?;
    Ok(manual::Want {
        file_id,
        project: name.to_string(),
        file_name: file_name(file)?,
        // the site's page for this one file, which starts its download
        page: page.map(|p| format!("{}/download/{file_id}", p.trim_end_matches('/'))),
        size: file["fileLength"].as_u64(),
        sha1: sha1_of(file),
        required,
    })
}

/// Unpacks the world in a zip into a new folder under saves and returns its
/// name. The world is the folder holding level.dat, wherever the zip put it.
fn extract_world(zip_path: &Path, saves: &Path, fallback: &str) -> Result<String> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(zip_path)?)?;
    // the shallowest level.dat marks the world's root
    let mut root: Option<PathBuf> = None;
    for i in 0..zip.len() {
        let entry = zip.by_index(i)?;
        let Some(path) = entry.enclosed_name() else { continue };
        if path.file_name().is_some_and(|n| n == "level.dat") && !path.starts_with("__MACOSX") {
            let parent = path.parent().map(Path::to_path_buf).unwrap_or_default();
            if root.as_ref().is_none_or(|r| parent.components().count() < r.components().count()) {
                root = Some(parent);
            }
        }
    }
    let root = root.context("WORLD_INVALID")?;

    let wanted = root.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| fallback.to_string());
    let clean: String = wanted.chars().filter(|c| !"<>:\"/\\|?*".contains(*c) && !c.is_control()).collect();
    let clean = clean.trim().trim_end_matches('.').to_string();
    let base = if clean.is_empty() { "world".to_string() } else { clean };
    let mut folder = base.clone();
    let mut n = 2;
    while saves.join(&folder).exists() {
        folder = format!("{base} ({n})");
        n += 1;
    }
    let dest = saves.join(&folder);
    std::fs::create_dir_all(&dest)?;

    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        let Some(path) = entry.enclosed_name() else { continue };
        let Ok(rel) = path.strip_prefix(&root) else { continue };
        if rel.as_os_str().is_empty() {
            continue;
        }
        let out = dest.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out)?;
        } else {
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            std::io::copy(&mut entry, &mut std::fs::File::create(&out)?)?;
        }
    }
    Ok(folder)
}

/// Something a world needs, found but not fetched yet.
struct Need {
    name: String,
    page: Option<String>,
    class: i64,
    file: Value,
    file_name: String,
}

/// Finds the required dependencies of `first`, and theirs in turn, for this
/// version and loader. `existing` is the instance folder when the world goes
/// into an instance that has files already: a file it has is not fetched.
async fn resolve_needs(
    st: &AppState,
    version: &str,
    loader: &str,
    first: &Value,
    existing: Option<&Path>,
    task: &Task,
) -> (Vec<Need>, Vec<Missing>) {
    let (mut needs, mut missing) = (Vec::new(), Vec::new());
    let mut queue = required(first);
    let mut seen = HashSet::new();

    while let Some(id) = queue.pop() {
        if !seen.insert(id) {
            continue;
        }
        let project = match get(st, &format!("/mods/{id}")).await {
            Ok(mut p) => p["data"].take(),
            Err(_) => {
                missing.push(Missing { name: format!("#{id}"), url: None, reason: "no_file".into() });
                continue;
            }
        };
        let name = project["name"].as_str().unwrap_or("?").to_string();
        let page = project["links"]["websiteUrl"].as_str().map(str::to_string);
        let miss = |reason: &str| Missing { name: name.clone(), url: page.clone(), reason: reason.into() };
        task.stage(&format!("resolve:{name}"));

        let class = project["classId"].as_i64().unwrap_or(0);
        let mc = Some(version);
        let list = match class {
            CLASS_MODS => {
                if loader == "vanilla" {
                    missing.push(miss("needs_loader"));
                    continue;
                }
                let mut l = files(st, id, mc, loader_type(loader)).await.unwrap_or_default();
                // Quilt runs Fabric mods
                if l.is_empty() && loader == "quilt" {
                    l = files(st, id, mc, Some(4)).await.unwrap_or_default();
                }
                l
            }
            CLASS_RESOURCE_PACKS | CLASS_DATAPACKS => {
                let l = files(st, id, mc, None).await.unwrap_or_default();
                if l.is_empty() { files(st, id, None, None).await.unwrap_or_default() } else { l }
            }
            _ => {
                missing.push(miss("unsupported"));
                continue;
            }
        };
        let Some(file) = pick(&list) else {
            missing.push(miss("no_file"));
            continue;
        };
        let Ok(fname) = file_name(file) else {
            missing.push(miss("no_file"));
            continue;
        };
        queue.extend(required(file));
        // the same file is there already: nothing to fetch, not even by hand
        let sub = match class {
            CLASS_MODS => Some("mods"),
            CLASS_RESOURCE_PACKS => Some("resourcepacks"),
            _ => None, // datapacks go into the new world
        };
        if let (Some(game), Some(sub)) = (existing, sub) {
            let dir = game.join(sub);
            if dir.join(&fname).exists() || dir.join(format!("{fname}.disabled")).exists() {
                continue;
            }
        }
        needs.push(Need { name, page, class, file: file.clone(), file_name: fname });
    }
    (needs, missing)
}

/// Puts what the world needs in place: downloaded, or taken from what the
/// user downloaded by hand. A file with no link that the user went on without
/// is reported missing.
async fn place_needs(
    st: &AppState,
    inst: &Instance,
    needs: Vec<Need>,
    by_hand: &HashMap<u64, PathBuf>,
    world: &Path,
    task: &Task,
) -> (Vec<String>, Vec<Missing>) {
    let game = st.paths.game_dir(&inst.id);
    let mods = game.join("mods");
    let mods2 = mods.clone();
    // the mods the instance has, by the id inside each jar: the same mod may come from Modrinth under another file name
    let mut have: HashSet<String> = tokio::task::spawn_blocking(move || installed_mod_ids(&mods2)).await.unwrap_or_default();
    let (mut installed, mut missing) = (Vec::new(), Vec::new());

    for n in needs {
        let miss = |reason: &str| Missing { name: n.name.clone(), url: n.page.clone(), reason: reason.into() };
        let dir = match n.class {
            CLASS_MODS => mods.clone(),
            CLASS_RESOURCE_PACKS => game.join("resourcepacks"),
            _ => world.join("datapacks"),
        };
        let dest = dir.join(&n.file_name);
        if dest.exists() || dir.join(format!("{}.disabled", n.file_name)).exists() {
            continue;
        }
        // fetched aside first: a mod is checked against the instance's own
        let tmp = match by_hand.get(&n.file["id"].as_u64().unwrap_or(0)) {
            Some(p) => p.clone(),
            None if n.file["downloadUrl"].as_str().is_none() => {
                missing.push(miss("blocked"));
                continue;
            }
            None => {
                let tmp = st.paths.cache().join("curseforge").join(&n.file_name);
                if obtain(st, task, &n.file, &tmp).await.is_err() {
                    missing.push(miss("no_file"));
                    continue;
                }
                tmp
            }
        };
        if n.class == CLASS_MODS {
            let tmp2 = tmp.clone();
            let ids = tokio::task::spawn_blocking(move || jar_mod_ids(&tmp2)).await.unwrap_or_default();
            if !ids.is_empty() && ids.iter().any(|i| have.contains(i)) {
                let _ = tokio::fs::remove_file(&tmp).await;
                continue;
            }
            have.extend(ids);
        }
        match put(&tmp, &dest).await {
            Ok(()) => installed.push(n.name.clone()),
            Err(_) => missing.push(miss("no_file")),
        }
    }
    (installed, missing)
}

/// Moves a file into place, copying when it is on another drive.
pub(crate) async fn put(from: &Path, to: &Path) -> Result<()> {
    if let Some(dir) = to.parent() {
        tokio::fs::create_dir_all(dir).await?;
    }
    if tokio::fs::rename(from, to).await.is_err() {
        let copied = tokio::fs::copy(from, to).await;
        let _ = tokio::fs::remove_file(from).await;
        copied?;
    }
    Ok(())
}

/// Downloads a CurseForge file to `dest`. A file its author keeps off other
/// apps has no download link and fails with CF_BLOCKED: it is downloaded on
/// CurseForge's site instead (see manual.rs).
pub(crate) async fn obtain(st: &AppState, task: &Task, file: &Value, dest: &Path) -> Result<()> {
    let name = file_name(file)?;
    let Some(url) = file["downloadUrl"].as_str() else { bail!("CF_BLOCKED") };
    task.stage(&format!("download:{name}"));
    net::fetch(&st.http, &Dl { url: url.to_string(), path: dest.to_path_buf(), sha1: sha1_of(file), size: file["fileLength"].as_u64() }).await
}

/// The ids of every mod in a mods folder, read from inside the jars.
fn installed_mod_ids(mods: &Path) -> HashSet<String> {
    let Ok(rd) = std::fs::read_dir(mods) else { return HashSet::new() };
    rd.flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_lowercase();
            n.ends_with(".jar") || n.ends_with(".jar.disabled")
        })
        .flat_map(|e| jar_mod_ids(&e.path()))
        .collect()
}

/// The mod ids a jar declares, for Fabric, Quilt, Forge and NeoForge.
fn jar_mod_ids(jar: &Path) -> Vec<String> {
    let Ok(f) = std::fs::File::open(jar) else { return vec![] };
    let Ok(mut zip) = zip::ZipArchive::new(f) else { return vec![] };
    let mut read = |name: &str| -> Option<String> {
        let mut s = String::new();
        zip.by_name(name).ok()?.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let mut ids = Vec::new();
    if let Some(v) = read("fabric.mod.json").and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        ids.extend(v["id"].as_str().map(str::to_string));
    }
    if let Some(v) = read("quilt.mod.json").and_then(|s| serde_json::from_str::<Value>(&s).ok()) {
        ids.extend(v["quilt_loader"]["id"].as_str().map(str::to_string));
    }
    for toml in ["META-INF/mods.toml", "META-INF/neoforge.mods.toml"] {
        if let Some(s) = read(toml) {
            ids.extend(toml_mod_ids(&s));
        }
    }
    ids
}

/// `modId` values of the [[mods]] tables in a mods.toml; [[dependencies]]
/// tables carry a modId too, of the mods they need, and are skipped.
fn toml_mod_ids(toml: &str) -> Vec<String> {
    let mut in_mods = false;
    let mut ids = Vec::new();
    for line in toml.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            // a header may carry a comment: [[mods]] #mandatory
            in_mods = line.split('#').next().unwrap_or("").trim() == "[[mods]]";
            continue;
        }
        if !in_mods {
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == "modId" {
                let v = v.split('#').next().unwrap_or("").trim().trim_matches(|c| c == '"' || c == '\'');
                if !v.is_empty() {
                    ids.push(v.to_string());
                }
            }
        }
    }
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_toml_ids_skip_dependencies() {
        let toml = r#"
modLoader="javafml"
[[mods]]
modId="appleskin" # the mod
version="1.0"
[[dependencies.appleskin]]
modId="neoforge"
mandatory=true
[[mods]] #mandatory
modId = 'second'
"#;
        assert_eq!(toml_mod_ids(toml), vec!["appleskin", "second"]);
    }

    #[test]
    fn picks_the_smallest_change() {
        let m = |idx: Value| json!({ "latestFilesIndexes": idx });
        let a = m(json!([
            {"gameVersion": "1.21.1", "modLoader": 4}, {"gameVersion": "1.21.1", "modLoader": 6},
            {"gameVersion": "1.20.1", "modLoader": 1}, {"gameVersion": "1.21.4", "modLoader": 4},
        ]));
        let b = m(json!([{"gameVersion": "1.21.1", "modLoader": 4}, {"gameVersion": "1.21.4", "modLoader": 4}, {"gameVersion": "1.20.1", "modLoader": 1}]));
        let targets = common_targets(&[a, b]);
        assert_eq!(targets.len(), 3);
        let inst = |v: &str, l: &str| Instance { mc_version: v.into(), loader: l.into(), ..Default::default() };
        let t = |v: &str, l: &str| Target { version: v.into(), loader: l.into() };
        // same version, other loader
        assert_eq!(best_target(&targets, &inst("1.21.1", "neoforge"), &json!({})), Some(t("1.21.1", "fabric")));
        // same loader, other version
        assert_eq!(best_target(&targets, &inst("1.20.4", "forge"), &json!({})), Some(t("1.20.1", "forge")));
        // nothing matches: what the world file names, else the newest
        assert_eq!(best_target(&targets, &inst("1.19.2", "vanilla"), &json!({"gameVersions": ["1.20.1"]})), Some(t("1.20.1", "forge")));
        assert_eq!(best_target(&targets, &inst("1.19.2", "vanilla"), &json!({})), Some(t("1.21.4", "fabric")));
        // Fabric mods run on Quilt
        assert!(runs_on(&targets, "1.21.1", "quilt"));
        assert!(!runs_on(&targets, "1.21.1", "forge"));
    }

    #[test]
    fn key_mask_round_trips() {
        let key = b"$2a$10$abc";
        let masked: Vec<u8> = key.iter().enumerate().map(|(i, b)| b ^ mask(i)).collect();
        let back: Vec<u8> = masked.iter().enumerate().map(|(i, b)| b ^ mask(i)).collect();
        assert_eq!(back, key);
        assert_ne!(masked, key);
    }
}

// ---- modpacks (.zip with a manifest.json) ----

const CLASS_SHADERS: i64 = 6552;

/// Whether a zip is a CurseForge modpack: it has the manifest at its root.
pub fn is_pack(path: &Path) -> bool {
    let Ok(f) = std::fs::File::open(path) else { return false };
    let Ok(mut zip) = zip::ZipArchive::new(f) else { return false };
    let mut s = String::new();
    let ok = zip.by_name("manifest.json").map(|mut e| e.read_to_string(&mut s).is_ok()).unwrap_or(false);
    ok && serde_json::from_str::<Value>(&s).is_ok_and(|m| m["manifestType"] == "minecraftModpack" || m["minecraft"].is_object())
}

pub(crate) async fn post(st: &AppState, path: &str, body: Value) -> Result<Value> {
    let resp = st.http.post(format!("{API}{path}")).header("x-api-key", key(st).await?).json(&body).send().await?;
    match resp.status().as_u16() {
        200..=299 => Ok(resp.json().await?),
        401 | 403 => bail!("CF_KEY_REJECTED"),
        code => bail!("CurseForge: HTTP {code}"),
    }
}

/// "forge-47.2.0" → ("forge", "47.2.0"). Old NeoForge packs write the
/// Minecraft version in it too: "neoforge-1.20.1-47.1.106".
fn pack_loader(id: &str, mc: &str) -> Option<(String, String)> {
    let (name, version) = id.split_once('-')?;
    let loader = match name {
        "forge" | "fabric" | "quilt" | "neoforge" => name,
        _ => return None,
    };
    let version = version.strip_prefix(&format!("{mc}-")).unwrap_or(version);
    Some((loader.to_string(), version.to_string()))
}

/// A modpack made into an instance, and what could not go into it.
#[derive(Serialize)]
pub struct PackInstall {
    pub instance: Instance,
    pub missing: Vec<Missing>,
}

/// Makes an instance from a CurseForge modpack zip. Files whose authors keep
/// them off other apps are asked for on CurseForge's site, all at once, before
/// anything is made; any the user goes on without are reported missing.
pub async fn install_pack(app: &AppHandle, st: &AppState, pack: &Path, task: &Task) -> Result<PackInstall> {
    Ok(apply_pack(app, st, pack, None, task).await?.0)
}

/// The Minecraft version and loader a CurseForge pack's manifest asks for.
fn manifest_target(manifest: &Value) -> Result<(String, String, Option<String>)> {
    let mc = manifest["minecraft"]["version"].as_str().context("modpack without Minecraft version")?.to_string();
    let loaders = manifest["minecraft"]["modLoaders"].as_array().cloned().unwrap_or_default();
    let primary = loaders.iter().find(|l| l["primary"] == true).or_else(|| loaders.first());
    Ok(match primary.and_then(|l| l["id"].as_str()).and_then(|id| pack_loader(id, &mc)) {
        Some((l, v)) => (mc, l, Some(v)),
        None => (mc, "vanilla".to_string(), None),
    })
}

fn read_manifest(pack: &Path) -> Result<Value> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(pack)?)?;
    let mut s = String::new();
    zip.by_name("manifest.json").context("not a CurseForge modpack")?.read_to_string(&mut s)?;
    Ok(serde_json::from_str(&s)?)
}

fn overrides_prefix(manifest: &Value) -> String {
    format!("{}/", manifest["overrides"].as_str().unwrap_or("overrides").trim_matches('/'))
}

/// Every file a CurseForge pack owns, as a path under the game folder. Its
/// files' folders depend on their projects, so each name is given under every
/// content folder.
pub async fn pack_paths(st: &AppState, pack: &Path) -> Result<std::collections::BTreeSet<String>> {
    let manifest = read_manifest(pack)?;
    let ids: Vec<u64> = manifest["files"].as_array().into_iter().flatten().filter_map(|f| f["fileID"].as_u64()).collect();
    let mut out = std::collections::BTreeSet::new();
    if !ids.is_empty() {
        let files = post(st, "/mods/files", json!({ "fileIds": ids })).await?["data"].as_array().cloned().unwrap_or_default();
        for f in &files {
            if let Ok(name) = file_name(f) {
                for dir in ["mods", "resourcepacks", "shaderpacks"] {
                    out.insert(format!("{dir}/{name}"));
                }
            }
        }
    }
    out.extend(crate::modrinth::override_paths(pack, &[overrides_prefix(&manifest).as_str()])?);
    Ok(out)
}

/// Puts a CurseForge pack into a new instance, or into `into` as an update
/// (its version and loader follow the pack; the player's own settings,
/// servers and worlds stay). Gives back the files the pack owns too.
pub async fn apply_pack(app: &AppHandle, st: &AppState, pack: &Path, into: Option<&Instance>, task: &Task) -> Result<(PackInstall, std::collections::BTreeSet<String>)> {
    let update = into.is_some();
    task.stage("modpack:read");
    let manifest = read_manifest(pack)?;
    let (mc, loader, loader_version) = manifest_target(&manifest)?;
    let name = manifest["name"].as_str().filter(|s| !s.trim().is_empty()).unwrap_or("Modpack").to_string();

    // every file and its project, two requests for the whole pack
    task.stage("modpack:files");
    let entries = manifest["files"].as_array().cloned().unwrap_or_default();
    let file_ids: Vec<u64> = entries.iter().filter_map(|f| f["fileID"].as_u64()).collect();
    let mod_ids: Vec<u64> = entries.iter().filter_map(|f| f["projectID"].as_u64()).collect();
    let files: Vec<Value> = if file_ids.is_empty() {
        Vec::new()
    } else {
        post(st, "/mods/files", json!({ "fileIds": file_ids })).await?["data"].as_array().cloned().unwrap_or_default()
    };
    let projects: HashMap<u64, Value> = if mod_ids.is_empty() {
        HashMap::new()
    } else {
        post(st, "/mods", json!({ "modIds": mod_ids, "filterPcOnly": false }))
            .await?["data"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| Some((p["id"].as_u64()?, p)))
            .collect()
    };
    let by_id: HashMap<u64, &Value> = files.iter().filter_map(|f| Some((f["id"].as_u64()?, f))).collect();

    let mut missing = Vec::new();
    let mut needs = Vec::new();
    for e in &entries {
        let (Some(pid), Some(fid)) = (e["projectID"].as_u64(), e["fileID"].as_u64()) else { continue };
        let project = projects.get(&pid);
        let pname = project.and_then(|p| p["name"].as_str()).map(str::to_string).unwrap_or_else(|| format!("#{pid}"));
        let page = project.and_then(|p| p["links"]["websiteUrl"].as_str()).map(str::to_string);
        let Some(file) = by_id.get(&fid) else {
            missing.push(Missing { name: pname, url: page, reason: "no_file".into() });
            continue;
        };
        let Ok(fname) = file_name(file) else {
            missing.push(Missing { name: pname, url: page, reason: "no_file".into() });
            continue;
        };
        let class = project.and_then(|p| p["classId"].as_i64()).unwrap_or(CLASS_MODS);
        needs.push(Need { name: pname, page, class, file: (*file).clone(), file_name: fname });
    }

    // the files with no download link, all asked for at once
    let cache = st.paths.cache().join("curseforge");
    let wants: Vec<manual::Want> = needs
        .iter()
        .filter(|n| n.file["downloadUrl"].as_str().is_none())
        .filter_map(|n| want(&n.name, n.page.as_deref(), &n.file, false).ok())
        .collect();
    let by_hand = if wants.is_empty() {
        HashMap::new()
    } else {
        task.stage("manual");
        manual::obtain(app, &name, wants, &cache.join("manual")).await?
    };

    // only now, with the files in hand, make the instance or move it on
    let inst = match into {
        None => instances::create(st, &name, &mc, &loader, loader_version).await?,
        Some(i) if i.mc_version != mc || i.loader != loader || i.loader_version != loader_version => {
            instances::change_version(st, &i.id, &mc, &loader, loader_version).await?
        }
        Some(i) => i.clone(),
    };
    let game = st.paths.game_dir(&inst.id);
    let dir_of = |class: i64| match class {
        CLASS_RESOURCE_PACKS => "resourcepacks",
        CLASS_SHADERS => "shaderpacks",
        CLASS_DATAPACKS => "datapacks",
        _ => "mods",
    };

    task.stage("modpack:files");
    let mut dls = Vec::new();
    let mut owned = std::collections::BTreeSet::new();
    for n in &needs {
        owned.insert(format!("{}/{}", dir_of(n.class), n.file_name));
        let mut dest = game.join(dir_of(n.class)).join(&n.file_name);
        // a mod the player turned off stays off
        let off = game.join(dir_of(n.class)).join(format!("{}.disabled", n.file_name));
        if update && off.exists() {
            dest = off;
        }
        let fid = n.file["id"].as_u64().unwrap_or(0);
        if let Some(p) = by_hand.get(&fid) {
            if put(p, &dest).await.is_err() {
                missing.push(Missing { name: n.name.clone(), url: n.page.clone(), reason: "no_file".into() });
            }
        } else if let Some(url) = n.file["downloadUrl"].as_str() {
            dls.push(Dl { url: url.to_string(), path: dest, sha1: sha1_of(&n.file), size: n.file["fileLength"].as_u64() });
        } else {
            missing.push(Missing { name: n.name.clone(), url: n.page.clone(), reason: "blocked".into() });
        }
    }
    let conc = st.settings.read().await.concurrency;
    net::fetch_all(&st.http, dls, conc, |d, t| task.progress(d, t)).await?;

    task.stage("modpack:overrides");
    let prefix = overrides_prefix(&manifest);
    let (pack, game2) = (pack.to_path_buf(), game.clone());
    let put = tokio::task::spawn_blocking(move || crate::modrinth::extract_overrides(&pack, &game2, &[prefix.as_str()], update)).await??;
    owned.extend(put);
    Ok((PackInstall { instance: inst, missing }, owned))
}

#[cfg(test)]
mod pack_tests {
    use super::pack_loader;

    #[test]
    fn loader_ids() {
        assert_eq!(pack_loader("forge-47.2.0", "1.20.1"), Some(("forge".into(), "47.2.0".into())));
        assert_eq!(pack_loader("fabric-0.15.11", "1.21"), Some(("fabric".into(), "0.15.11".into())));
        assert_eq!(pack_loader("neoforge-1.20.1-47.1.106", "1.20.1"), Some(("neoforge".into(), "47.1.106".into())));
        assert_eq!(pack_loader("neoforge-21.1.77", "1.21.1"), Some(("neoforge".into(), "21.1.77".into())));
        assert_eq!(pack_loader("liteloader-1", "1.12"), None);
    }
}

// ---- Discover: search, content and modpacks ----

const CLASS_MODPACKS: i64 = 4471;

/// The CurseForge class of a Discover kind; datapacks and worlds have their own ways.
pub fn class_of(kind: &str) -> Option<i64> {
    Some(match kind {
        "mod" => CLASS_MODS,
        "modpack" => CLASS_MODPACKS,
        "resourcepack" => CLASS_RESOURCE_PACKS,
        "shader" => CLASS_SHADERS,
        _ => return None,
    })
}

/// One project in CurseForge's search results.
#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub author: String,
    pub description: String,
    pub icon: Option<String>,
    pub downloads: u64,
    pub updated: String,
    pub created: String,
    pub url: Option<String>,
    /// the author does not allow downloads outside CurseForge
    pub blocked: bool,
}

fn hit(m: &Value) -> Hit {
    Hit {
        id: m["id"].as_u64().unwrap_or(0).to_string(),
        slug: m["slug"].as_str().unwrap_or("").to_string(),
        title: m["name"].as_str().unwrap_or("").to_string(),
        author: m["authors"][0]["name"].as_str().unwrap_or("").to_string(),
        description: m["summary"].as_str().unwrap_or("").to_string(),
        icon: m["logo"]["thumbnailUrl"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
        downloads: m["downloadCount"].as_f64().unwrap_or(0.0) as u64,
        updated: m["dateModified"].as_str().unwrap_or("").to_string(),
        created: m["dateReleased"].as_str().or(m["dateCreated"].as_str()).unwrap_or("").to_string(),
        url: m["links"]["websiteUrl"].as_str().map(str::to_string),
        blocked: m["allowModDistribution"] == json!(false),
    }
}

/// A name with only its letters and digits, lowercased: "Sodium Extra!" and
/// "sodium-extra" both become "sodiumextra".
pub fn norm(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// CurseForge's category for one of Modrinth's category names, matched by name
/// ("worldgen" is "World Gen", "library" is in "API and Library").
async fn category_id(st: &AppState, class: i64, name: &str) -> Option<u64> {
    let cache = st.paths.cache().join(format!("cf-categories-{class}.json"));
    let fresh = std::fs::metadata(&cache)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.elapsed().ok())
        .is_some_and(|age| age < std::time::Duration::from_secs(86400));
    let list: Vec<Value> = match fresh.then(|| std::fs::read(&cache).ok()).flatten().and_then(|b| serde_json::from_slice(&b).ok()) {
        Some(l) => l,
        None => {
            let l = get(st, &format!("/categories?gameId={MINECRAFT}&classId={class}")).await.ok()?["data"].as_array().cloned()?;
            let _ = crate::util::write_json(&cache, &l).await;
            l
        }
    };
    let want = norm(name);
    let named = |c: &&Value| norm(c["name"].as_str().unwrap_or(""));
    list.iter()
        .find(|c| named(c) == want)
        .or_else(|| list.iter().find(|c| named(c).contains(&want)))
        .and_then(|c| c["id"].as_u64())
}

/// Searches one kind of project. CurseForge serves at most the first 10 000.
#[allow(clippy::too_many_arguments)]
pub async fn search(
    st: &AppState,
    query: &str,
    kind: &str,
    game_version: Option<&str>,
    loader: Option<&str>,
    category: Option<&str>,
    offset: u32,
    size: u32,
    sort: &str,
) -> Result<(Vec<Hit>, u64)> {
    let Some(class) = class_of(kind) else { return Ok((vec![], 0)) };
    if offset + size > 10_000 {
        return Ok((vec![], 10_000));
    }
    // CurseForge's sort fields: 2 popularity, 3 last updated, 6 downloads, 11 release date
    let field = match sort {
        "downloads" => 6,
        "newest" => 11,
        "updated" => 3,
        _ => 2,
    };
    let mut url = format!(
        "/mods/search?gameId={MINECRAFT}&classId={class}&searchFilter={}&sortField={field}&sortOrder=desc&index={offset}&pageSize={size}",
        urlencoding::encode(query)
    );
    if let Some(v) = game_version {
        url.push_str(&format!("&gameVersion={}", urlencoding::encode(v)));
    }
    if kind == "mod" || kind == "modpack" {
        if let Some(t) = loader.and_then(loader_type) {
            url.push_str(&format!("&modLoaderType={t}"));
        }
    }
    if let Some(c) = category.filter(|c| !c.is_empty()) {
        // a category CurseForge does not have: nothing from it
        let Some(id) = category_id(st, class, c).await else { return Ok((vec![], 0)) };
        url.push_str(&format!("&categoryId={id}"));
    }
    let r = get(st, &url).await?;
    let hits = r["data"].as_array().map(|l| l.iter().map(hit).collect()).unwrap_or_default();
    Ok((hits, r["pagination"]["totalCount"].as_u64().unwrap_or(0).min(10_000)))
}

/// What a content install put in, and what it could not.
#[derive(Serialize)]
pub struct ContentInstall {
    pub installed: Vec<String>,
    missing: Vec<Missing>,
}

/// The newest file of a mod, resource pack or shader for an instance.
async fn file_for(st: &AppState, inst: &Instance, mod_id: u64, class: i64) -> Result<Value> {
    let mc = Some(inst.mc_version.as_str());
    let list = if class == CLASS_MODS {
        if inst.loader == "vanilla" {
            bail!("NO_COMPATIBLE_VERSION");
        }
        let mut l = files(st, mod_id, mc, loader_type(&inst.loader)).await?;
        // Quilt runs Fabric mods
        if l.is_empty() && inst.loader == "quilt" {
            l = files(st, mod_id, mc, Some(4)).await?;
        }
        l
    } else {
        let l = files(st, mod_id, mc, None).await?;
        if l.is_empty() { files(st, mod_id, None, None).await? } else { l }
    };
    pick(&list).cloned().context("NO_COMPATIBLE_VERSION")
}

/// Installs a CurseForge mod, resource pack or shader into an instance, with
/// the mods it requires. Files whose authors keep them off other apps are
/// asked for on CurseForge's site first.
pub async fn install_content(app: &AppHandle, st: &AppState, instance_id: &str, mod_id: u64, task: &Task) -> Result<ContentInstall> {
    let inst = instances::get(st, instance_id).await?;
    let project = get(st, &format!("/mods/{mod_id}")).await?["data"].take();
    let title = project["name"].as_str().unwrap_or("?").to_string();
    let class = project["classId"].as_i64().unwrap_or(0);
    let sub = match class {
        CLASS_MODS => "mods",
        CLASS_RESOURCE_PACKS => "resourcepacks",
        CLASS_SHADERS => "shaderpacks",
        _ => bail!("unsupported CurseForge project"),
    };
    task.stage("resolve");
    let file = file_for(st, &inst, mod_id, class).await?;
    let fname = file_name(&file)?;
    let game = st.paths.game_dir(&inst.id);
    let (needs, mut missing) = resolve_needs(st, &inst.mc_version, &inst.loader, &file, Some(&game), task).await;
    // a datapack a mod needs has no world to go into here
    let (needs, other): (Vec<Need>, Vec<Need>) = needs.into_iter().partition(|n| n.class == CLASS_MODS || n.class == CLASS_RESOURCE_PACKS);
    missing.extend(other.into_iter().map(|n| Missing { name: n.name, url: n.page, reason: "unsupported".into() }));

    let page = project["links"]["websiteUrl"].as_str();
    let mut wants = Vec::new();
    if file["downloadUrl"].as_str().is_none() {
        wants.push(want(&title, page, &file, true)?);
    }
    for n in needs.iter().filter(|n| n.file["downloadUrl"].as_str().is_none()) {
        wants.push(want(&n.name, n.page.as_deref(), &n.file, false)?);
    }
    let cache = st.paths.cache().join("curseforge");
    let by_hand = if wants.is_empty() {
        HashMap::new()
    } else {
        task.stage("manual");
        manual::obtain(app, &title, wants, &cache.join("manual")).await?
    };

    let dest = game.join(sub).join(&fname);
    match by_hand.get(&file["id"].as_u64().unwrap_or(0)) {
        Some(p) => put(p, &dest).await?,
        None => obtain(st, task, &file, &dest).await?,
    }
    // remembered like Modrinth content: its name, version and project
    let mut index = instances::load_index(st, &inst.id).await;
    index.insert(
        instances::index_key(sub, &fname),
        instances::ContentMeta {
            title: title.clone(),
            version_number: file["displayName"].as_str().unwrap_or("").to_string(),
            icon_url: project["logo"]["thumbnailUrl"].as_str().filter(|s| !s.is_empty()).map(str::to_string),
            sha1: sha1_of(&file).unwrap_or_default(),
            cf_id: Some(mod_id),
            cf_file: file["id"].as_u64(),
            ..Default::default()
        },
    );
    instances::save_index(st, &inst.id, &index).await?;

    let (mut installed, more) = place_needs(st, &inst, needs, &by_hand, &game.join("saves"), task).await;
    missing.extend(more);
    installed.insert(0, title);
    Ok(ContentInstall { installed, missing })
}

/// A CurseForge file in hand: downloaded, or asked for on the site when its
/// author keeps it off other apps.
pub(crate) async fn fetch_file(app: &AppHandle, st: &AppState, title: &str, page: Option<&str>, file: &Value, task: &Task) -> Result<PathBuf> {
    let cache = st.paths.cache().join("curseforge");
    let fid = file["id"].as_u64().context("file id")?;
    if file["downloadUrl"].as_str().is_none() {
        task.stage("manual");
        let got = manual::obtain(app, title, vec![want(title, page, file, true)?], &cache.join("manual")).await?;
        return got.get(&fid).cloned().context("CF_BLOCKED");
    }
    let path = cache.join(format!("pack-{fid}.zip"));
    obtain(st, task, file, &path).await?;
    Ok(path)
}

/// Makes an instance from a CurseForge modpack, its newest file.
pub async fn install_modpack(app: &AppHandle, st: &AppState, mod_id: u64, task: &Task) -> Result<PackInstall> {
    task.stage("modpack:fetch");
    let project = get(st, &format!("/mods/{mod_id}")).await?["data"].take();
    let title = project["name"].as_str().unwrap_or("Modpack").to_string();
    let list = files(st, mod_id, None, None).await?;
    let file = pick(&list).context("modpack has no files")?.clone();
    let zip = fetch_file(app, st, &title, project["links"]["websiteUrl"].as_str(), &file, task).await?;
    let made = apply_pack(app, st, &zip, None, task).await;
    let _ = tokio::fs::remove_file(&zip).await;
    let (mut made, owned) = made?;
    let files = crate::packupdate::content_only(owned);
    made.instance.modpack = Some(instances::ModpackRef {
        source: "curseforge".into(),
        project_id: mod_id.to_string(),
        version_id: file["id"].as_u64().unwrap_or(0).to_string(),
        title,
        files,
    });
    made.instance.icon_url = project["logo"]["thumbnailUrl"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    instances::save(st, &made.instance).await?;
    Ok(made)
}

// ---- export as a CurseForge modpack ----

/// MurmurHash2, 32-bit.
fn murmur2(data: &[u8], seed: u32) -> u32 {
    const M: u32 = 0x5bd1_e995;
    let mut h = seed ^ data.len() as u32;
    let (chunks, rest) = data.as_chunks::<4>();
    for c in chunks {
        let mut k = u32::from_le_bytes(*c);
        k = k.wrapping_mul(M);
        k ^= k >> 24;
        k = k.wrapping_mul(M);
        h = h.wrapping_mul(M) ^ k;
    }
    if !rest.is_empty() {
        for (i, b) in rest.iter().enumerate().rev() {
            h ^= (*b as u32) << (8 * i);
        }
        h = h.wrapping_mul(M);
    }
    h ^= h >> 13;
    h = h.wrapping_mul(M);
    h ^ (h >> 15)
}

/// CurseForge's fingerprint of a file: MurmurHash2 with seed 1 over its bytes
/// without tabs, line breaks and spaces.
pub fn fingerprint(data: &[u8]) -> u32 {
    let kept: Vec<u8> = data.iter().copied().filter(|b| !matches!(b, 9 | 10 | 13 | 32)).collect();
    murmur2(&kept, 1)
}

/// The loader as a CurseForge manifest names it ("forge-47.2.0").
fn manifest_loader(loader: &str, version: &str) -> Option<String> {
    matches!(loader, "forge" | "neoforge" | "fabric" | "quilt").then(|| format!("{loader}-{version}"))
}

/// Writes the instance as a CurseForge modpack: files CurseForge knows by
/// fingerprint become entries in manifest.json, everything else goes in as
/// overrides.
pub async fn export_pack(st: &AppState, instance_id: &str, out: PathBuf, task: &Task) -> Result<()> {
    let inst = instances::get(st, instance_id).await?;
    let game = st.paths.game_dir(instance_id);
    task.stage("export");
    // every enabled file in the content folders, with its fingerprint
    let g = game.clone();
    let found: Vec<(String, u32)> = tokio::task::spawn_blocking(move || -> Result<Vec<(String, u32)>> {
        let mut out = Vec::new();
        for dir in ["mods", "resourcepacks", "shaderpacks"] {
            let Ok(rd) = std::fs::read_dir(g.join(dir)) else { continue };
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.ends_with(".disabled") || !e.path().is_file() {
                    continue;
                }
                out.push((format!("{dir}/{name}"), fingerprint(&std::fs::read(e.path())?)));
            }
        }
        Ok(out)
    })
    .await??;

    let mut known: HashMap<u32, (u64, u64)> = HashMap::new();
    for chunk in found.chunks(500) {
        let prints: Vec<u32> = chunk.iter().map(|(_, f)| *f).collect();
        let r = post(st, &format!("/fingerprints/{MINECRAFT}"), json!({ "fingerprints": prints })).await?;
        for m in r["data"]["exactMatches"].as_array().into_iter().flatten() {
            let file = &m["file"];
            if let (Some(p), Some(f), Some(fp)) = (file["modId"].as_u64(), file["id"].as_u64(), file["fileFingerprint"].as_u64()) {
                known.insert(fp as u32, (p, f));
            }
        }
    }

    let mut files = Vec::new();
    let mut overrides: Vec<String> = Vec::new();
    for (rel, fp) in found {
        match known.get(&fp) {
            Some((p, f)) => files.push(json!({ "projectID": p, "fileID": f, "required": true })),
            None => overrides.push(rel),
        }
    }
    let loaders: Vec<Value> = inst
        .loader_version
        .as_deref()
        .and_then(|v| manifest_loader(&inst.loader, v))
        .map(|id| json!({ "id": id, "primary": true }))
        .into_iter()
        .collect();
    let manifest = json!({
        "minecraft": { "version": inst.mc_version, "modLoaders": loaders },
        "manifestType": "minecraftModpack",
        "manifestVersion": 1,
        "name": inst.name,
        "version": "1.0.0",
        "author": "",
        "files": files,
        "overrides": "overrides",
    });

    tokio::task::spawn_blocking(move || -> Result<()> {
        use std::io::Write;
        for extra in ["config", "defaultconfigs", "kubejs", "scripts"] {
            for f in instances::list_files(&game.join(extra))? {
                overrides.push(format!("{extra}/{f}"));
            }
        }
        if game.join("options.txt").exists() {
            overrides.push("options.txt".into());
        }
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&out)?);
        let opts = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("manifest.json", opts)?;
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

#[cfg(test)]
mod export_tests {
    use super::*;

    #[test]
    fn murmur() {
        // reference values from the C implementation
        assert_eq!(murmur2(b"", 0), 0);
        assert_eq!(murmur2(b"", 1), 0x5bd1_5e36);
        assert_eq!(fingerprint(b" \t\r\n"), murmur2(b"", 1));
        assert_eq!(fingerprint(b"a b"), murmur2(b"ab", 1));
    }

    /// Fingerprints a real file and compares with CurseForge; run by hand with --ignored.
    #[tokio::test]
    #[ignore]
    async fn live_fingerprint() {
        let key: Vec<u8> = EMBEDDED_KEY.iter().enumerate().map(|(i, b)| b ^ mask(i)).collect();
        let key = String::from_utf8(key).unwrap();
        let http = reqwest::Client::new();
        // Mouse Tweaks: a few small files
        let r: Value = http.get(format!("{API}/mods/60089/files?pageSize=3")).header("x-api-key", &key).send().await.unwrap().json().await.unwrap();
        for f in r["data"].as_array().unwrap() {
            let Some(url) = f["downloadUrl"].as_str() else { continue };
            let bytes = http.get(url).send().await.unwrap().bytes().await.unwrap();
            println!("{} {} {}", f["fileName"], f["fileFingerprint"], fingerprint(&bytes));
            assert_eq!(f["fileFingerprint"].as_u64().unwrap() as u32, fingerprint(&bytes));
        }
    }

    /// The newest file the update check picks from latestFilesIndexes really is
    /// for that version and loader; run by hand with --ignored.
    #[tokio::test]
    #[ignore]
    async fn live_update_pick() {
        let key: Vec<u8> = EMBEDDED_KEY.iter().enumerate().map(|(i, b)| b ^ mask(i)).collect();
        let key = String::from_utf8(key).unwrap();
        let http = reqwest::Client::new();
        // Mouse Tweaks
        let r: Value = http.post(format!("{API}/mods")).header("x-api-key", &key).json(&json!({ "modIds": [60089], "filterPcOnly": false })).send().await.unwrap().json().await.unwrap();
        let idx = r["data"][0]["latestFilesIndexes"].as_array().unwrap();
        for (mc, loader) in [("1.20.1", "forge"), ("1.20.1", "fabric"), ("1.21.1", "neoforge")] {
            let fid = crate::cfupdate::best_file(idx, mc, loader, true).unwrap();
            let f: Value = http.post(format!("{API}/mods/files")).header("x-api-key", &key).json(&json!({ "fileIds": [fid] })).send().await.unwrap().json().await.unwrap();
            let f = &f["data"][0];
            let vs: Vec<String> = f["gameVersions"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_lowercase()).collect();
            println!("{mc} {loader} -> {fid} {} {:?}", f["displayName"], vs);
            assert!(vs.contains(&mc.to_string()) && vs.contains(&loader.to_string()));
        }
    }

    #[test]
    fn loader_names() {
        assert_eq!(manifest_loader("forge", "47.2.0").as_deref(), Some("forge-47.2.0"));
        assert_eq!(manifest_loader("vanilla", "x"), None);
        // what the importer reads back
        assert_eq!(pack_loader("neoforge-21.1.77", "1.21.1"), Some(("neoforge".into(), "21.1.77".into())));
    }
}

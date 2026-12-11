use crate::state::AppState;
use crate::util::{now_ms, read_json, slug, write_json};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub mc_version: String,
    /// vanilla, fabric, quilt, forge, neoforge
    pub loader: String,
    pub loader_version: Option<String>,
    /// Installed launch profile, filled in after the first install.
    pub version_id: Option<String>,
    pub created: i64,
    pub last_played: Option<i64>,
    pub play_time: u64,
    pub memory_mb: Option<u32>,
    pub java_path: Option<String>,
    pub jvm_args: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub group: Option<String>,
    pub icon_url: Option<String>,
    pub modpack: Option<ModpackRef>,
    /// A picture of the user's own for the rail: a file in the instance folder.
    pub icon: Option<String>,
    /// Start the game fullscreen; None follows the global setting.
    pub fullscreen: Option<bool>,
    /// Run before the game starts; the launch waits for it, and stops if it fails.
    pub pre_launch: Option<String>,
    /// Put in front of the Java command, as in `prime-run` or a profiler.
    pub wrapper: Option<String>,
    /// Run after the game has closed.
    pub post_exit: Option<String>,
    /// Environment for the game and the commands above: one KEY=VALUE a line.
    pub env: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ModpackRef {
    /// "modrinth" (or empty, from before CurseForge packs) or "curseforge"
    pub source: String,
    /// Modrinth project id, or the CurseForge project id as text
    pub project_id: String,
    /// Modrinth version id, or the CurseForge file id as text
    pub version_id: String,
    pub title: String,
    /// the files the pack put in, as paths under the game folder, so an update
    /// knows which ones it may take out (empty for packs installed before 3.0)
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

fn file(st: &AppState, id: &str) -> PathBuf {
    st.paths.instance_dir(id).join("instance.json")
}

pub async fn list(st: &AppState) -> Result<Vec<Instance>> {
    let dir = st.paths.instances();
    let mut out = Vec::new();
    let Ok(mut rd) = tokio::fs::read_dir(&dir).await else { return Ok(out) };
    while let Some(e) = rd.next_entry().await? {
        let p = e.path().join("instance.json");
        if let Ok(i) = read_json::<Instance>(&p).await {
            out.push(i);
        }
    }
    // in the order the user dragged them into; the rest, new ones among them,
    // below in the order they were made. Playing one does not move it.
    let order: Vec<String> = read_json(&order_path(st)).await.unwrap_or_default();
    let pos = |id: &str| order.iter().position(|o| o == id);
    out.sort_by_key(|i| (pos(&i.id).is_none(), pos(&i.id).unwrap_or(0), i.created));
    Ok(out)
}

/// The order the user dragged the instances into on the rail, by id.
fn order_path(st: &AppState) -> PathBuf {
    st.paths.root.join("instance-order.json")
}

/// Saves the rail's order. Ids of deleted instances in it are harmless: the
/// list only places the instances that exist.
pub async fn reorder(st: &AppState, ids: &[String]) -> Result<()> {
    write_json(&order_path(st), &ids).await
}

pub async fn get(st: &AppState, id: &str) -> Result<Instance> {
    read_json(&file(st, id)).await.with_context(|| format!("instance {id}"))
}

pub async fn save(st: &AppState, inst: &Instance) -> Result<()> {
    write_json(&file(st, &inst.id), inst).await
}

/// Content of a modpack instance was updated to files under new names
/// (index keys, old → new): the pack's list follows, so a pack update still
/// takes them out instead of putting its own copy next to them.
pub async fn rename_pack_files(st: &AppState, id: &str, renamed: &[(String, String)]) -> Result<()> {
    let mut inst = get(st, id).await?;
    let Some(mp) = inst.modpack.as_mut() else { return Ok(()) };
    let mut changed = false;
    for (from, to) in renamed.iter().filter(|(a, b)| a != b) {
        for f in mp.files.iter_mut().filter(|f| *f == from) {
            *f = to.clone();
            changed = true;
        }
    }
    if changed {
        save(st, &inst).await?;
    }
    Ok(())
}

pub async fn create(
    st: &AppState,
    name: &str,
    mc_version: &str,
    loader: &str,
    loader_version: Option<String>,
) -> Result<Instance> {
    let name = name.trim();
    if name.is_empty() {
        bail!("name is empty");
    }
    let id = unique_id(st, name);
    let inst = Instance {
        id: id.clone(),
        name: name.to_string(),
        mc_version: mc_version.to_string(),
        loader: loader.to_string(),
        loader_version: if loader == "vanilla" { None } else { loader_version },
        created: now_ms(),
        ..Default::default()
    };
    tokio::fs::create_dir_all(st.paths.game_dir(&id)).await?;
    save(st, &inst).await?;
    Ok(inst)
}

fn unique_id(st: &AppState, name: &str) -> String {
    let base = slug(name);
    let mut id = base.clone();
    let mut n = 2;
    while st.paths.instance_dir(&id).exists() {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Copies an instance folder, worlds and all, under a new name.
pub async fn duplicate(st: &AppState, id: &str, name: &str, progress: impl Fn(u64, u64)) -> Result<Instance> {
    let src = get(st, id).await?;
    let new_id = unique_id(st, name);
    let from = st.paths.instance_dir(id);
    let to = st.paths.instance_dir(&new_id);
    let files = tokio::task::spawn_blocking({
        let from = from.clone();
        move || list_files(&from)
    })
    .await??;
    let total = files.len() as u64;
    for (i, rel) in files.iter().enumerate() {
        // logs, crash reports and world backups stay with the original
        if rel.starts_with("minecraft/logs") || rel.starts_with("minecraft/crash-reports") || rel.starts_with("backups/") {
            continue;
        }
        let dest = to.join(rel);
        if let Some(p) = dest.parent() {
            tokio::fs::create_dir_all(p).await?;
        }
        tokio::fs::copy(from.join(rel), &dest).await?;
        progress(i as u64 + 1, total);
    }
    // the picture was copied along: point at the copy, not the original's
    let icon = src.icon.as_deref().map(|p| {
        std::path::Path::new(p).strip_prefix(&from).map(|rel| to.join(rel).display().to_string()).unwrap_or_else(|_| p.to_string())
    });
    let inst = Instance {
        id: new_id,
        name: name.trim().to_string(),
        created: now_ms(),
        last_played: None,
        play_time: 0,
        icon,
        ..src
    };
    tokio::fs::create_dir_all(st.paths.game_dir(&inst.id)).await?;
    save(st, &inst).await?;
    Ok(inst)
}

/// Every file under `root`, relative, with forward slashes.
pub fn list_files(root: &std::path::Path) -> Result<Vec<String>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(root) {
                out.push(rel.to_string_lossy().replace(&std::path::MAIN_SEPARATOR.to_string(), "/"));
            }
        }
    }
    Ok(out)
}

/// Switches Minecraft version or loader. The launch profile is rebuilt on next install.
pub async fn change_version(st: &AppState, id: &str, mc: &str, loader: &str, loader_version: Option<String>) -> Result<Instance> {
    let mut inst = get(st, id).await?;
    inst.mc_version = mc.to_string();
    inst.loader = loader.to_string();
    inst.loader_version = if loader == "vanilla" { None } else { loader_version };
    inst.version_id = None;
    save(st, &inst).await?;
    Ok(inst)
}

// ---- worlds ----

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct World {
    pub folder: String,
    pub name: String,
    pub last_played: i64,
    pub icon: Option<String>,
}

/// Reads LevelName from level.dat without a full NBT parser: it is a
/// TAG_String named "LevelName" inside the gzip.
fn level_name(path: &std::path::Path) -> Option<String> {
    use std::io::Read;
    let mut raw = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(path).ok()?).read_to_end(&mut raw).ok()?;
    let key = b"\x08\x00\x09LevelName";
    let at = raw.windows(key.len()).position(|w| w == key)? + key.len();
    let len = u16::from_be_bytes([*raw.get(at)?, *raw.get(at + 1)?]) as usize;
    String::from_utf8(raw.get(at + 2..at + 2 + len)?.to_vec()).ok()
}

pub async fn list_worlds(st: &AppState, id: &str) -> Result<Vec<World>> {
    let saves = st.paths.game_dir(id).join("saves");
    tokio::task::spawn_blocking(move || {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&saves) else { return Ok(out) };
        for e in rd.flatten() {
            let dir = e.path();
            let dat = dir.join("level.dat");
            if !dat.exists() {
                continue;
            }
            let folder = e.file_name().to_string_lossy().to_string();
            let last_played = std::fs::metadata(&dat)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            let icon = dir.join("icon.png");
            out.push(World {
                name: level_name(&dat).unwrap_or_else(|| folder.clone()),
                folder,
                last_played,
                icon: icon.exists().then(|| icon.display().to_string()),
            });
        }
        out.sort_by(|a, b| b.last_played.cmp(&a.last_played));
        Ok(out)
    })
    .await?
}

pub async fn delete_world(st: &AppState, id: &str, folder: &str) -> Result<()> {
    safe_name(folder)?;
    let dir = st.paths.game_dir(id).join("saves").join(folder);
    if dir.join("level.dat").exists() {
        tokio::fs::remove_dir_all(dir).await?;
    }
    Ok(())
}

/// Copies dropped files into the right folder. Returns the folder kind per file.
pub async fn add_files(st: &AppState, id: &str, paths: Vec<String>) -> Result<Vec<String>> {
    let game = st.paths.game_dir(id);
    let mut kinds = Vec::new();
    for p in paths {
        let src = PathBuf::from(&p);
        let Some(name) = src.file_name().map(|n| n.to_string_lossy().to_string()) else { continue };
        let lower = name.to_lowercase();
        let dir = if lower.ends_with(".jar") {
            "mods"
        } else if lower.ends_with(".zip") {
            // Shader packs carry a shaders/ folder. Zips made on Windows may use
            // backslashes or wrap everything in one extra folder.
            let is_shader = std::fs::File::open(&src)
                .ok()
                .and_then(|f| zip::ZipArchive::new(f).ok())
                .map(|z| {
                    z.file_names().any(|n| {
                        let n = n.replace('\\', "/");
                        let mut parts = n.split('/');
                        let (a, b) = (parts.next().unwrap_or(""), parts.next());
                        a == "shaders" || (b == Some("shaders") && parts.next().is_some())
                    })
                })
                .unwrap_or(false);
            if is_shader { "shaderpacks" } else { "resourcepacks" }
        } else {
            continue;
        };
        let dest = game.join(dir);
        tokio::fs::create_dir_all(&dest).await?;
        tokio::fs::copy(&src, dest.join(&name)).await?;
        kinds.push(dir.to_string());
    }
    Ok(kinds)
}

pub async fn delete(st: &AppState, id: &str) -> Result<()> {
    if !crate::util::plain_name(id) {
        bail!("invalid instance id");
    }
    let dir = st.paths.instance_dir(id);
    if dir.starts_with(st.paths.instances()) && dir != st.paths.instances() {
        tokio::fs::remove_dir_all(dir).await?;
    }
    Ok(())
}

// ---- content (mods, resource packs, shaders) ----

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ContentMeta {
    pub project_id: String,
    pub version_id: String,
    pub title: String,
    pub version_number: String,
    pub icon_url: Option<String>,
    /// sha1 of the file on disk, used for update checks and export
    pub sha1: String,
    /// where Modrinth serves this exact file, used for .mrpack export
    pub url: Option<String>,
    /// the CurseForge project, for content installed from CurseForge
    pub cf_id: Option<u64>,
    /// the CurseForge file this is, when CurseForge knows it (updates compare it)
    pub cf_file: Option<u64>,
    /// the file's CurseForge fingerprint, once it was looked up there
    pub cf_print: Option<u32>,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ContentItem {
    pub file: String,
    pub enabled: bool,
    pub size: u64,
    pub meta: Option<ContentMeta>,
}

pub fn content_dir(kind: &str) -> Result<&'static str> {
    Ok(match kind {
        "mod" | "mods" => "mods",
        "resourcepack" | "resourcepacks" => "resourcepacks",
        "shader" | "shaderpacks" => "shaderpacks",
        "datapack" => "datapacks",
        _ => bail!("unknown content kind {kind}"),
    })
}

fn index_path(st: &AppState, id: &str) -> PathBuf {
    st.paths.instance_dir(id).join("content.json")
}

pub async fn load_index(st: &AppState, id: &str) -> HashMap<String, ContentMeta> {
    read_json(&index_path(st, id)).await.unwrap_or_default()
}

pub async fn save_index(st: &AppState, id: &str, idx: &HashMap<String, ContentMeta>) -> Result<()> {
    write_json(&index_path(st, id), idx).await
}

/// Index keys are `dir/file` with the `.disabled` suffix removed.
pub fn index_key(dir: &str, file: &str) -> String {
    format!("{dir}/{}", file.trim_end_matches(".disabled"))
}

pub async fn list_content(st: &AppState, id: &str, kind: &str) -> Result<Vec<ContentItem>> {
    let dir_name = content_dir(kind)?;
    let dir = st.paths.game_dir(id).join(dir_name);
    let index = load_index(st, id).await;
    let mut out = Vec::new();
    let Ok(mut rd) = tokio::fs::read_dir(&dir).await else { return Ok(out) };
    while let Some(e) = rd.next_entry().await? {
        let meta = e.metadata().await?;
        let file = e.file_name().to_string_lossy().to_string();
        if file.starts_with('.') || file.ends_with(".part") {
            continue;
        }
        if dir_name == "mods" && !(file.ends_with(".jar") || file.ends_with(".jar.disabled")) {
            continue;
        }
        out.push(ContentItem {
            enabled: !file.ends_with(".disabled"),
            size: meta.len(),
            meta: index.get(&index_key(dir_name, &file)).cloned(),
            file,
        });
    }
    out.sort_by_key(|c| {
        c.meta
            .as_ref()
            .filter(|m| !m.title.is_empty())
            .map(|m| m.title.to_lowercase())
            .unwrap_or_else(|| c.file.to_lowercase())
    });
    Ok(out)
}

fn safe_name(file: &str) -> Result<()> {
    if !crate::util::plain_name(file) {
        bail!("invalid file name");
    }
    Ok(())
}

pub async fn toggle_content(st: &AppState, id: &str, kind: &str, file: &str, enabled: bool) -> Result<()> {
    safe_name(file)?;
    let dir = st.paths.game_dir(id).join(content_dir(kind)?);
    let base = file.trim_end_matches(".disabled");
    let (from, to) = if enabled {
        (format!("{base}.disabled"), base.to_string())
    } else {
        (base.to_string(), format!("{base}.disabled"))
    };
    if dir.join(&from).exists() {
        tokio::fs::rename(dir.join(from), dir.join(to)).await?;
    }
    Ok(())
}

pub async fn delete_content(st: &AppState, id: &str, kind: &str, file: &str) -> Result<()> {
    safe_name(file)?;
    let dir_name = content_dir(kind)?;
    let path = st.paths.game_dir(id).join(dir_name).join(file);
    if path.is_dir() {
        tokio::fs::remove_dir_all(&path).await?;
    } else {
        tokio::fs::remove_file(&path).await?;
    }
    let mut idx = load_index(st, id).await;
    if idx.remove(&index_key(dir_name, file)).is_some() {
        save_index(st, id, &idx).await?;
    }
    Ok(())
}

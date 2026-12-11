mod auth;
mod backups;
mod crash;
mod discord;
mod importers;
mod ping;
mod discover;
mod packupdate;
mod cfupdate;
mod jarmeta;
mod servers;
mod curseforge;
mod describe;
mod instances;
mod java;
mod launch;
mod loaders;
mod logwin;
mod manual;
mod modrinth;
mod mojang;
mod net;
mod page;
mod perf;
mod paths;
mod skins;
mod state;
mod task;
mod util;

use instances::Instance;
use serde::Serialize;
use state::{AppState, Settings};
use std::collections::HashMap;
use tauri::{AppHandle, Manager, State};
use task::Task;
use util::err;

type R<T> = Result<T, String>;

// ---- settings ----

#[tauri::command]
async fn get_settings(st: State<'_, AppState>) -> R<Settings> {
    Ok(st.settings.read().await.clone())
}

#[tauri::command]
async fn set_settings(st: State<'_, AppState>, settings: Settings) -> R<()> {
    util::write_json(&st.paths.settings_file(), &settings).await.map_err(err)?;
    if !settings.discord {
        discord::off();
    }
    *st.settings.write().await = settings;
    Ok(())
}

/// Copies a picked image into the data folder, where the webview may load it.
#[tauri::command]
async fn set_background_image(st: State<'_, AppState>, path: String) -> R<String> {
    let src = std::path::PathBuf::from(&path);
    let ext = src
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .filter(|e| ["png", "jpg", "jpeg", "webp", "gif", "bmp"].contains(&e.as_str()))
        .ok_or_else(|| "UNSUPPORTED_IMAGE".to_string())?;
    let dir = st.paths.root.join("backgrounds");
    tokio::fs::create_dir_all(&dir).await.map_err(err)?;
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(e)) = rd.next_entry().await {
            let _ = tokio::fs::remove_file(e.path()).await;
        }
    }
    let dest = dir.join(format!("custom-{}.{ext}", util::now_ms()));
    tokio::fs::copy(&src, &dest).await.map_err(err)?;
    Ok(dest.display().to_string())
}

const PANORAMA: &str = "minecraft/textures/gui/title/background/panorama_";

/// The six title-screen panorama faces of a version, as the asset files the
/// game downloaded. Empty when that version or its assets are not downloaded.
fn version_panorama(paths: &paths::Paths, mc: &str) -> anyhow::Result<Vec<String>> {
    if !util::plain_name(mc) {
        return Ok(vec![]);
    }
    let Ok(text) = std::fs::read_to_string(paths.version_json(mc)) else { return Ok(vec![]) };
    let version: serde_json::Value = serde_json::from_str(&text)?;
    let Some(index_id) = version["assetIndex"]["id"].as_str() else { return Ok(vec![]) };
    let Ok(text) = std::fs::read_to_string(paths.assets().join("indexes").join(format!("{index_id}.json"))) else {
        return Ok(vec![]);
    };
    let index: serde_json::Value = serde_json::from_str(&text)?;
    let mut faces = Vec::new();
    for i in 0..6 {
        let Some(hash) = index["objects"][format!("{PANORAMA}{i}.png")]["hash"].as_str() else { return Ok(vec![]) };
        if hash.len() < 2 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Ok(vec![]);
        }
        let path = paths.assets().join("objects").join(&hash[..2]).join(hash);
        if !path.exists() {
            return Ok(vec![]);
        }
        faces.push(path.display().to_string());
    }
    Ok(faces)
}

/// Title-screen panorama of a Minecraft version; without one, of the newest
/// version that is downloaded.
#[tauri::command]
async fn panorama(st: State<'_, AppState>, mc_version: Option<String>) -> R<Vec<String>> {
    let paths = st.paths.clone();
    tokio::task::spawn_blocking(move || -> anyhow::Result<Vec<String>> {
        if let Some(mc) = mc_version {
            return version_panorama(&paths, &mc);
        }
        let mut versions: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(paths.versions())
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let id = e.file_name().to_string_lossy().to_string();
                        let json = paths.version_json(&id);
                        Some((json.metadata().ok()?.modified().ok()?, id))
                    })
                    .collect()
            })
            .unwrap_or_default();
        versions.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, id) in versions {
            let faces = version_panorama(&paths, &id).unwrap_or_default();
            if !faces.is_empty() {
                return Ok(faces);
            }
        }
        Ok(vec![])
    })
    .await
    .map_err(err)?
    .map_err(err)
}

/// The default skin Minecraft gives a player without one: the same choice the
/// game makes from the UUID (`DefaultPlayerSkin`), read from a client jar.
#[tauri::command]
async fn default_skin(st: State<'_, AppState>, uuid: String) -> R<Option<String>> {
    Ok(default_skin_file(&st, &uuid).await.map_err(err)?.map(|(path, _)| path))
}

#[derive(Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct CapeView {
    id: String,
    alias: String,
    file: String,
}

#[derive(Serialize, serde::Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Look {
    skin: Option<String>,
    slim: bool,
    cape: Option<String>,
    /// the cape shown in game, of a Microsoft account
    cape_id: Option<String>,
    /// every cape a Microsoft account owns
    capes: Vec<CapeView>,
    /// served from the last known look: a fresh one may differ
    #[serde(default)]
    cached: bool,
    /// skins the account wore before, newest first
    #[serde(default)]
    recent: Vec<skins::RecentSkin>,
}

fn existing(p: Option<String>) -> Option<String> {
    p.filter(|p| std::path::Path::new(p).is_file())
}

fn look_cache(st: &AppState, uuid: &str) -> std::path::PathBuf {
    st.paths.cache().join("looks").join(format!("{}.json", uuid.replace('-', "")))
}

/// Skin and cape files for the 3D view and the wardrobe: the profile's own
/// textures for a Microsoft account, the launcher's files for an offline one,
/// the game's default skin otherwise. Unless `fresh`, the last known look
/// comes back at once (marked `cached`), without asking Minecraft's servers.
/// Counts saved looks. A profile read that began before a save holds an older
/// look, and must not write it over the saved one.
static LOOK_EPOCH: tokio::sync::Mutex<u64> = tokio::sync::Mutex::const_new(0);

/// Writes the look cache, unless a save came after `epoch`.
async fn store_look(st: &AppState, uuid: &str, look: &Look, epoch: u64) {
    let current = LOOK_EPOCH.lock().await;
    if *current == epoch {
        let _ = util::write_json(&look_cache(st, uuid), look).await;
    }
}

#[tauri::command]
async fn account_look(st: State<'_, AppState>, uuid: String, fresh: Option<bool>) -> R<Look> {
    let fresh = fresh.unwrap_or(false);
    if !fresh {
        if let Ok(mut look) = util::read_json::<Look>(&look_cache(&st, &uuid)).await {
            let files = look.skin.iter().chain(look.cape.iter()).chain(look.capes.iter().map(|c| &c.file));
            if files.into_iter().all(|f| std::path::Path::new(f).is_file()) {
                look.cached = true;
                return Ok(look);
            }
        }
    }
    let epoch = *LOOK_EPOCH.lock().await;
    let (look, sure) = read_look(&st, &uuid, None).await?;
    if sure {
        store_look(&st, &uuid, &look, epoch).await;
        return Ok(look);
    }
    // a fresh look was asked for: never pass the old one off as it
    if fresh {
        return Err("LOOK_UNAVAILABLE".into());
    }
    // the profile could not be read: the last known look beats the default skin
    if let Ok(mut last) = util::read_json::<Look>(&look_cache(&st, &uuid)).await {
        last.cached = true;
        return Ok(last);
    }
    Ok(look)
}

/// The account's look, and whether it is the real one: false when a Microsoft
/// profile or one of its textures could not be read. `known` is a profile
/// Minecraft's servers just sent back, so it need not be asked for again.
async fn read_look(st: &AppState, uuid: &str, known: Option<auth::Textures>) -> R<(Look, bool)> {
    let acc = auth::find(st, uuid).await.map_err(err)?;
    let mut look = Look { skin: None, slim: false, cape: None, cape_id: None, capes: vec![], cached: false, recent: vec![] };
    let mut sure = true;
    if acc.kind == "msa" {
        let profile = match known {
            Some(t) => Ok(Some(t)),
            None => auth::profile_textures(st, uuid).await,
        };
        sure = matches!(profile, Ok(Some(_)));
        if let Ok(Some(tex)) = profile {
            // skin and every cape download side by side; each only once, ever
            let skin = async {
                match &tex.skin {
                    Some((url, slim)) => cache_texture(st, url).await.ok().map(|f| (f, *slim)),
                    None => None,
                }
            };
            let capes = futures::future::join_all(tex.capes.iter().map(|c| cache_texture(st, &c.url)));
            let (skin, cape_files) = futures::join!(skin, capes);
            // a texture that did not download leaves the look incomplete
            if (tex.skin.is_some() && skin.is_none()) || cape_files.iter().any(|f| f.is_err()) {
                sure = false;
            }
            for (c, file) in tex.capes.into_iter().zip(cape_files) {
                let Ok(file) = file else { continue };
                if c.active {
                    look.cape = Some(file.clone());
                    look.cape_id = Some(c.id.clone());
                }
                look.capes.push(CapeView { id: c.id, alias: c.alias, file });
            }
            if let Some((file, slim)) = skin {
                look.skin = Some(file);
                look.slim = slim;
            }
        }
    } else {
        look.cape = existing(acc.local_cape);
        if let Some(file) = existing(acc.local_skin) {
            look.skin = Some(file);
            look.slim = acc.local_slim;
        }
    }
    // the account's own skin goes to the front of its recent skins
    let mut wearing = None;
    if let (Some(file), true) = (&look.skin, sure) {
        wearing = skins::wear(st, uuid, file, look.slim).await.ok();
    }
    look.recent = skins::recent(st, uuid, wearing.as_deref()).await;
    if look.skin.is_none() {
        if let Some((file, slim)) = default_skin_file(st, uuid).await.map_err(err)? {
            look.skin = Some(file);
            look.slim = slim;
        }
    }
    Ok((look, sure))
}

/// Width and height of a PNG file, from its header.
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    if bytes.len() < 24 || &bytes[..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let w = u32::from_be_bytes(bytes[16..20].try_into().ok()?);
    let h = u32::from_be_bytes(bytes[20..24].try_into().ok()?);
    Some((w, h))
}

async fn read_skin(path: &str) -> R<Vec<u8>> {
    let bytes = tokio::fs::read(path).await.map_err(err)?;
    match png_size(&bytes) {
        Some((64, 64)) | Some((64, 32)) => Ok(bytes),
        _ => Err("SKIN_INVALID".into()),
    }
}

async fn read_cape(path: &str) -> R<Vec<u8>> {
    let bytes = tokio::fs::read(path).await.map_err(err)?;
    match png_size(&bytes) {
        Some((w, h)) if w >= 64 && w == h * 2 => Ok(bytes),
        _ => Err("CAPE_INVALID".into()),
    }
}

/// Checks a picked skin or cape PNG and copies it where the 3D view may load
/// it, so the new look shows before it is saved.
#[derive(Serialize)]
struct Picked {
    file: String,
    /// for a skin: whether it is drawn for the slim arms
    slim: Option<bool>,
}

#[tauri::command]
async fn pick_texture(st: State<'_, AppState>, path: String, kind: String) -> R<Picked> {
    let bytes = if kind == "cape" { read_cape(&path).await? } else { read_skin(&path).await? };
    let slim = if kind == "cape" { None } else { skins::is_slim(&bytes) };
    let dir = st.paths.cache().join("skins");
    tokio::fs::create_dir_all(&dir).await.map_err(err)?;
    // only the latest pick of each kind is kept
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        let prefix = format!("pick_{kind}_");
        while let Ok(Some(e)) = rd.next_entry().await {
            if e.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = tokio::fs::remove_file(e.path()).await;
            }
        }
    }
    let out = dir.join(format!("pick_{kind}_{}.png", util::now_ms()));
    tokio::fs::write(&out, bytes).await.map_err(err)?;
    Ok(Picked { file: out.display().to_string(), slim })
}

/// Saves a new look. A Microsoft account's skin and cape change on its
/// Minecraft profile, so the game shows them; an offline account keeps the
/// files in the launcher. `skin` is a PNG to wear (None keeps the current one);
/// with `set_cape`, `cape` is the cape to show: a cape id for a Microsoft
/// account, a PNG for an offline one, None for no cape.
#[tauri::command]
async fn save_look(
    st: State<'_, AppState>,
    uuid: String,
    skin: Option<String>,
    slim: bool,
    set_cape: bool,
    cape: Option<String>,
) -> R<SavedLook> {
    // reads that began before this save hold the old look: they may no longer cache it
    let mut epoch = LOOK_EPOCH.lock().await;
    *epoch += 1;
    let acc = auth::find(&st, &uuid).await.map_err(err)?;
    // Minecraft's servers answer each change with the whole profile
    let mut profile = None;
    if acc.kind == "msa" {
        if let Some(path) = &skin {
            profile = Some(auth::upload_skin(&st, &uuid, read_skin(path).await?, slim).await.map_err(err)?);
        }
        if set_cape {
            profile = Some(auth::set_cape(&st, &uuid, cape.as_deref()).await.map_err(err)?);
        }
    } else {
        let dir = skins::account_dir(&st, &uuid);
        tokio::fs::create_dir_all(&dir).await.map_err(err)?;
        let stamp = util::now_ms();
        let mut new_skin = None;
        if let Some(path) = &skin {
            let bytes = read_skin(path).await?;
            let out = dir.join(format!("skin-{stamp}.png"));
            tokio::fs::write(&out, bytes).await.map_err(err)?;
            new_skin = Some((out.display().to_string(), slim));
        }
        let mut new_cape = None;
        if set_cape {
            new_cape = Some(match &cape {
                Some(path) => {
                    let bytes = read_cape(path).await?;
                    let out = dir.join(format!("cape-{stamp}.png"));
                    tokio::fs::write(&out, bytes).await.map_err(err)?;
                    Some(out.display().to_string())
                }
                None => None,
            });
        }
        auth::set_local_look(&st, &uuid, new_skin, new_cape).await.map_err(err)?;
        // remove the skin and cape files the account no longer wears (recent skins are copies)
        let acc = auth::find(&st, &uuid).await.map_err(err)?;
        let keep = [acc.local_skin, acc.local_cape];
        if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
            while let Ok(Some(e)) = rd.next_entry().await {
                let p = e.path().display().to_string();
                let name = e.file_name().to_string_lossy().to_string();
                let worn = name.starts_with("skin-") || name.starts_with("cape-");
                if worn && !keep.iter().any(|k| k.as_deref() == Some(p.as_str())) {
                    let _ = tokio::fs::remove_file(e.path()).await;
                }
            }
        }
    }
    // the look as saved, from the profile the servers sent back
    let known = profile.filter(|p| p["skins"].is_array()).map(|p| auth::textures_of(&p));
    let (look, sure) = read_look(&st, &uuid, known).await?;
    let cache = look_cache(&st, &uuid);
    if sure {
        let _ = util::write_json(&cache, &look).await;
    } else {
        // the cached look is from before the save: better none than that one
        let _ = tokio::fs::remove_file(&cache).await;
    }
    drop(epoch);
    Ok(SavedLook { accounts: auth::views(&auth::load(&st).await), look: sure.then_some(look) })
}

#[derive(Serialize)]
struct SavedLook {
    accounts: Vec<auth::AccountView>,
    /// the saved look, when it could be read back in full
    look: Option<Look>,
}

/// Downloads a textures.minecraft.net texture once; the URL ends in its hash.
async fn cache_texture(st: &AppState, url: &str) -> anyhow::Result<String> {
    let name: String = url.rsplit('/').next().unwrap_or("").chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    anyhow::ensure!(!name.is_empty(), "bad texture url");
    let out = st.paths.cache().join("skins").join(format!("tex_{name}.png"));
    if !out.exists() {
        let bytes = st.http.get(url).send().await?.error_for_status()?.bytes().await?;
        tokio::fs::create_dir_all(out.parent().unwrap()).await?;
        // two accounts with the same cape may download it at once: both write the
        // same bytes, so losing the race is fine as long as the file is whole
        if let Err(e) = util::write_atomic(&out, &bytes).await {
            anyhow::ensure!(out.exists(), e);
        }
    }
    Ok(out.display().to_string())
}

/// The game's default skin for this UUID, extracted from a client jar: (path, slim).
async fn default_skin_file(st: &AppState, uuid: &str) -> anyhow::Result<Option<(String, bool)>> {
    const NAMES: [&str; 9] = ["alex", "ari", "efe", "kai", "makena", "noor", "steve", "sunny", "zuri"];
    let hex: String = uuid.chars().filter(|c| *c != '-').collect();
    let Ok(v) = u128::from_str_radix(&hex, 16) else { return Ok(None) };
    let (most, least) = ((v >> 64) as u64 as i64, v as u64 as i64);
    // java.util.UUID.hashCode
    let hilo = most ^ least;
    let hash = ((hilo >> 32) as i32) ^ (hilo as i32);
    let idx = hash.rem_euclid(18) as usize;
    let (model, name) = (if idx < 9 { "slim" } else { "wide" }, NAMES[idx % 9]);

    let paths = st.paths.clone();
    let slim = model == "slim";
    tokio::task::spawn_blocking(move || -> anyhow::Result<Option<(String, bool)>> {
        let out = paths.cache().join("skins").join(format!("{model}_{name}.png"));
        if out.exists() {
            return Ok(Some((out.display().to_string(), slim)));
        }
        let entry = format!("assets/minecraft/textures/entity/player/{model}/{name}.png");
        let mut jars: Vec<(std::time::SystemTime, std::path::PathBuf)> = std::fs::read_dir(paths.versions())
            .map(|rd| {
                rd.flatten()
                    .filter_map(|e| {
                        let jar = paths.version_jar(&e.file_name().to_string_lossy());
                        Some((jar.metadata().ok()?.modified().ok()?, jar))
                    })
                    .collect()
            })
            .unwrap_or_default();
        jars.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, jar) in jars {
            let Ok(file) = std::fs::File::open(&jar) else { continue };
            let Ok(mut zip) = zip::ZipArchive::new(file) else { continue };
            let Ok(mut src) = zip.by_name(&entry) else { continue };
            std::fs::create_dir_all(out.parent().unwrap())?;
            let tmp = out.with_extension("part");
            std::io::copy(&mut src, &mut std::fs::File::create(&tmp)?)?;
            std::fs::rename(&tmp, &out)?;
            return Ok(Some((out.display().to_string(), slim)));
        }
        Ok(None)
    })
    .await?
}

#[tauri::command]
fn data_dir(st: State<'_, AppState>) -> String {
    st.paths.root.display().to_string()
}

// ---- versions ----

#[derive(Serialize)]
struct McVersion {
    id: String,
    kind: String,
    released: String,
}

#[tauri::command]
async fn mc_versions(st: State<'_, AppState>) -> R<Vec<McVersion>> {
    let m = mojang::manifest(&st).await.map_err(err)?;
    Ok(m.versions
        .into_iter()
        .map(|v| McVersion { id: v.id, kind: v.kind, released: v.release_time })
        .collect())
}

#[tauri::command]
async fn loader_versions(st: State<'_, AppState>, loader: String, mc: String) -> R<Vec<loaders::LoaderVersion>> {
    loaders::list(&st, &loader, &mc).await.map_err(err)
}

// ---- instances ----

#[tauri::command]
async fn list_instances(st: State<'_, AppState>) -> R<Vec<Instance>> {
    instances::list(&st).await.map_err(err)
}

#[tauri::command]
async fn reorder_instances(st: State<'_, AppState>, ids: Vec<String>) -> R<()> {
    instances::reorder(&st, &ids).await.map_err(err)
}

#[tauri::command]
async fn create_instance(
    app: AppHandle,
    st: State<'_, AppState>,
    name: String,
    mc_version: String,
    loader: String,
    loader_version: Option<String>,
) -> R<Instance> {
    let inst = instances::create(&st, &name, &mc_version, &loader, loader_version)
        .await
        .map_err(err)?;
    spawn_install(app, inst.id.clone());
    Ok(inst)
}

/// Downloads everything in the background so the first launch is instant.
fn spawn_install(app: AppHandle, id: String) {
    tauri::async_runtime::spawn(async move {
        let st = app.state::<AppState>();
        if !st.busy.lock().await.insert(id.clone()) {
            return;
        }
        let task = Task::new(&app, Some(&id), "install");
        let r = async {
            let mut inst = instances::get(&st, &id).await?;
            launch::prepare(&st, &mut inst, None, &task).await
        }
        .await;
        match r {
            Ok(_) => task.finish(),
            Err(e) => task.fail(&format!("{e:#}")),
        }
        st.busy.lock().await.remove(&id);
    });
}

#[tauri::command]
async fn update_instance(st: State<'_, AppState>, instance: Instance) -> R<()> {
    let mut current = instances::get(&st, &instance.id).await.map_err(err)?;
    current.name = instance.name;
    current.memory_mb = instance.memory_mb;
    current.java_path = instance.java_path;
    current.jvm_args = instance.jvm_args;
    current.width = instance.width;
    current.height = instance.height;
    current.group = instance.group.map(|g| g.trim().to_string()).filter(|g| !g.is_empty());
    current.fullscreen = instance.fullscreen;
    current.pre_launch = instance.pre_launch;
    current.wrapper = instance.wrapper;
    current.post_exit = instance.post_exit;
    current.env = instance.env;
    instances::save(&st, &current).await.map_err(err)
}

#[tauri::command]
async fn delete_instance(st: State<'_, AppState>, id: String) -> R<()> {
    if st.running.lock().await.contains_key(&id) {
        return Err("ALREADY_RUNNING".into());
    }
    instances::delete(&st, &id).await.map_err(err)
}

#[tauri::command]
fn instance_dir(st: State<'_, AppState>, id: String) -> String {
    st.paths.game_dir(&id).display().to_string()
}

/// One of the instance's own folders, made if the game has not made it yet,
/// so the file manager always has something to open. `sub` is empty for the
/// instance folder itself.
#[tauri::command]
async fn instance_folder(st: State<'_, AppState>, id: String, sub: String) -> R<String> {
    const FOLDERS: [&str; 7] = ["", "mods", "resourcepacks", "shaderpacks", "screenshots", "saves", "config"];
    if !FOLDERS.contains(&sub.as_str()) {
        return Err(format!("unknown folder {sub}"));
    }
    let root = st.paths.game_dir(&id);
    if !root.is_dir() {
        return Err("NO_INSTANCE".into());
    }
    let dir = if sub.is_empty() { root } else { root.join(&sub) };
    tokio::fs::create_dir_all(&dir).await.map_err(err)?;
    Ok(dir.display().to_string())
}

/// Newest screenshots first, used as the instance backdrop.
#[tauri::command]
async fn instance_screenshots(st: State<'_, AppState>, id: String) -> R<Vec<String>> {
    let dir = st.paths.game_dir(&id).join("screenshots");
    let mut shots = Vec::new();
    if let Ok(mut rd) = tokio::fs::read_dir(&dir).await {
        while let Ok(Some(e)) = rd.next_entry().await {
            let p = e.path();
            if p.extension().map(|x| x.eq_ignore_ascii_case("png")).unwrap_or(false) {
                if let Ok(m) = e.metadata().await.and_then(|m| m.modified()) {
                    shots.push((m, p));
                }
            }
        }
    }
    shots.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(shots.into_iter().take(60).map(|(_, p)| p.display().to_string()).collect())
}

/// A screenshot of this instance, checked to be one: the path comes from the interface.
fn screenshot_path(st: &AppState, id: &str, path: &str) -> Result<std::path::PathBuf, String> {
    let dir = st.paths.game_dir(id).join("screenshots");
    let p = std::path::PathBuf::from(path);
    let inside = p.parent().and_then(|d| d.canonicalize().ok()) == dir.canonicalize().ok();
    let png = p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png"));
    if !inside || !png || !p.is_file() {
        return Err("NOT_FOUND".into());
    }
    Ok(p)
}

#[tauri::command]
async fn delete_screenshot(st: State<'_, AppState>, id: String, path: String) -> R<()> {
    let p = screenshot_path(&st, &id, &path)?;
    tokio::fs::remove_file(p).await.map_err(|e| e.to_string())
}

/// Puts a screenshot on the clipboard as a picture, ready to paste into Discord.
#[tauri::command]
async fn copy_screenshot(st: State<'_, AppState>, id: String, path: String) -> R<()> {
    let p = screenshot_path(&st, &id, &path)?;
    tokio::task::spawn_blocking(move || -> anyhow::Result<()> {
        let mut dec = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(&p)?));
        dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = dec.read_info()?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf)?;
        buf.truncate(info.buffer_size());
        // gray pictures come out two bytes a pixel; the clipboard wants four
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::GrayscaleAlpha => buf.chunks(2).flat_map(|c| [c[0], c[0], c[0], c[1]]).collect(),
            other => anyhow::bail!("unexpected PNG layout {other:?}"),
        };
        arboard::Clipboard::new()?.set_image(arboard::ImageData {
            width: info.width as usize,
            height: info.height as usize,
            bytes: rgba.into(),
        })?;
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(err)
}

#[tauri::command]
async fn list_servers(st: State<'_, AppState>, id: String) -> R<Vec<servers::Server>> {
    let dir = st.paths.game_dir(&id);
    tokio::task::spawn_blocking(move || servers::list(&dir)).await.map_err(|e| e.to_string())?.map_err(err)
}

#[tauri::command]
async fn add_server(st: State<'_, AppState>, id: String, name: String, address: String) -> R<()> {
    if st.running.lock().await.contains_key(&id) {
        return Err("GAME_OPEN".into());
    }
    let dir = st.paths.game_dir(&id);
    tokio::task::spawn_blocking(move || servers::add(&dir, &name, &address)).await.map_err(|e| e.to_string())?.map_err(err)
}

#[tauri::command]
async fn remove_server(st: State<'_, AppState>, id: String, address: String) -> R<()> {
    if st.running.lock().await.contains_key(&id) {
        return Err("GAME_OPEN".into());
    }
    let dir = st.paths.game_dir(&id);
    tokio::task::spawn_blocking(move || servers::remove(&dir, &address)).await.map_err(|e| e.to_string())?.map_err(err)
}

#[tauri::command]
async fn list_content(st: State<'_, AppState>, id: String, kind: String) -> R<Vec<instances::ContentItem>> {
    // offline or rate limited: still list what is on disk
    let _ = modrinth::identify(&st, &id, &kind).await;
    instances::list_content(&st, &id, &kind).await.map_err(err)
}

#[tauri::command]
async fn toggle_content(st: State<'_, AppState>, id: String, kind: String, file: String, enabled: bool) -> R<()> {
    instances::toggle_content(&st, &id, &kind, &file, enabled).await.map_err(err)
}

#[tauri::command]
async fn delete_content(st: State<'_, AppState>, id: String, kind: String, file: String) -> R<()> {
    instances::delete_content(&st, &id, &kind, &file).await.map_err(err)
}

// ---- running ----

#[tauri::command]
async fn launch_instance(app: AppHandle, id: String, server: Option<String>, world: Option<String>) -> R<()> {
    let into = match (server, world) {
        (Some(s), _) => launch::Entry::Server(s),
        (None, Some(w)) => launch::Entry::World(w),
        (None, None) => launch::Entry::Menu,
    };
    launch::launch(app, id, into).await.map_err(err)
}

/// How a server is: online, players, message, delay.
#[tauri::command]
async fn server_status(address: String) -> ping::Status {
    ping::status(&address).await
}

#[tauri::command]
async fn kill_instance(st: State<'_, AppState>, id: String) -> R<()> {
    if let Some(game) = st.running.lock().await.get_mut(&id) {
        if let Some(tx) = game.kill.take() {
            let _ = tx.send(());
        }
    }
    Ok(())
}

#[tauri::command]
async fn running_instances(st: State<'_, AppState>) -> R<Vec<String>> {
    Ok(st.running.lock().await.keys().cloned().collect())
}

#[tauri::command]
fn instance_logs(st: State<'_, AppState>, id: String) -> Vec<state::LogLine> {
    st.log_lines(&id)
}

// ---- accounts ----

#[tauri::command]
async fn list_accounts(st: State<'_, AppState>) -> R<Vec<auth::AccountView>> {
    Ok(auth::views(&auth::load(&st).await))
}

#[tauri::command]
async fn add_offline_account(st: State<'_, AppState>, name: String) -> R<Vec<auth::AccountView>> {
    let name = name.trim();
    if !auth::valid_offline_name(name) {
        return Err("INVALID_NAME".into());
    }
    auth::upsert(&st, auth::offline_account(name)).await.map_err(err)?;
    Ok(auth::views(&auth::load(&st).await))
}

/// Opens Microsoft's sign-in page in the browser and waits for the redirect.
#[tauri::command]
async fn ms_login(app: AppHandle, st: State<'_, AppState>) -> R<Vec<auth::AccountView>> {
    // own Azure app if one is set, otherwise Microsoft's page with the launcher's public client
    let own_app = !st.settings.read().await.ms_client_id.trim().is_empty();
    let acc = if own_app { auth::browser_login(&st).await } else { auth::live_login(&app, &st).await }.map_err(err)?;
    auth::upsert(&st, acc).await.map_err(err)?;
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    Ok(auth::views(&auth::load(&st).await))
}

#[tauri::command]
fn ms_login_cancel(st: State<'_, AppState>) {
    st.login_cancel.store(true, std::sync::atomic::Ordering::SeqCst);
}

#[tauri::command]
async fn set_active_account(st: State<'_, AppState>, uuid: String) -> R<Vec<auth::AccountView>> {
    let _g = st.accounts_lock.lock().await;
    let mut store = auth::load(&st).await;
    if store.accounts.iter().any(|a| a.uuid == uuid) {
        store.active = Some(uuid);
        auth::save(&st, &store).await.map_err(err)?;
    }
    Ok(auth::views(&store))
}

#[tauri::command]
async fn remove_account(st: State<'_, AppState>, uuid: String) -> R<Vec<auth::AccountView>> {
    let _g = st.accounts_lock.lock().await;
    let mut store = auth::load(&st).await;
    store.accounts.retain(|a| a.uuid != uuid);
    let _ = tokio::fs::remove_dir_all(st.paths.root.join("skins").join(uuid.replace('-', ""))).await;
    let _ = tokio::fs::remove_file(look_cache(&st, &uuid)).await;
    if store.active.as_deref() == Some(&uuid) {
        store.active = store.accounts.first().map(|a| a.uuid.clone());
    }
    auth::save(&st, &store).await.map_err(err)?;
    Ok(auth::views(&store))
}

// ---- Modrinth ----

#[tauri::command]
async fn mr_project(st: State<'_, AppState>, id: String) -> R<page::ProjectPage> {
    let page = modrinth::project_page(&st, &id).await.map_err(err)?;
    page.finish(st.settings.read().await.language.clone()).await.map_err(err)
}

#[tauri::command]
async fn cf_project(st: State<'_, AppState>, id: u64) -> R<page::ProjectPage> {
    let page = curseforge::project_page(&st, id).await.map_err(err)?;
    page.finish(st.settings.read().await.language.clone()).await.map_err(err)
}

#[tauri::command]
async fn mr_search(
    st: State<'_, AppState>,
    query: String,
    project_type: String,
    game_version: Option<String>,
    loader: Option<String>,
    offset: u32,
    sort: String,
    category: Option<String>,
) -> R<serde_json::Value> {
    modrinth::search(&st, &query, &project_type, game_version.as_deref(), loader.as_deref(), offset, 20, &sort, category.as_deref())
        .await
        .map_err(err)
}

#[tauri::command]
async fn mr_categories(st: State<'_, AppState>, project_type: String) -> R<Vec<String>> {
    modrinth::categories(&st, &project_type).await.map_err(err)
}

#[tauri::command]
async fn mr_install(
    app: AppHandle,
    st: State<'_, AppState>,
    instance_id: String,
    project_id: String,
    project_type: String,
    title: String,
) -> R<Vec<String>> {
    let task = Task::new(&app, Some(&instance_id), &format!("content:{title}"));
    match modrinth::install(&st, &instance_id, &project_id, &project_type, &task).await {
        Ok(v) => {
            task.finish();
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn mr_install_datapack(
    app: AppHandle,
    st: State<'_, AppState>,
    instance_id: String,
    world: String,
    project_id: String,
    title: String,
) -> R<String> {
    let task = Task::new(&app, Some(&instance_id), &format!("content:{title}"));
    match modrinth::install_datapack(&st, &instance_id, &world, &project_id, &task).await {
        Ok(v) => {
            task.finish();
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

// ---- CurseForge ----

#[tauri::command]
async fn cf_search_worlds(
    st: State<'_, AppState>,
    query: String,
    game_version: Option<String>,
    offset: u32,
    sort: String,
) -> R<curseforge::WorldResults> {
    curseforge::search_worlds(&st, &query, game_version.as_deref(), offset, &sort).await.map_err(err)
}

#[tauri::command]
async fn cf_install_world(
    app: AppHandle,
    st: State<'_, AppState>,
    instance_id: String,
    mod_id: u64,
    title: String,
) -> R<curseforge::WorldInstall> {
    let task = Task::new(&app, Some(&instance_id), &format!("world:{title}"));
    match curseforge::install_world(&app, &st, &instance_id, mod_id, &task).await {
        Ok(v) => {
            task.finish();
            // a loader or version changed, or a new instance: install its game files now
            if let Some(inst) = &v.instance {
                spawn_install(app.clone(), inst.id.clone());
            }
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

/// The user went on without the files still missing from a manual download.
#[tauri::command]
fn manual_download_continue(id: String) {
    manual::act(&id, manual::Action::Continue);
}

#[tauri::command]
fn manual_download_cancel(id: String) {
    manual::act(&id, manual::Action::Cancel);
}

/// A file the user picked by hand for a manual download, when the browser
/// saved it somewhere other than the downloads folder.
#[tauri::command]
async fn manual_download_pick(id: String, file_id: u64, path: String) -> R<()> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !manual::act(&id, manual::Action::Pick(file_id, path.into(), tx)) {
        return Err("DOWNLOAD_CANCELLED".into());
    }
    match rx.await {
        Ok(true) => Ok(()),
        _ => Err("WRONG_FILE".into()),
    }
}

#[tauri::command]
async fn mr_install_modpack(app: AppHandle, st: State<'_, AppState>, project_id: String, title: String) -> R<Instance> {
    let task = Task::new(&app, None, &format!("modpack:{title}"));
    match modrinth::install_modpack(&st, &project_id, &task).await {
        Ok(inst) => {
            task.finish();
            spawn_install(app.clone(), inst.id.clone());
            Ok(inst)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn import_mrpack(app: AppHandle, st: State<'_, AppState>, path: String) -> R<Instance> {
    let task = Task::new(&app, None, "modpack:import");
    match modrinth::install_mrpack(&st, std::path::Path::new(&path), None, None, None, &task).await {
        Ok(inst) => {
            task.finish();
            spawn_install(app.clone(), inst.id.clone());
            Ok(inst)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

/// Which of these dropped files are modpacks: every .mrpack, and the zips that
/// are CurseForge packs (a plain zip is a resource pack or a shader). All are
/// looked at side by side, in the order given.
#[tauri::command]
async fn packs_in(paths: Vec<String>) -> Vec<String> {
    let checks = paths.into_iter().map(|p| {
        tokio::task::spawn_blocking(move || {
            let low = p.to_lowercase();
            let pack = low.ends_with(".mrpack") || (low.ends_with(".zip") && curseforge::is_pack(std::path::Path::new(&p)));
            pack.then_some(p)
        })
    });
    futures::future::join_all(checks).await.into_iter().filter_map(|r| r.ok().flatten()).collect()
}

#[tauri::command]
async fn cf_import_pack(app: AppHandle, st: State<'_, AppState>, path: String) -> R<curseforge::PackInstall> {
    let task = Task::new(&app, None, "modpack:import");
    match curseforge::install_pack(&app, &st, std::path::Path::new(&path), &task).await {
        Ok(v) => {
            task.finish();
            spawn_install(app.clone(), v.instance.id.clone());
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

// ---- instance management ----

/// Names and versions for content added by hand: from Modrinth by hash, else from inside the jar.
#[tauri::command]
async fn identify_content(st: State<'_, AppState>, id: String, kind: String) -> R<()> {
    modrinth::identify(&st, &id, &kind).await.map_err(err)
}

/// Checks every game file of an instance by its hash and fetches again what
/// is missing or wrong: the Minecraft jar, libraries, assets, Java, and the
/// loader's launch profile, made anew.
#[tauri::command]
async fn repair_instance(app: AppHandle, st: State<'_, AppState>, id: String) -> R<()> {
    if st.running.lock().await.contains_key(&id) {
        return Err("ALREADY_RUNNING".into());
    }
    if !st.busy.lock().await.insert(id.clone()) {
        return Err("BUSY".into());
    }
    let task = Task::new(&app, Some(&id), "repair");
    let run = async {
        let mut inst = instances::get(&st, &id).await?;
        if let Some(v) = inst.version_id.take() {
            let _ = tokio::fs::remove_file(st.paths.version_json(&v)).await;
            let _ = tokio::fs::remove_dir_all(st.paths.natives().join(&v)).await;
            instances::save(&st, &inst).await?;
        }
        let _ = tokio::fs::remove_dir_all(st.paths.natives().join(&inst.mc_version)).await;
        net::VERIFY.scope(true, launch::prepare(&st, &mut inst, None, &task)).await?;
        anyhow::Ok(())
    };
    let result = run.await;
    st.busy.lock().await.remove(&id);
    match result {
        Ok(()) => {
            task.finish();
            Ok(())
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

/// Instances other launchers have, where they keep them by default.
#[tauri::command]
async fn scan_launchers() -> Vec<importers::Found> {
    tokio::task::spawn_blocking(importers::scan_known).await.unwrap_or_default()
}

/// Instances in a folder the user picked.
#[tauri::command]
async fn scan_import_folder(path: String) -> Vec<importers::Found> {
    tokio::task::spawn_blocking(move || importers::scan_folder(std::path::Path::new(&path))).await.unwrap_or_default()
}

/// Copies another launcher's instance into a new one, then installs the game for it.
#[tauri::command]
async fn import_launcher_instance(app: AppHandle, st: State<'_, AppState>, found: importers::Found) -> R<Instance> {
    let task = Task::new(&app, None, "migrate");
    match importers::import(&st, &found, &task).await {
        Ok(inst) => {
            task.finish();
            spawn_install(app.clone(), inst.id.clone());
            Ok(inst)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

/// Gives an instance a picture of the user's own, copied into its folder; with no path, takes it away.
#[tauri::command]
async fn set_instance_icon(st: State<'_, AppState>, id: String, path: Option<String>) -> R<Instance> {
    let mut inst = instances::get(&st, &id).await.map_err(err)?;
    let dir = st.paths.instance_dir(&id);
    if let Some(old) = inst.icon.take() {
        let _ = tokio::fs::remove_file(old).await;
    }
    if let Some(src) = path {
        let src = std::path::PathBuf::from(src);
        let ext = src.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if !["png", "jpg", "jpeg", "webp", "gif"].contains(&ext.as_str()) {
            return Err("NOT_AN_IMAGE".into());
        }
        // a new name each time, so the picture shown is never an old cached one
        let dest = dir.join(format!("icon-{}.{ext}", util::now_ms()));
        tokio::fs::copy(&src, &dest).await.map_err(err)?;
        inst.icon = Some(dest.display().to_string());
    }
    instances::save(&st, &inst).await.map_err(err)?;
    Ok(inst)
}

#[tauri::command]
async fn duplicate_instance(app: AppHandle, st: State<'_, AppState>, id: String, name: String) -> R<Instance> {
    let task = Task::new(&app, Some(&id), "duplicate");
    match instances::duplicate(&st, &id, &name, |d, t| task.progress(d, t)).await {
        Ok(inst) => {
            task.finish();
            Ok(inst)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn change_instance_version(
    app: AppHandle,
    st: State<'_, AppState>,
    id: String,
    mc_version: String,
    loader: String,
    loader_version: Option<String>,
) -> R<Instance> {
    if st.running.lock().await.contains_key(&id) {
        return Err("ALREADY_RUNNING".into());
    }
    if st.busy.lock().await.contains(&id) {
        return Err("BUSY".into());
    }
    let inst = instances::change_version(&st, &id, &mc_version, &loader, loader_version)
        .await
        .map_err(err)?;
    spawn_install(app, id);
    Ok(inst)
}

/// Discover's results for mods, modpacks, resource packs and shaders, from
/// Modrinth and CurseForge together.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn discover_search(
    st: State<'_, AppState>,
    query: String,
    kind: String,
    game_version: Option<String>,
    loader: Option<String>,
    page: u32,
    sort: String,
    category: Option<String>,
) -> R<discover::Page> {
    discover::search(&st, &query, &kind, game_version.as_deref(), loader.as_deref(), page, &sort, category.as_deref())
        .await
        .map_err(err)
}

#[tauri::command]
async fn cf_install(app: AppHandle, st: State<'_, AppState>, instance_id: String, mod_id: u64, title: String) -> R<curseforge::ContentInstall> {
    let task = Task::new(&app, Some(&instance_id), &format!("content:{title}"));
    match curseforge::install_content(&app, &st, &instance_id, mod_id, &task).await {
        Ok(v) => {
            task.finish();
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn cf_install_modpack(app: AppHandle, st: State<'_, AppState>, mod_id: u64, title: String) -> R<curseforge::PackInstall> {
    let task = Task::new(&app, None, &format!("modpack:{title}"));
    match curseforge::install_modpack(&app, &st, mod_id, &task).await {
        Ok(v) => {
            task.finish();
            spawn_install(app.clone(), v.instance.id.clone());
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

/// The newest version of the modpack an instance was made from.
#[tauri::command]
async fn modpack_latest(st: State<'_, AppState>, id: String) -> R<packupdate::Latest> {
    packupdate::check(&st, &id).await.map_err(err)
}

/// Moves an instance on to its modpack's newest version.
#[tauri::command]
async fn update_modpack(app: AppHandle, st: State<'_, AppState>, id: String) -> R<packupdate::Updated> {
    if st.running.lock().await.contains_key(&id) {
        return Err("PACK_GAME_OPEN".into());
    }
    let task = Task::new(&app, Some(&id), "update");
    match packupdate::update(&app, &st, &id, &task).await {
        Ok(v) => {
            task.finish();
            // a new loader or version, or just new files: the launch profile follows
            spawn_install(app.clone(), id.clone());
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn export_cf_pack(app: AppHandle, st: State<'_, AppState>, id: String, path: String) -> R<()> {
    let task = Task::new(&app, Some(&id), "export");
    match curseforge::export_pack(&st, &id, std::path::PathBuf::from(path), &task).await {
        Ok(()) => {
            task.finish();
            Ok(())
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn export_mrpack(app: AppHandle, st: State<'_, AppState>, id: String, path: String) -> R<()> {
    let task = Task::new(&app, Some(&id), "export");
    match modrinth::export_mrpack(&st, &id, std::path::PathBuf::from(path), &task).await {
        Ok(()) => {
            task.finish();
            Ok(())
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn check_updates(st: State<'_, AppState>, id: String, kind: String) -> R<Vec<modrinth::Update>> {
    let mut list = modrinth::check_updates(&st, &id, &kind).await.map_err(err)?;
    // CurseForge is the second source: when it cannot be reached (offline, no
    // key), Modrinth's list still shows; the error shows only when CurseForge
    // content is there and nothing else came back, rather than "up to date"
    match cfupdate::check(&st, &id, &kind).await {
        Ok(more) => list.extend(more),
        Err(e) if list.is_empty() && cfupdate::tracks(&st, &id, &kind).await => return Err(err(e)),
        Err(e) => eprintln!("curseforge update check: {e:#}"),
    }
    list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    Ok(list)
}

#[tauri::command]
async fn update_content(app: AppHandle, st: State<'_, AppState>, id: String, kind: String, files: Vec<String>) -> R<u32> {
    // the running game holds its jars open: an old one could not be taken out
    if st.running.lock().await.contains_key(&id) {
        return Err("ALREADY_RUNNING".into());
    }
    let task = Task::new(&app, Some(&id), "update");
    let done = async {
        let n = modrinth::update(&st, &id, &kind, files.clone(), &task).await?;
        Ok::<u32, anyhow::Error>(n + cfupdate::update(&app, &st, &id, &kind, &files, &task).await?)
    };
    match done.await {
        Ok(n) => {
            task.finish();
            Ok(n)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn list_worlds(st: State<'_, AppState>, id: String) -> R<Vec<instances::World>> {
    instances::list_worlds(&st, &id).await.map_err(err)
}

#[tauri::command]
async fn delete_world(st: State<'_, AppState>, id: String, folder: String) -> R<()> {
    if st.running.lock().await.contains_key(&id) {
        return Err("ALREADY_RUNNING".into());
    }
    instances::delete_world(&st, &id, &folder).await.map_err(err)
}

#[tauri::command]
async fn list_backups(st: State<'_, AppState>, id: String) -> R<Vec<backups::Backup>> {
    let paths = st.paths.clone();
    tokio::task::spawn_blocking(move || backups::list(&paths, &id)).await.map_err(err)
}

/// Runs a blocking backup job as a visible task, refused while the game is open.
async fn backup_job<T: Send + 'static>(
    app: &AppHandle,
    st: &AppState,
    id: &str,
    title: &str,
    job: impl FnOnce(&paths::Paths, &dyn Fn(u64, u64)) -> anyhow::Result<T> + Send + 'static,
) -> R<T> {
    if st.running.lock().await.contains_key(id) {
        return Err("GAME_OPEN".into());
    }
    let task = Task::new(app, Some(id), title);
    task.stage(title);
    let (paths, t) = (st.paths.clone(), task.clone());
    let result = tokio::task::spawn_blocking(move || job(&paths, &|d, n| t.progress(d, n)))
        .await
        .map_err(anyhow::Error::from)
        .and_then(|r| r);
    match result {
        Ok(v) => {
            task.finish();
            Ok(v)
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(err(e))
        }
    }
}

#[tauri::command]
async fn backup_world(app: AppHandle, st: State<'_, AppState>, id: String, folder: String) -> R<backups::Backup> {
    let i = id.clone();
    backup_job(&app, &st, &id, "backup", move |p, prog| backups::backup(p, &i, &folder, prog)).await
}

#[tauri::command]
async fn restore_backup(app: AppHandle, st: State<'_, AppState>, id: String, world: String, file: String) -> R<()> {
    let i = id.clone();
    backup_job(&app, &st, &id, "restore", move |p, prog| backups::restore(p, &i, &world, &file, prog)).await
}

#[tauri::command]
async fn delete_backup(st: State<'_, AppState>, id: String, world: String, file: String) -> R<()> {
    backups::delete(&st.paths, &id, &world, &file).map_err(err)
}

#[tauri::command]
async fn add_files(st: State<'_, AppState>, id: String, paths: Vec<String>) -> R<Vec<String>> {
    let kinds = instances::add_files(&st, &id, paths).await.map_err(err)?;
    for k in ["mods", "resourcepacks", "shaderpacks"] {
        if kinds.iter().any(|x| x == k) {
            let _ = modrinth::identify(&st, &id, k).await;
        }
    }
    Ok(kinds)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // kept until the process ends; with another launcher running, no data is moved
    let _lock = paths::RunLock::take();
    if let Some(lock) = &_lock {
        paths::adopt_old_name(lock);
    }
    let paths = paths::Paths::new();
    let settings: Settings = std::fs::read(paths.settings_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let state = AppState {
        paths,
        http: net::client(),
        settings: tokio::sync::RwLock::new(settings),
        running: Default::default(),
        busy: Default::default(),
        logs: std::sync::Mutex::new(HashMap::new()),
        login_cancel: Default::default(),
        accounts_lock: Default::default(),
    };
    tauri::Builder::default()
        // opened again while running: no second Kerto, the open one comes to the front
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_settings,
            set_settings,
            data_dir,
            mc_versions,
            loader_versions,
            list_instances,
            reorder_instances,
            create_instance,
            update_instance,
            delete_instance,
            instance_dir,
            instance_folder,
            instance_screenshots,
            list_content,
            toggle_content,
            delete_content,
            launch_instance,
            delete_screenshot,
            copy_screenshot,
            list_servers,
            add_server,
            remove_server,
            kill_instance,
            running_instances,
            instance_logs,
            list_accounts,
            add_offline_account,
            ms_login,
            ms_login_cancel,
            set_active_account,
            remove_account,
            mr_search,
            mr_project,
            cf_project,
            mr_install,
            mr_install_modpack,
            mr_install_datapack,
            cf_search_worlds,
            cf_install_world,
            manual_download_continue,
            manual_download_cancel,
            manual_download_pick,
            import_mrpack,
            packs_in,
            identify_content,
            server_status,
            discover_search,
            cf_install,
            cf_install_modpack,
            modpack_latest,
            update_modpack,
            export_cf_pack,
            repair_instance,
            scan_launchers,
            scan_import_folder,
            import_launcher_instance,
            set_instance_icon,
            mr_categories,
            cf_import_pack,
            duplicate_instance,
            change_instance_version,
            export_mrpack,
            check_updates,
            update_content,
            list_worlds,
            delete_world,
            list_backups,
            backup_world,
            restore_backup,
            delete_backup,
            add_files,
            set_background_image,
            panorama,
            default_skin,
            account_look,
            save_look,
            pick_texture,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

//! Moving an instance made from a modpack on to the pack's newest version.
//! The pack's own files are swapped; what the player added (mods, resource
//! packs, worlds, settings, servers) stays.

use crate::curseforge::{self, Missing};
use crate::instances::{self, Instance, ModpackRef};
use crate::modrinth;
use crate::net::{self, Dl};
use crate::state::AppState;
use crate::task::Task;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use tauri::AppHandle;

/// The folders whose files an update may take out.
const CONTENT: [&str; 3] = ["mods/", "resourcepacks/", "shaderpacks/"];

/// The pack's files worth remembering: those in the content folders.
pub fn content_only(owned: impl IntoIterator<Item = String>) -> Vec<String> {
    owned.into_iter().filter(|p| CONTENT.iter().any(|c| p.starts_with(c))).collect()
}

/// The pack's newest version, and whether the instance already has it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Latest {
    pub version_id: String,
    pub name: String,
    pub current: bool,
}

fn is_curseforge(mp: &ModpackRef) -> bool {
    mp.source == "curseforge"
}

fn cf_id(mp: &ModpackRef) -> Result<u64> {
    mp.project_id.parse().context("NOT_MODPACK")
}

/// The newest version of the pack, as Modrinth or CurseForge gives it.
async fn newest(st: &AppState, mp: &ModpackRef) -> Result<Value> {
    if mp.project_id.is_empty() {
        bail!("NOT_MODPACK");
    }
    if is_curseforge(mp) {
        let list = curseforge::files(st, cf_id(mp)?, None, None).await?;
        curseforge::pick(&list).cloned().context("modpack has no files")
    } else {
        let list: Vec<Value> = net::get_json(&st.http, &format!("{}/project/{}/version", modrinth::API, mp.project_id)).await?;
        modrinth::pick(&list).cloned().context("modpack has no versions")
    }
}

fn version_of(mp: &ModpackRef, v: &Value) -> (String, String) {
    if is_curseforge(mp) {
        (v["id"].as_u64().unwrap_or(0).to_string(), v["displayName"].as_str().unwrap_or("").to_string())
    } else {
        (v["id"].as_str().unwrap_or("").to_string(), v["version_number"].as_str().or(v["name"].as_str()).unwrap_or("").to_string())
    }
}

pub async fn check(st: &AppState, id: &str) -> Result<Latest> {
    let inst = instances::get(st, id).await?;
    let mp = inst.modpack.context("NOT_MODPACK")?;
    let v = newest(st, &mp).await?;
    let (version_id, name) = version_of(&mp, &v);
    Ok(Latest { current: version_id == mp.version_id, version_id, name })
}

/// A finished update: the instance as it is now, and the files it could not get.
#[derive(Serialize)]
pub struct Updated {
    pub instance: Instance,
    pub missing: Vec<Missing>,
    pub version: String,
}

/// Downloads one Modrinth pack version to the cache.
async fn mr_pack(st: &AppState, version: &Value) -> Result<PathBuf> {
    let file = modrinth::primary_file(version).context("modpack version has no file")?;
    let path = st.paths.cache().join("modpacks").join(format!("update-{}.mrpack", version["id"].as_str().unwrap_or("x")));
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
    Ok(path)
}

/// The files the installed version owns: remembered since 3.0, else read from
/// that version's pack.
async fn old_files(app: &AppHandle, st: &AppState, mp: &ModpackRef, task: &Task) -> Result<BTreeSet<String>> {
    if !mp.files.is_empty() {
        return Ok(mp.files.iter().cloned().collect());
    }
    if is_curseforge(mp) {
        let old = curseforge::get(st, &format!("/mods/{}/files/{}", cf_id(mp)?, mp.version_id)).await?["data"].take();
        let zip = curseforge::fetch_file(app, st, &mp.title, None, &old, task).await?;
        let r = curseforge::pack_paths(st, &zip).await;
        let _ = tokio::fs::remove_file(&zip).await;
        r
    } else {
        let old: Value = net::get_json(&st.http, &format!("{}/version/{}", modrinth::API, mp.version_id)).await?;
        let pack = mr_pack(st, &old).await?;
        let r = modrinth::mrpack_paths(&pack);
        let _ = tokio::fs::remove_file(&pack).await;
        r
    }
}

/// Takes out the files the old version had and the new one does not, the
/// turned-off copies too, and forgets them in the content index.
async fn drop_gone(st: &AppState, id: &str, old: &BTreeSet<String>, new: &BTreeSet<String>) -> Result<()> {
    let game = st.paths.game_dir(id);
    let mut index = instances::load_index(st, id).await;
    for rel in old.difference(new).filter(|p| CONTENT.iter().any(|c| p.starts_with(c))) {
        let Ok(path) = modrinth::safe_join(&game, rel) else { continue };
        for p in [path.clone(), PathBuf::from(format!("{}.disabled", path.display()))] {
            if p.is_file() {
                tokio::fs::remove_file(&p).await?;
            }
        }
        index.remove(rel);
    }
    instances::save_index(st, id, &index).await
}

pub async fn update(app: &AppHandle, st: &AppState, id: &str, task: &Task) -> Result<Updated> {
    let inst = instances::get(st, id).await?;
    let mp = inst.modpack.clone().context("NOT_MODPACK")?;
    task.stage("modpack:fetch");
    let latest = newest(st, &mp).await?;
    let (version_id, name) = version_of(&mp, &latest);
    if version_id == mp.version_id {
        bail!("UP_TO_DATE");
    }
    let old = old_files(app, st, &mp, task).await?;

    let (_, missing, owned) = if is_curseforge(&mp) {
        let zip = curseforge::fetch_file(app, st, &mp.title, None, &latest, task).await?;
        let r = curseforge::apply_pack(app, st, &zip, Some(&inst), task).await;
        let _ = tokio::fs::remove_file(&zip).await;
        let (made, owned) = r?;
        (made.instance, made.missing, owned)
    } else {
        let pack = mr_pack(st, &latest).await?;
        let r = apply_mr(st, &pack, &inst, task).await;
        let _ = tokio::fs::remove_file(&pack).await;
        let (inst, owned) = r?;
        (inst, Vec::new(), owned)
    };

    drop_gone(st, id, &old, &owned).await?;
    // the instance as the pack left it, with the version it is on now
    let mut fresh = instances::get(st, id).await?;
    fresh.modpack = Some(ModpackRef { version_id, files: content_only(owned), source: if is_curseforge(&mp) { "curseforge".into() } else { "modrinth".into() }, ..mp });
    instances::save(st, &fresh).await?;
    Ok(Updated { instance: fresh, missing, version: name })
}

async fn apply_mr(st: &AppState, pack: &Path, inst: &Instance, task: &Task) -> Result<(Instance, BTreeSet<String>)> {
    task.stage("modpack:read");
    let read = modrinth::read_mrpack(pack)?;
    let inst = if inst.mc_version != read.mc || inst.loader != read.loader || inst.loader_version != read.loader_version {
        instances::change_version(st, &inst.id, &read.mc, &read.loader, read.loader_version.clone()).await?
    } else {
        inst.clone()
    };
    let owned = modrinth::apply_mrpack(st, pack, &read, &inst, true, task).await?;
    Ok((inst, owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_files() {
        let got = content_only(["mods/a.jar".to_string(), "config/a.toml".into(), "shaderpacks/b.zip".into(), "options.txt".into()]);
        assert_eq!(got, ["mods/a.jar", "shaderpacks/b.zip"]);
    }

    #[test]
    fn own_files() {
        assert!(modrinth::players_own("options.txt"));
        assert!(modrinth::players_own("optionsof.txt"));
        assert!(modrinth::players_own("servers.dat"));
        assert!(modrinth::players_own("saves/World/level.dat"));
        assert!(!modrinth::players_own("config/options.txt"));
        assert!(!modrinth::players_own("mods/a.jar"));
    }
}

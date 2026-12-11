//! Updates for content that has no Modrinth project but CurseForge knows:
//! what Kerto installed from CurseForge, and files found there by their
//! fingerprint (hand-added, or from a CurseForge modpack). Content with a
//! Modrinth project is updated in modrinth.rs.

use crate::curseforge::{self, MINECRAFT};
use crate::instances::{self, content_dir, index_key, ContentMeta, Instance};
use crate::manual;
use crate::modrinth::Update;
use crate::state::AppState;
use crate::task::Task;
use anyhow::Result;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tauri::AppHandle;

/// "mods/x.jar" → "x.jar"
fn file_of(key: &str) -> &str {
    key.split_once('/').map(|x| x.1).unwrap_or(key)
}

/// The file on disk for an index key, switched on or off.
fn on_disk(dir: &Path, key: &str) -> Option<PathBuf> {
    let f = file_of(key);
    [dir.join(f), dir.join(format!("{f}.disabled"))].into_iter().find(|p| p.is_file())
}

/// CurseForge projects by id, in one request.
async fn projects(st: &AppState, ids: &[u64]) -> Result<HashMap<u64, Value>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(curseforge::post(st, "/mods", json!({ "modIds": ids, "filterPcOnly": false }))
        .await?["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|p| Some((p["id"].as_u64()?, p)))
        .collect())
}

/// Looks up on CurseForge, by fingerprint, each file of this folder that has
/// no Modrinth project and no CurseForge file yet. A file is fingerprinted
/// once: one CurseForge does not know stays marked as looked up.
async fn identify(st: &AppState, instance_id: &str, dir_name: &str) -> Result<()> {
    let dir = st.paths.game_dir(instance_id).join(dir_name);
    let mut index = instances::load_index(st, instance_id).await;
    let prefix = format!("{dir_name}/");
    let todo: Vec<(String, PathBuf)> = index
        .iter()
        .filter(|(k, m)| k.starts_with(&prefix) && m.project_id.is_empty() && m.cf_file.is_none() && m.cf_print.is_none())
        .filter_map(|(k, _)| Some((k.clone(), on_disk(&dir, k)?)))
        .collect();
    if todo.is_empty() {
        return Ok(());
    }
    let prints: Vec<(String, u32)> = tokio::task::spawn_blocking(move || {
        todo.into_iter().filter_map(|(k, p)| std::fs::read(p).ok().map(|b| (k, curseforge::fingerprint(&b)))).collect()
    })
    .await?;

    // the same file can sit in more than one project (reuploads, forks)
    let mut known: HashMap<u32, Vec<Value>> = HashMap::new();
    for chunk in prints.chunks(500) {
        let fps: Vec<u32> = chunk.iter().map(|(_, f)| *f).collect();
        let r = curseforge::post(st, &format!("/fingerprints/{MINECRAFT}"), json!({ "fingerprints": fps })).await?;
        for m in r["data"]["exactMatches"].as_array().into_iter().flatten() {
            if let Some(fp) = m["file"]["fileFingerprint"].as_u64() {
                known.entry(fp as u32).or_default().push(m["file"].clone());
            }
        }
    }
    // names and logos for the files found
    let ids: Vec<u64> = known.values().flatten().filter_map(|f| f["modId"].as_u64()).collect::<HashSet<_>>().into_iter().collect();
    let projects = projects(st, &ids).await?;

    for (key, fp) in prints {
        let Some(m) = index.get_mut(&key) else { continue };
        m.cf_print = Some(fp);
        let matches = known.get(&fp).map(Vec::as_slice).unwrap_or_default();
        // installed from CurseForge: its own project; else only a file one project has,
        // or an "update" could swap the mod for another project's file
        let file = match m.cf_id {
            Some(id) => matches.iter().find(|f| f["modId"].as_u64() == Some(id)),
            None => {
                let owners: HashSet<u64> = matches.iter().filter_map(|f| f["modId"].as_u64()).collect();
                if owners.len() == 1 { matches.first() } else { None }
            }
        };
        let Some(file) = file else { continue };
        let (Some(mod_id), Some(file_id)) = (file["modId"].as_u64(), file["id"].as_u64()) else { continue };
        m.cf_id = Some(mod_id);
        m.cf_file = Some(file_id);
        let p = projects.get(&mod_id);
        if m.title.is_empty() {
            m.title = p.and_then(|p| p["name"].as_str()).unwrap_or_default().to_string();
        }
        if m.icon_url.is_none() {
            m.icon_url = p.and_then(|p| p["logo"]["thumbnailUrl"].as_str()).filter(|s| !s.is_empty()).map(str::to_string);
        }
        if m.version_number.is_empty() {
            m.version_number = file["displayName"].as_str().unwrap_or_default().to_string();
        }
    }
    instances::save_index(st, instance_id, &index).await
}

/// The file CurseForge lists as newest for this Minecraft version and
/// loader: the newest release, else the newest file of any kind (as an
/// install picks). Loaders only count for mods; Quilt falls back to Fabric.
pub(crate) fn best_file(indexes: &[Value], mc: &str, loader: &str, is_mod: bool) -> Option<u64> {
    let fits = |want: Option<u32>| -> Vec<&Value> {
        indexes
            .iter()
            .filter(|i| i["gameVersion"] == mc && (!is_mod || (want.is_some() && i["modLoader"].as_u64() == want.map(u64::from))))
            .collect()
    };
    let mut list = fits(curseforge::loader_type(loader));
    if is_mod && list.is_empty() && loader == "quilt" {
        list = fits(Some(4));
    }
    let newest = |release: bool| list.iter().filter(|i| !release || i["releaseType"] == 1).filter_map(|i| i["fileId"].as_u64()).max();
    newest(true).or_else(|| newest(false))
}

/// An entry with a newer CurseForge file.
struct Newer {
    key: String,
    meta: ContentMeta,
    file: Value,
    page: Option<String>,
}

/// The entries of this folder (all, or those in `wanted`) that CurseForge has
/// a newer file of. Three requests at most, whatever the number of files.
async fn newer(st: &AppState, inst: &Instance, dir_name: &str, index: &HashMap<String, ContentMeta>, wanted: &HashSet<String>) -> Result<Vec<Newer>> {
    let dir = st.paths.game_dir(&inst.id).join(dir_name);
    let prefix = format!("{dir_name}/");
    let entries: Vec<(&String, &ContentMeta, u64, u64)> = index
        .iter()
        .filter(|(k, m)| k.starts_with(&prefix) && m.project_id.is_empty() && (wanted.is_empty() || wanted.contains(*k)))
        // a file deleted outside Kerto is not brought back
        .filter(|(k, _)| on_disk(&dir, k).is_some())
        .filter_map(|(k, m)| Some((k, m, m.cf_id?, m.cf_file?)))
        .collect();
    if entries.is_empty() {
        return Ok(vec![]);
    }
    let ids: Vec<u64> = entries.iter().map(|e| e.2).collect::<HashSet<_>>().into_iter().collect();
    let projects = projects(st, &ids).await?;
    let is_mod = dir_name == "mods";
    let picks: Vec<(&String, &ContentMeta, u64, u64)> = entries
        .into_iter()
        .filter_map(|(k, m, mod_id, have)| {
            let idx = projects.get(&mod_id)?["latestFilesIndexes"].as_array()?;
            let best = best_file(idx, &inst.mc_version, &inst.loader, is_mod)?;
            // file ids grow with time: a smaller one would be a step back
            (best > have).then_some((k, m, mod_id, best))
        })
        .collect();
    if picks.is_empty() {
        return Ok(vec![]);
    }
    let file_ids: Vec<u64> = picks.iter().map(|p| p.3).collect();
    let files: HashMap<u64, Value> = curseforge::post(st, "/mods/files", json!({ "fileIds": file_ids }))
        .await?["data"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|f| f["isAvailable"] != json!(false))
        .filter_map(|f| Some((f["id"].as_u64()?, f)))
        .collect();
    Ok(picks
        .into_iter()
        .filter_map(|(k, m, mod_id, fid)| {
            Some(Newer {
                key: k.clone(),
                meta: m.clone(),
                file: files.get(&fid)?.clone(),
                page: projects.get(&mod_id).and_then(|p| p["links"]["websiteUrl"].as_str()).map(str::to_string),
            })
        })
        .collect())
}

/// Content of this kind that CurseForge has a newer file of.
pub async fn check(st: &AppState, instance_id: &str, kind: &str) -> Result<Vec<Update>> {
    let dir_name = content_dir(kind)?;
    identify(st, instance_id, dir_name).await?;
    let inst = instances::get(st, instance_id).await?;
    let index = instances::load_index(st, instance_id).await;
    Ok(newer(st, &inst, dir_name, &index, &HashSet::new())
        .await?
        .into_iter()
        .map(|n| {
            let file = file_of(&n.key).to_string();
            Update {
                title: if n.meta.title.is_empty() { file.clone() } else { n.meta.title },
                from: n.meta.version_number,
                to: n.file["displayName"].as_str().unwrap_or_default().to_string(),
                file,
            }
        })
        .collect())
}

/// Whether this folder has anything CurseForge updates (known there, with no
/// Modrinth project).
pub async fn tracks(st: &AppState, instance_id: &str, kind: &str) -> bool {
    let Ok(dir_name) = content_dir(kind) else { return false };
    let prefix = format!("{dir_name}/");
    instances::load_index(st, instance_id)
        .await
        .iter()
        .any(|(k, m)| k.starts_with(&prefix) && m.project_id.is_empty() && m.cf_file.is_some())
}

/// Updates the given files from CurseForge, or every one with an update when
/// `files` is empty. A file switched off stays off. Files whose authors keep
/// them off other apps are asked for on CurseForge's site, all at once; one
/// the user goes on without keeps its old version. The check found the files
/// CurseForge knows; nothing is looked up here, so with nothing from
/// CurseForge among `files` no request is made.
pub async fn update(app: &AppHandle, st: &AppState, instance_id: &str, kind: &str, files: &[String], task: &Task) -> Result<u32> {
    let dir_name = content_dir(kind)?;
    let inst = instances::get(st, instance_id).await?;
    let dir = st.paths.game_dir(instance_id).join(dir_name);
    let wanted: HashSet<String> = files.iter().map(|f| index_key(dir_name, f)).collect();
    let todo = newer(st, &inst, dir_name, &instances::load_index(st, instance_id).await, &wanted).await?;
    if todo.is_empty() {
        return Ok(0);
    }

    let cache = st.paths.cache().join("curseforge");
    let wants: Vec<manual::Want> = todo
        .iter()
        .filter(|n| n.file["downloadUrl"].as_str().is_none())
        .filter_map(|n| curseforge::want(&n.meta.title, n.page.as_deref(), &n.file, false).ok())
        .collect();
    let by_hand = if wants.is_empty() {
        HashMap::new()
    } else {
        task.stage("manual");
        manual::obtain(app, &inst.name, wants, &cache.join("manual")).await?
    };

    // read only now: the user may have changed the folder while downloading by hand
    let mut index = instances::load_index(st, instance_id).await;
    let total = todo.len() as u64;
    let mut renamed = Vec::new();
    let mut failed = None;
    for (i, u) in todo.into_iter().enumerate() {
        task.progress(i as u64, total);
        match replace(st, task, &dir, dir_name, &mut index, u, &by_hand, &cache).await {
            Ok(Some(r)) => renamed.push(r),
            Ok(None) => {}
            Err(e) => {
                failed = Some(e);
                break;
            }
        }
    }
    // what was replaced so far is remembered, also when one failed
    instances::save_index(st, instance_id, &index).await?;
    instances::rename_pack_files(st, instance_id, &renamed).await?;
    match failed {
        Some(e) => Err(e),
        None => Ok(renamed.len() as u32),
    }
}

/// Puts the newer file in place of the old one and returns the index keys
/// (old, new). The new file is fetched aside first and the old one is taken
/// out only after it is in place: if that fails (the game holds it open),
/// the new one goes again and the old one stays. None when the file left
/// the folder meanwhile, or a file to download by hand was not.
#[allow(clippy::too_many_arguments)]
async fn replace(
    st: &AppState,
    task: &Task,
    dir: &Path,
    dir_name: &str,
    index: &mut HashMap<String, ContentMeta>,
    u: Newer,
    by_hand: &HashMap<u64, PathBuf>,
    cache: &Path,
) -> Result<Option<(String, String)>> {
    if !index.contains_key(&u.key) || on_disk(dir, &u.key).is_none() {
        return Ok(None);
    }
    let name = curseforge::file_name(&u.file)?;
    let fid = u.file["id"].as_u64().unwrap_or(0);
    let tmp = match by_hand.get(&fid) {
        Some(p) => p.clone(),
        None if u.file["downloadUrl"].as_str().is_none() => return Ok(None),
        None => {
            let tmp = cache.join(format!("update-{fid}-{name}"));
            curseforge::obtain(st, task, &u.file, &tmp).await?;
            tmp
        }
    };
    let old = file_of(&u.key).to_string();
    let off = !dir.join(&old).is_file();
    let dest = if off { dir.join(format!("{name}.disabled")) } else { dir.join(&name) };
    curseforge::put(&tmp, &dest).await?;
    // Windows names ignore case: "foo.jar" → "Foo.jar" was an overwrite
    if !old.eq_ignore_ascii_case(&name) {
        for p in [dir.join(&old), dir.join(format!("{old}.disabled"))] {
            if p.is_file() {
                if let Err(e) = tokio::fs::remove_file(&p).await {
                    let _ = tokio::fs::remove_file(&dest).await;
                    return Err(anyhow::Error::from(e).context(format!("could not replace {old}")));
                }
            }
        }
    }
    let key = index_key(dir_name, &name);
    index.remove(&u.key);
    index.insert(
        key.clone(),
        ContentMeta {
            version_number: u.file["displayName"].as_str().unwrap_or_default().to_string(),
            sha1: curseforge::sha1_of(&u.file).unwrap_or_default(),
            cf_file: Some(fid),
            cf_print: None,
            ..u.meta
        },
    );
    Ok(Some((u.key, key)))
}

#[cfg(test)]
mod tests {
    use super::best_file;
    use serde_json::json;

    #[test]
    fn picks_newest_release_for_version_and_loader() {
        let idx = vec![
            json!({ "gameVersion": "1.20.1", "fileId": 10, "releaseType": 1, "modLoader": 4 }),
            json!({ "gameVersion": "1.20.1", "fileId": 30, "releaseType": 2, "modLoader": 4 }),
            json!({ "gameVersion": "1.20.1", "fileId": 20, "releaseType": 1, "modLoader": 4 }),
            json!({ "gameVersion": "1.20.1", "fileId": 99, "releaseType": 1, "modLoader": 1 }),
            json!({ "gameVersion": "1.21", "fileId": 50, "releaseType": 1, "modLoader": 4 }),
        ];
        assert_eq!(best_file(&idx, "1.20.1", "fabric", true), Some(20));
        assert_eq!(best_file(&idx, "1.20.1", "forge", true), Some(99));
        // Quilt runs Fabric mods
        assert_eq!(best_file(&idx, "1.20.1", "quilt", true), Some(20));
        assert_eq!(best_file(&idx, "1.20.1", "neoforge", true), None);
        assert_eq!(best_file(&idx, "1.20.1", "vanilla", true), None);
        // only betas: the newest beta
        let betas = vec![json!({ "gameVersion": "1.20.1", "fileId": 7, "releaseType": 2, "modLoader": 4 })];
        assert_eq!(best_file(&betas, "1.20.1", "fabric", true), Some(7));
        // resource packs and shaders ignore the loader
        let packs = vec![json!({ "gameVersion": "1.20.1", "fileId": 5, "releaseType": 1 })];
        assert_eq!(best_file(&packs, "1.20.1", "vanilla", false), Some(5));
    }
}

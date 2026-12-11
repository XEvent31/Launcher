//! Instances of other launchers, found where those launchers keep them and
//! copied into Kerto: Prism Launcher (and PolyMC, MultiMC), CurseForge,
//! Modrinth App, ATLauncher and GDLauncher. The other launcher's files are only
//! read, never changed.

use crate::instances::{self, Instance};
use crate::state::AppState;
use crate::task::Task;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// An instance another launcher has, as much as Kerto needs to make its own.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Found {
    /// prism, curseforge, modrinth, atlauncher or gdlauncher
    pub source: String,
    pub name: String,
    pub mc_version: String,
    /// vanilla, fabric, quilt, forge or neoforge
    pub loader: String,
    pub loader_version: Option<String>,
    /// the folder with mods/, saves/ and options.txt in it
    pub game_dir: String,
    pub memory_mb: Option<u32>,
}

/// Every instance found in the places the other launchers use by default.
pub fn scan_known() -> Vec<Found> {
    let mut out = Vec::new();
    let roaming = dirs::config_dir().unwrap_or_default();
    let home = dirs::home_dir().unwrap_or_default();
    for app in ["PrismLauncher", "PolyMC", "FjordLauncher"] {
        let data = roaming.join(app);
        let dir = prism_instance_dir(&data, &format!("{}.cfg", app.to_lowercase())).unwrap_or_else(|| data.join("instances"));
        out.extend(children(&dir).filter_map(|d| prism(&d)));
    }
    out.extend(children(&home.join("curseforge").join("minecraft").join("Instances")).filter_map(|d| curseforge(&d)));
    out.extend(modrinth(&roaming.join("ModrinthApp")));
    out.extend(children(&roaming.join("ATLauncher").join("instances")).filter_map(|d| atlauncher(&d)));
    out.extend(children(&roaming.join("gdlauncher_carbon").join("data").join("instances")).filter_map(|d| gdlauncher(&d)));
    out.extend(children(&roaming.join("gdlauncher_next").join("instances")).filter_map(|d| gdlauncher(&d)));
    out
}

/// The instances in a folder the user picked: one instance of any kind, or a
/// folder of them.
pub fn scan_folder(dir: &Path) -> Vec<Found> {
    if let Some(f) = any_kind(dir) {
        return vec![f];
    }
    children(dir).filter_map(|d| any_kind(&d)).collect()
}

fn any_kind(dir: &Path) -> Option<Found> {
    prism(dir).or_else(|| curseforge(dir)).or_else(|| atlauncher(dir)).or_else(|| gdlauncher(dir))
}

fn children(dir: &Path) -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_dir())
}

fn read_json(p: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(p).ok()?).ok()
}

/// Loader names as the other launchers write them, in Kerto's words.
fn loader_name(s: &str) -> Option<&'static str> {
    Some(match s.to_ascii_lowercase().replace(['-', '_', ' ', '.'], "").as_str() {
        "vanilla" | "" => "vanilla",
        "fabric" | "fabricloader" | "netfabricmcfabricloader" => "fabric",
        "quilt" | "quiltloader" | "orgquiltmcquiltloader" => "quilt",
        "forge" | "minecraftforge" | "netminecraftforge" => "forge",
        "neoforge" | "neoforged" | "netneoforged" => "neoforge",
        _ => return None,
    })
}

// ---- Prism Launcher, PolyMC, MultiMC ----

/// Prism's instance folder when its settings move it elsewhere.
fn prism_instance_dir(data: &Path, cfg: &str) -> Option<PathBuf> {
    let text = std::fs::read_to_string(data.join(cfg)).ok()?;
    let dir = ini_value(&text, "InstanceDir")?;
    let p = PathBuf::from(dir);
    Some(if p.is_absolute() { p } else { data.join(p) })
}

fn ini_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        (k.trim() == key).then(|| v.trim().to_string())
    })
}

fn prism(dir: &Path) -> Option<Found> {
    let pack = read_json(&dir.join("mmc-pack.json"))?;
    let cfg = std::fs::read_to_string(dir.join("instance.cfg")).unwrap_or_default();
    let mut found = Found {
        source: "prism".into(),
        name: ini_value(&cfg, "name").unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into()),
        mc_version: String::new(),
        loader: "vanilla".into(),
        loader_version: None,
        game_dir: String::new(),
        memory_mb: (ini_value(&cfg, "OverrideMemory").as_deref() == Some("true"))
            .then(|| ini_value(&cfg, "MaxMemAlloc")?.parse().ok())
            .flatten(),
    };
    for c in pack["components"].as_array()? {
        let (uid, version) = (c["uid"].as_str().unwrap_or_default(), c["version"].as_str().map(str::to_string));
        if uid == "net.minecraft" {
            found.mc_version = version.unwrap_or_default();
        } else if let Some(l) = loader_name(uid).filter(|l| *l != "vanilla") {
            found.loader = l.into();
            found.loader_version = version;
        }
    }
    let game = [".minecraft", "minecraft"].iter().map(|n| dir.join(n)).find(|p| p.is_dir()).unwrap_or_else(|| dir.join(".minecraft"));
    found.game_dir = game.display().to_string();
    (!found.mc_version.is_empty()).then_some(found)
}

// ---- CurseForge ----

fn curseforge(dir: &Path) -> Option<Found> {
    let j = read_json(&dir.join("minecraftinstance.json"))?;
    let base = &j["baseModLoader"];
    let mc = j["gameVersion"].as_str().or(base["minecraftVersion"].as_str())?.to_string();
    let (loader, version) = match base["name"].as_str() {
        // "neoforge-21.1.249", "forge-47.4.0", "fabric-0.16.9-1.21.1"
        Some(name) => {
            let (kind, rest) = name.split_once('-').unwrap_or((name, ""));
            let version = base["forgeVersion"].as_str().filter(|v| !v.is_empty()).unwrap_or(rest);
            let version = version.strip_suffix(&format!("-{mc}")).unwrap_or(version);
            (loader_name(kind)?.to_string(), Some(version.to_string()).filter(|v| !v.is_empty()))
        }
        None => ("vanilla".into(), None),
    };
    Some(Found {
        source: "curseforge".into(),
        name: j["name"].as_str().map(str::to_string).unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into()),
        mc_version: mc,
        loader,
        loader_version: version,
        game_dir: dir.display().to_string(),
        memory_mb: j["allocatedMemory"].as_u64().filter(|m| *m > 0).map(|m| m as u32),
    })
}

// ---- Modrinth App ----

/// Modrinth App keeps its instances in a database next to their folders. A
/// copy of the database is read, so the app may stay open.
fn modrinth(data: &Path) -> Vec<Found> {
    let db = data.join("app.db");
    if !db.exists() {
        return vec![];
    }
    let tmp = std::env::temp_dir().join(format!("kerto-modrinth-{}", std::process::id()));
    let read = || -> Result<Vec<Found>> {
        std::fs::create_dir_all(&tmp)?;
        for f in ["app.db", "app.db-wal", "app.db-shm"] {
            if data.join(f).exists() {
                std::fs::copy(data.join(f), tmp.join(f))?;
            }
        }
        let conn = rusqlite::Connection::open(tmp.join("app.db"))?;
        // the app can be told to keep its files somewhere else
        let root = conn
            .query_row("SELECT custom_dir FROM settings LIMIT 1", [], |r| r.get::<_, Option<String>>(0))
            .ok()
            .flatten()
            .map(PathBuf::from)
            .unwrap_or_else(|| data.to_path_buf());
        let mut q = conn.prepare("SELECT path, name, game_version, mod_loader, mod_loader_version, override_mc_memory_max FROM profiles")?;
        let rows = q.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, Option<i64>>(5)?,
            ))
        })?;
        let mut out = Vec::new();
        for (path, name, mc, loader, version, memory) in rows.flatten() {
            let Some(loader) = loader_name(&loader) else { continue };
            let game = root.join("profiles").join(&path);
            if !game.is_dir() {
                continue;
            }
            out.push(Found {
                source: "modrinth".into(),
                name,
                loader_version: version.map(|v| v.strip_prefix(&format!("{mc}-")).map(str::to_string).unwrap_or(v)).filter(|_| loader != "vanilla"),
                mc_version: mc,
                loader: loader.into(),
                game_dir: game.display().to_string(),
                memory_mb: memory.filter(|m| *m > 0).map(|m| m as u32),
            });
        }
        Ok(out)
    };
    let out = read().unwrap_or_default();
    let _ = std::fs::remove_dir_all(&tmp);
    out
}

// ---- ATLauncher ----

fn atlauncher(dir: &Path) -> Option<Found> {
    let j = read_json(&dir.join("instance.json"))?;
    let launcher = j.get("launcher")?;
    let lv = &launcher["loaderVersion"];
    let (loader, version) = match lv["type"].as_str() {
        Some(t) => (loader_name(t)?.to_string(), lv["version"].as_str().map(str::to_string)),
        None => ("vanilla".into(), None),
    };
    Some(Found {
        source: "atlauncher".into(),
        name: launcher["name"].as_str().map(str::to_string).unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into()),
        mc_version: j["id"].as_str().or(launcher["minecraft"].as_str())?.to_string(),
        loader,
        loader_version: version,
        game_dir: dir.display().to_string(),
        memory_mb: launcher["maximumMemory"].as_u64().map(|m| m as u32),
    })
}

// ---- GDLauncher ----

/// GDLauncher (Carbon): instance.json beside an `instance` folder with the
/// game in it. The older GDLauncher: config.json in the game folder itself.
fn gdlauncher(dir: &Path) -> Option<Found> {
    if let Some(j) = read_json(&dir.join("instance.json")).filter(|j| j.get("game_configuration").is_some()) {
        let std = &j["game_configuration"]["version"]["Standard"];
        let ml = std["modloaders"].as_array().and_then(|a| a.first());
        let (loader, version) = match ml {
            Some(m) => (loader_name(m["type_"].as_str().unwrap_or_default())?.to_string(), m["version"].as_str().map(str::to_string)),
            None => ("vanilla".into(), None),
        };
        let mc = std["release"].as_str()?.to_string();
        return Some(Found {
            source: "gdlauncher".into(),
            name: j["name"].as_str().map(str::to_string).unwrap_or_else(|| dir.file_name().unwrap_or_default().to_string_lossy().into()),
            loader_version: version.map(|v| v.strip_prefix(&format!("{mc}-")).map(str::to_string).unwrap_or(v)),
            mc_version: mc,
            loader,
            game_dir: dir.join("instance").display().to_string(),
            memory_mb: None,
        });
    }
    let j = read_json(&dir.join("config.json"))?;
    let l = j.get("loader")?;
    let mc = l["mcVersion"].as_str()?.to_string();
    Some(Found {
        source: "gdlauncher".into(),
        name: dir.file_name().unwrap_or_default().to_string_lossy().into(),
        loader: loader_name(l["loaderType"].as_str().unwrap_or("vanilla"))?.to_string(),
        loader_version: l["loaderVersion"].as_str().map(|v| v.strip_prefix(&format!("{mc}-")).unwrap_or(v).to_string()),
        mc_version: mc,
        game_dir: dir.display().to_string(),
        memory_mb: None,
    })
}

// ---- copying ----

/// What is not worth taking along: the other launcher's logs and caches.
const SKIP: &[&str] = &["logs", "crash-reports", ".cache", ".fabric", "downloads", "minecraftinstance.json", "instance.json", "mmc-pack.json", "instance.cfg"];

/// Makes a Kerto instance from one of another launcher's, copying its game
/// folder: mods, configs, worlds, packs and options.
pub async fn import(st: &AppState, found: &Found, task: &Task) -> Result<Instance> {
    let from = PathBuf::from(&found.game_dir);
    if !from.is_dir() {
        bail!("IMPORT_NOT_FOUND");
    }
    let loader_version = match (&found.loader_version, found.loader.as_str()) {
        (_, "vanilla") => None,
        (Some(v), "forge") => Some(forge_version(st, &found.mc_version, v).await),
        (v, _) => v.clone(),
    };
    let mut inst = instances::create(st, &found.name, &found.mc_version, &found.loader, loader_version).await?;
    inst.memory_mb = found.memory_mb.filter(|m| *m >= 512);
    instances::save(st, &inst).await?;

    task.stage("import");
    let to = st.paths.game_dir(&inst.id);
    let files = tokio::task::spawn_blocking({
        let from = from.clone();
        move || instances::list_files(&from)
    })
    .await??;
    let files: Vec<String> = files.into_iter().filter(|rel| !SKIP.iter().any(|s| rel == s || rel.starts_with(&format!("{s}/")))).collect();
    let total = files.len() as u64;
    let copy = async {
        for (i, rel) in files.iter().enumerate() {
            let dest = to.join(rel);
            if let Some(parent) = dest.parent() {
                tokio::fs::create_dir_all(parent).await?;
            }
            tokio::fs::copy(from.join(rel), &dest).await.with_context(|| format!("copy {rel}"))?;
            task.progress(i as u64 + 1, total);
        }
        anyhow::Ok(())
    };
    if let Err(e) = copy.await {
        // half an instance is no use: take it away again
        let _ = instances::delete(st, &inst.id).await;
        return Err(e);
    }
    Ok(inst)
}

/// Forge versions as other launchers write them ("10.13.4.1614") in Kerto's
/// words, which keep what Forge's own list has ("10.13.4.1614-1.7.10").
async fn forge_version(st: &AppState, mc: &str, v: &str) -> String {
    let v = v.strip_prefix(&format!("{mc}-")).unwrap_or(v);
    let list = crate::loaders::list(st, "forge", mc).await.unwrap_or_default();
    list.iter()
        .find(|l| l.version == v || l.version.starts_with(&format!("{v}-")))
        .map(|l| l.version.clone())
        .unwrap_or_else(|| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kerto-import-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn reads_prism() {
        let d = temp("prism");
        std::fs::write(d.join("instance.cfg"), "[General]\nname=My Pack\nOverrideMemory=true\nMaxMemAlloc=6144\n").unwrap();
        std::fs::write(
            d.join("mmc-pack.json"),
            r#"{"components":[{"uid":"net.minecraft","version":"1.20.1"},{"uid":"net.fabricmc.intermediary","version":"1.20.1"},{"uid":"net.fabricmc.fabric-loader","version":"0.15.11"}]}"#,
        )
        .unwrap();
        std::fs::create_dir_all(d.join(".minecraft")).unwrap();
        let f = scan_folder(&d);
        assert_eq!(f.len(), 1);
        assert_eq!((f[0].name.as_str(), f[0].mc_version.as_str(), f[0].loader.as_str()), ("My Pack", "1.20.1", "fabric"));
        assert_eq!(f[0].loader_version.as_deref(), Some("0.15.11"));
        assert_eq!(f[0].memory_mb, Some(6144));
        assert!(f[0].game_dir.ends_with(".minecraft"));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn reads_curseforge_in_a_folder_of_them() {
        let d = temp("cf");
        for (dir, base) in [
            ("ATM", r#"{"name":"neoforge-21.1.249","forgeVersion":"21.1.249","minecraftVersion":"1.21.1"}"#),
            ("Fab", r#"{"name":"fabric-0.16.9-1.21.1","minecraftVersion":"1.21.1"}"#),
        ] {
            std::fs::create_dir_all(d.join(dir)).unwrap();
            std::fs::write(d.join(dir).join("minecraftinstance.json"), format!(r#"{{"name":"{dir}","gameVersion":"1.21.1","baseModLoader":{base}}}"#)).unwrap();
        }
        let mut f = scan_folder(&d);
        f.sort_by(|a, b| a.name.cmp(&b.name));
        assert_eq!((f[0].loader.as_str(), f[0].loader_version.as_deref()), ("neoforge", Some("21.1.249")));
        assert_eq!((f[1].loader.as_str(), f[1].loader_version.as_deref()), ("fabric", Some("0.16.9")));
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn reads_atlauncher() {
        let d = temp("atl");
        std::fs::write(d.join("instance.json"), r#"{"id":"1.12.2","launcher":{"name":"RLCraft","loaderVersion":{"type":"Forge","version":"14.23.5.2860"},"maximumMemory":8192}}"#).unwrap();
        let f = scan_folder(&d);
        assert_eq!((f[0].name.as_str(), f[0].mc_version.as_str(), f[0].loader.as_str()), ("RLCraft", "1.12.2", "forge"));
        assert_eq!(f[0].memory_mb, Some(8192));
        std::fs::remove_dir_all(&d).unwrap();
    }
}

#[cfg(test)]
mod live {
    /// Prints what this machine's launchers have; run by hand with --ignored.
    #[test]
    #[ignore]
    fn scan_this_machine() {
        for f in super::scan_known() {
            println!("{f:?}");
        }
    }
}

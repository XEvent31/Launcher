use crate::net::{self, Dl};
use crate::state::AppState;
use crate::util::{lib_key, maven_path, read_json, write_json};
use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const LIBRARIES_URL: &str = "https://libraries.minecraft.net/";
const RESOURCES_URL: &str = "https://resources.download.minecraft.net/";

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct VersionManifest {
    pub latest: Latest,
    pub versions: Vec<ManifestEntry>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Latest {
    pub release: String,
    pub snapshot: String,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub url: String,
    pub release_time: String,
    pub sha1: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct VersionJson {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inherits_from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_class: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minecraft_arguments: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arguments: Option<Arguments>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asset_index: Option<AssetIndexRef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assets: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloads: Option<HashMap<String, FileRef>>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub java_version: Option<JavaVersion>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub logging: Option<Logging>,
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug, Default)]
pub struct Arguments {
    #[serde(default)]
    pub game: Vec<Arg>,
    #[serde(default)]
    pub jvm: Vec<Arg>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum Arg {
    Plain(String),
    Ruled { rules: Vec<Rule>, value: OneOrMany },
}

#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Rule {
    pub action: String,
    pub os: Option<OsRule>,
    pub features: Option<HashMap<String, bool>>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
    pub version: Option<String>,
}

#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Library {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub downloads: Option<LibDownloads>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rules: Option<Vec<Rule>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub natives: Option<HashMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct LibDownloads {
    pub artifact: Option<Artifact>,
    pub classifiers: Option<HashMap<String, Artifact>>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Artifact {
    pub path: Option<String>,
    #[serde(default)]
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct FileRef {
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AssetIndexRef {
    pub id: String,
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct JavaVersion {
    pub component: String,
    pub major_version: u32,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct Logging {
    pub client: Option<LoggingClient>,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct LoggingClient {
    pub argument: String,
    pub file: LogFile,
}
#[derive(Deserialize, Serialize, Clone, Debug)]
pub struct LogFile {
    pub id: String,
    pub url: String,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

#[derive(Default, Clone)]
pub struct Features {
    pub custom_resolution: bool,
}

fn os_name() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    }
}

fn rule_matches(rule: &Rule, feats: &Features) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if name != os_name() {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            let ours = if cfg!(target_arch = "x86") { "x86" } else if cfg!(target_arch = "aarch64") { "arm64" } else { "x86_64" };
            if arch != ours {
                return false;
            }
        }
    }
    if let Some(f) = &rule.features {
        for (k, want) in f {
            let have = match k.as_str() {
                "has_custom_resolution" => feats.custom_resolution,
                _ => false,
            };
            if have != *want {
                return false;
            }
        }
    }
    true
}

pub fn rules_allow(rules: &Option<Vec<Rule>>, feats: &Features) -> bool {
    let Some(rules) = rules else { return true };
    let mut allow = false;
    for r in rules {
        if rule_matches(r, feats) {
            allow = r.action == "allow";
        }
    }
    allow
}

pub async fn manifest(st: &AppState) -> Result<VersionManifest> {
    net::get_json_cached(
        &st.http,
        MANIFEST_URL,
        &st.paths.cache().join("version_manifest_v2.json"),
        Duration::from_secs(600),
    )
    .await
}

/// Reads a version JSON from disk, downloading vanilla ones from Mojang when missing.
pub async fn ensure_version_json(st: &AppState, id: &str) -> Result<VersionJson> {
    let path = st.paths.version_json(id);
    if path.exists() {
        return read_json(&path).await;
    }
    let m = manifest(st).await?;
    let entry = m
        .versions
        .iter()
        .find(|v| v.id == id)
        .ok_or_else(|| anyhow!("version {id} is not installed and not in Mojang's list"))?;
    net::fetch(
        &st.http,
        &Dl { url: entry.url.clone(), path: path.clone(), sha1: entry.sha1.clone(), size: None },
    )
    .await?;
    read_json(&path).await
}

/// Follows `inheritsFrom` and merges into one profile. Returns the merged JSON.
pub async fn resolve(st: &AppState, id: &str) -> Result<VersionJson> {
    let mut chain = vec![ensure_version_json(st, id).await?];
    while let Some(parent) = chain.last().unwrap().inherits_from.clone() {
        if chain.len() > 8 {
            return Err(anyhow!("inheritance loop at {parent}"));
        }
        chain.push(ensure_version_json(st, &parent).await?);
    }
    let mut merged = chain.pop().unwrap();
    while let Some(child) = chain.pop() {
        merged = merge(child, merged);
    }
    Ok(merged)
}

fn merge(child: VersionJson, parent: VersionJson) -> VersionJson {
    // Child libraries first: loaders ship newer copies of shared libraries.
    let mut seen = HashSet::new();
    let mut libraries = Vec::new();
    for lib in child.libraries.into_iter().chain(parent.libraries) {
        if seen.insert(lib_key(&lib.name)) {
            libraries.push(lib);
        }
    }
    let arguments = match (parent.arguments, child.arguments) {
        (Some(mut p), Some(c)) => {
            p.game.extend(c.game);
            p.jvm.extend(c.jvm);
            Some(p)
        }
        (p, c) => c.or(p),
    };
    VersionJson {
        id: child.id,
        inherits_from: None,
        main_class: child.main_class.or(parent.main_class),
        minecraft_arguments: child.minecraft_arguments.or(parent.minecraft_arguments),
        arguments,
        asset_index: child.asset_index.or(parent.asset_index),
        assets: child.assets.or(parent.assets),
        downloads: child.downloads.or(parent.downloads),
        libraries,
        java_version: child.java_version.or(parent.java_version),
        logging: child.logging.or(parent.logging),
        kind: child.kind.or(parent.kind),
    }
}

pub struct LibPlan {
    pub downloads: Vec<Dl>,
    pub classpath: Vec<PathBuf>,
    pub natives: Vec<PathBuf>,
}

pub fn plan_libraries(v: &VersionJson, libdir: &Path, feats: &Features) -> LibPlan {
    let mut plan = LibPlan { downloads: vec![], classpath: vec![], natives: vec![] };
    let mut seen = HashSet::new();
    for lib in &v.libraries {
        if !rules_allow(&lib.rules, feats) {
            continue;
        }
        // Legacy natives: a classifier per OS, extracted before launch.
        if let Some(natives) = &lib.natives {
            if let Some(classifier) = natives.get(os_name()) {
                let classifier = classifier.replace("${arch}", "64");
                if let Some(a) = lib
                    .downloads
                    .as_ref()
                    .and_then(|d| d.classifiers.as_ref())
                    .and_then(|c| c.get(&classifier))
                {
                    let rel = a.path.clone().or_else(|| maven_path(&format!("{}:{}", lib.name, classifier)));
                    if let Some(rel) = rel {
                        let path = libdir.join(rel);
                        plan.downloads.push(Dl { url: a.url.clone(), path: path.clone(), sha1: a.sha1.clone(), size: a.size });
                        plan.natives.push(path);
                    }
                }
            }
            if lib.downloads.as_ref().and_then(|d| d.artifact.as_ref()).is_none() {
                continue;
            }
        }
        if !seen.insert(lib_key(&lib.name)) {
            continue;
        }
        let artifact = lib.downloads.as_ref().and_then(|d| d.artifact.as_ref());
        let (rel, url, sha1, size) = match artifact {
            Some(a) => (
                a.path.clone().or_else(|| maven_path(&lib.name)),
                a.url.clone(),
                a.sha1.clone(),
                a.size,
            ),
            None => {
                let rel = maven_path(&lib.name);
                let base = lib.url.clone().unwrap_or_else(|| LIBRARIES_URL.to_string());
                let base = if base.ends_with('/') { base } else { format!("{base}/") };
                let url = rel.as_ref().map(|r| format!("{base}{r}")).unwrap_or_default();
                (rel, url, lib.sha1.clone(), lib.size)
            }
        };
        let Some(rel) = rel else { continue };
        let path = libdir.join(rel);
        // Libraries a loader installer generates locally have no URL.
        if !url.is_empty() {
            plan.downloads.push(Dl { url, path: path.clone(), sha1, size });
        }
        plan.classpath.push(path);
    }
    plan
}

#[derive(Deserialize, Serialize)]
pub struct AssetIndex {
    pub objects: HashMap<String, AssetObject>,
    #[serde(default)]
    pub r#virtual: bool,
    #[serde(default)]
    pub map_to_resources: bool,
}
#[derive(Deserialize, Serialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: u64,
}

pub struct AssetsInfo {
    pub index_id: String,
    /// Directory for pre-1.7 versions that read loose files.
    pub legacy_dir: Option<PathBuf>,
}

pub async fn ensure_assets(
    st: &AppState,
    v: &VersionJson,
    game_dir: &Path,
    progress: impl Fn(u64, u64),
) -> Result<AssetsInfo> {
    let idx = v.asset_index.as_ref().context("version has no asset index")?;
    let assets = st.paths.assets();
    let index_path = assets.join("indexes").join(format!("{}.json", idx.id));
    net::fetch_all(
        &st.http,
        vec![Dl { url: idx.url.clone(), path: index_path.clone(), sha1: idx.sha1.clone(), size: idx.size }],
        1,
        |_, _| {},
    )
    .await?;
    let index: AssetIndex = read_json(&index_path).await?;
    let objects = assets.join("objects");
    let dls = index
        .objects
        .values()
        .map(|o| {
            let sub = &o.hash[..2];
            Dl {
                url: format!("{RESOURCES_URL}{sub}/{}", o.hash),
                path: objects.join(sub).join(&o.hash),
                sha1: Some(o.hash.clone()),
                size: Some(o.size),
            }
        })
        .collect();
    let conc = st.settings.read().await.concurrency;
    net::fetch_all(&st.http, dls, conc, progress).await?;

    let mut legacy_dir = None;
    if index.r#virtual || index.map_to_resources {
        let target = if index.map_to_resources {
            game_dir.join("resources")
        } else {
            assets.join("virtual").join(&idx.id)
        };
        for (name, o) in &index.objects {
            let dest = target.join(name);
            if dest.exists() {
                continue;
            }
            if let Some(p) = dest.parent() {
                tokio::fs::create_dir_all(p).await?;
            }
            tokio::fs::copy(objects.join(&o.hash[..2]).join(&o.hash), &dest).await?;
        }
        legacy_dir = Some(target);
    }
    Ok(AssetsInfo { index_id: idx.id.clone(), legacy_dir })
}

/// Unpacks legacy native libraries (pre-1.19) into one folder per version.
pub fn extract_natives(jars: &[PathBuf], dest: &Path) -> Result<()> {
    std::fs::create_dir_all(dest)?;
    for jar in jars {
        let file = std::fs::File::open(jar).with_context(|| format!("open {}", jar.display()))?;
        let mut zip = zip::ZipArchive::new(file)?;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let name = entry.name().to_string();
            if entry.is_dir() || name.starts_with("META-INF") {
                continue;
            }
            let Some(rel) = entry.enclosed_name() else { continue };
            let out = dest.join(rel);
            if out.exists() {
                continue;
            }
            if let Some(p) = out.parent() {
                std::fs::create_dir_all(p)?;
            }
            let mut f = std::fs::File::create(&out)?;
            std::io::copy(&mut entry, &mut f)?;
        }
    }
    Ok(())
}

pub async fn write_version_json(st: &AppState, v: &serde_json::Value) -> Result<String> {
    let id = v["id"].as_str().context("profile without id")?.to_string();
    write_json(&st.paths.version_json(&id), v).await?;
    Ok(id)
}

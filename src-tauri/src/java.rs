use crate::net::{self, Dl};
use crate::state::AppState;
use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

const RUNTIMES_URL: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";

#[derive(Deserialize)]
struct RuntimeEntry {
    manifest: Manifest,
    version: RuntimeVersion,
}
#[derive(Deserialize)]
struct Manifest {
    url: String,
}
#[derive(Deserialize)]
struct RuntimeVersion {
    name: String,
}
#[derive(Deserialize)]
struct FileManifest {
    files: HashMap<String, RuntimeFile>,
}
#[derive(Deserialize)]
struct RuntimeFile {
    #[serde(rename = "type")]
    kind: String,
    downloads: Option<RuntimeDownloads>,
}
#[derive(Deserialize)]
struct RuntimeDownloads {
    raw: Raw,
}
#[derive(Deserialize)]
struct Raw {
    url: String,
    sha1: String,
    size: u64,
}

fn platform() -> &'static str {
    if cfg!(all(windows, target_arch = "aarch64")) {
        "windows-arm64"
    } else if cfg!(windows) {
        "windows-x64"
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        "mac-os-arm64"
    } else if cfg!(target_os = "macos") {
        "mac-os"
    } else {
        "linux"
    }
}

fn java_bin(dir: &PathBuf, console: bool) -> PathBuf {
    if cfg!(windows) {
        dir.join("bin").join(if console { "java.exe" } else { "javaw.exe" })
    } else {
        dir.join("bin").join("java")
    }
}

/// Returns the folder of a Mojang-built Java runtime, downloading it if needed.
pub async fn ensure_runtime(
    st: &AppState,
    component: &str,
    progress: impl Fn(u64, u64),
) -> Result<PathBuf> {
    let dir = st.paths.runtimes().join(component);
    let marker = dir.join(".kerto-complete");
    // runtimes downloaded before the rename carry the old marker
    let done = marker.exists() || dir.join(".tezgah-complete").exists();
    if done && java_bin(&dir, true).exists() {
        return Ok(dir);
    }
    let all: HashMap<String, HashMap<String, Vec<RuntimeEntry>>> = net::get_json_cached(
        &st.http,
        RUNTIMES_URL,
        &st.paths.cache().join("java-runtimes.json"),
        Duration::from_secs(3600 * 24),
    )
    .await?;
    let entry = all
        .get(platform())
        .and_then(|p| p.get(component))
        .and_then(|v| v.first())
        .ok_or_else(|| anyhow!("Mojang has no {component} runtime for {}", platform()))?;
    let files: FileManifest = net::get_json(&st.http, &entry.manifest.url).await?;
    let mut dls = Vec::new();
    for (name, f) in &files.files {
        let path = dir.join(name);
        match f.kind.as_str() {
            "directory" => tokio::fs::create_dir_all(&path).await?,
            "file" => {
                if let Some(d) = &f.downloads {
                    dls.push(Dl { url: d.raw.url.clone(), path, sha1: Some(d.raw.sha1.clone()), size: Some(d.raw.size) });
                }
            }
            _ => {}
        }
    }
    let conc = st.settings.read().await.concurrency;
    net::fetch_all(&st.http, dls, conc, progress).await?;
    tokio::fs::write(&marker, &entry.version.name).await?;
    Ok(dir)
}

pub fn console_java(runtime: &PathBuf) -> PathBuf {
    java_bin(runtime, true)
}

pub fn game_java(runtime: &PathBuf) -> PathBuf {
    java_bin(runtime, false)
}

pub async fn runtime_for_version(st: &AppState, v: &crate::mojang::VersionJson, progress: impl Fn(u64, u64)) -> Result<PathBuf> {
    let component = v
        .java_version
        .as_ref()
        .map(|j| j.component.clone())
        .unwrap_or_else(|| "jre-legacy".into());
    ensure_runtime(st, &component, progress)
        .await
        .with_context(|| format!("Java runtime {component}"))
}

use crate::java;
use crate::mojang;
use crate::net::{self, Dl};
use crate::state::AppState;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::io::Read;
use std::time::Duration;

#[derive(Serialize, Clone)]
pub struct LoaderVersion {
    pub version: String,
    pub stable: bool,
}

fn neoforge_prefix(mc: &str) -> String {
    // 1.21.1 -> "21.1.", 1.21 -> "21.0.", 26.1 -> "26.1."
    match mc.strip_prefix("1.") {
        Some(rest) => {
            let mut parts = rest.split('.');
            let major = parts.next().unwrap_or("0");
            let minor = parts.next().unwrap_or("0");
            format!("{major}.{minor}.")
        }
        None => format!("{mc}."),
    }
}

pub async fn list(st: &AppState, loader: &str, mc: &str) -> Result<Vec<LoaderVersion>> {
    let cache = st.paths.cache();
    let day = Duration::from_secs(3600 * 6);
    Ok(match loader {
        "fabric" => {
            let v: Vec<Value> = net::get_json_cached(
                &st.http,
                &format!("https://meta.fabricmc.net/v2/versions/loader/{mc}"),
                &cache.join(format!("fabric-{mc}.json")),
                day,
            )
            .await?;
            v.iter()
                .filter_map(|e| {
                    Some(LoaderVersion {
                        version: e["loader"]["version"].as_str()?.to_string(),
                        stable: e["loader"]["stable"].as_bool().unwrap_or(true),
                    })
                })
                .collect()
        }
        "quilt" => {
            let v: Vec<Value> = net::get_json_cached(
                &st.http,
                &format!("https://meta.quiltmc.org/v3/versions/loader/{mc}"),
                &cache.join(format!("quilt-{mc}.json")),
                day,
            )
            .await?;
            v.iter()
                .filter_map(|e| {
                    let version = e["loader"]["version"].as_str()?.to_string();
                    Some(LoaderVersion { stable: !version.contains('-'), version })
                })
                .collect()
        }
        "forge" => {
            let v: Value = net::get_json_cached(
                &st.http,
                "https://files.minecraftforge.net/net/minecraftforge/forge/maven-metadata.json",
                &cache.join("forge-maven.json"),
                day,
            )
            .await?;
            let prefix = format!("{mc}-");
            v[mc]
                .as_array()
                .map(|a| {
                    a.iter()
                        .rev()
                        .filter_map(|s| s.as_str())
                        .map(|s| LoaderVersion {
                            version: s.strip_prefix(&prefix).unwrap_or(s).to_string(),
                            stable: true,
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
        "neoforge" => {
            let v: Value = net::get_json_cached(
                &st.http,
                "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged/neoforge",
                &cache.join("neoforge-maven.json"),
                day,
            )
            .await?;
            let prefix = neoforge_prefix(mc);
            v["versions"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .rev()
                        .filter_map(|s| s.as_str())
                        .filter(|s| s.starts_with(&prefix))
                        .map(|s| LoaderVersion { version: s.to_string(), stable: !s.contains("beta") && !s.contains("alpha") })
                        .collect()
                })
                .unwrap_or_default()
        }
        _ => vec![],
    })
}

/// Installs a loader profile into the shared versions folder and returns its version id.
pub async fn install(
    st: &AppState,
    loader: &str,
    mc: &str,
    version: &str,
    progress: impl Fn(u64, u64),
) -> Result<String> {
    match loader {
        "fabric" | "quilt" => {
            let url = if loader == "fabric" {
                format!("https://meta.fabricmc.net/v2/versions/loader/{mc}/{version}/profile/json")
            } else {
                format!("https://meta.quiltmc.org/v3/versions/loader/{mc}/{version}/profile/json")
            };
            let profile: Value = net::get_json(&st.http, &url).await?;
            mojang::write_version_json(st, &profile).await
        }
        "forge" | "neoforge" => install_with_installer(st, loader, mc, version, progress).await,
        other => bail!("unknown loader {other}"),
    }
}

async fn install_with_installer(
    st: &AppState,
    loader: &str,
    mc: &str,
    version: &str,
    progress: impl Fn(u64, u64),
) -> Result<String> {
    let (url, flag) = if loader == "forge" {
        let full = format!("{mc}-{version}");
        (
            format!("https://maven.minecraftforge.net/net/minecraftforge/forge/{full}/forge-{full}-installer.jar"),
            "--installClient",
        )
    } else {
        (
            format!("https://maven.neoforged.net/releases/net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar"),
            "--install-client",
        )
    };
    let installer = st.paths.cache().join("installers").join(url.rsplit('/').next().unwrap());
    net::fetch_all(&st.http, vec![Dl { url, path: installer.clone(), sha1: None, size: None }], 1, |_, _| {}).await?;

    // The profile id lives in the installer's version.json.
    let id = {
        let file = std::fs::File::open(&installer)?;
        let mut zip = zip::ZipArchive::new(file)?;
        let mut s = String::new();
        zip.by_name("version.json")
            .context("installer has no version.json (versions before 1.13 are not supported)")?
            .read_to_string(&mut s)?;
        let v: Value = serde_json::from_str(&s)?;
        v["id"].as_str().context("version.json without id")?.to_string()
    };
    if st.paths.version_json(&id).exists() {
        return Ok(id);
    }

    // The installer expects a launcher folder with a profiles file.
    let root = &st.paths.root;
    let profiles = root.join("launcher_profiles.json");
    if !profiles.exists() {
        tokio::fs::write(&profiles, br#"{"profiles":{}}"#).await?;
    }
    let vanilla = mojang::ensure_version_json(st, mc).await?;
    if let Some(client) = vanilla.downloads.as_ref().and_then(|d| d.get("client")) {
        net::fetch_all(
            &st.http,
            vec![Dl { url: client.url.clone(), path: st.paths.version_jar(mc), sha1: client.sha1.clone(), size: client.size }],
            1,
            |_, _| {},
        )
        .await?;
    }
    let runtime = java::runtime_for_version(st, &vanilla, &progress).await?;
    // The installer reports nothing we can measure: show an indeterminate bar.
    progress(0, 0);

    let mut cmd = tokio::process::Command::new(java::console_java(&runtime));
    cmd.arg("-jar").arg(&installer).arg(flag).arg(root).current_dir(st.paths.cache());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    let out = cmd.output().await.context("run installer")?;
    if !out.status.success() || !st.paths.version_json(&id).exists() {
        let log = String::from_utf8_lossy(&out.stdout);
        let tail: Vec<&str> = log.lines().rev().take(12).collect();
        bail!(
            "{loader} installer failed:\n{}",
            tail.into_iter().rev().collect::<Vec<_>>().join("\n")
        );
    }
    Ok(id)
}

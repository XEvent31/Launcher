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

/// Whether a Minecraft version is 1.7 or later (snapshots and the new
/// 26.x numbers count as later).
fn forge_era(mc: &str) -> bool {
    match mc.strip_prefix("1.") {
        Some(rest) => rest.split(['.', '-']).next().and_then(|m| m.parse::<u32>().ok()).is_none_or(|m| m >= 7),
        None => true,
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
        // Forge before 1.7 came without an installer that still works
        "forge" if !forge_era(mc) => vec![],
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
    if !crate::util::plain_name(mc) || !crate::util::plain_name(version) {
        bail!("invalid version");
    }
    // The installer runs as a program, so it has to be the one the maven
    // published: its .sha1 comes from the same maven, over HTTPS, and is
    // checked on the download and on a copy already in the cache.
    let sha1 = st
        .http
        .get(format!("{url}.sha1"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?
        .split_whitespace()
        .next()
        .filter(|h| h.len() == 40 && h.chars().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .context("the loader's maven gave no checksum for its installer")?;
    let installer = st.paths.cache().join("installers").join(url.rsplit('/').next().unwrap());
    if installer.exists() {
        let cached = installer.clone();
        let ok = tokio::task::spawn_blocking(move || net::file_sha1(&cached)).await?.is_some_and(|h| h.eq_ignore_ascii_case(&sha1));
        if !ok {
            tokio::fs::remove_file(&installer).await?;
        }
    }
    net::fetch_all(&st.http, vec![Dl { url, path: installer.clone(), sha1: Some(sha1), size: None }], 1, |_, _| {}).await?;

    // The profile id lives in the installer's version.json. Installers from
    // before 1.13 (and early 1.12.2 builds) have none: their profile sits in
    // install_profile.json, and nothing has to run.
    let modern_id = {
        let file = std::fs::File::open(&installer)?;
        let mut zip = zip::ZipArchive::new(file)?;
        let mut s = String::new();
        let found = match zip.by_name("version.json") {
            Ok(mut f) => {
                f.read_to_string(&mut s)?;
                true
            }
            Err(_) => false,
        };
        if found {
            let v: Value = serde_json::from_str(&s)?;
            Some(v["id"].as_str().context("version.json without id")?.to_string())
        } else {
            None
        }
    };
    let Some(id) = modern_id else {
        let (installer, libraries) = (installer.clone(), st.paths.libraries());
        let profile = tokio::task::spawn_blocking(move || legacy_profile(&installer, &libraries)).await??;
        return mojang::write_version_json(st, &profile).await;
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

/// The launch profile of an old Forge installer (1.12.2 and earlier, before
/// installers carried a version.json): the `versionInfo` of its
/// install_profile.json, with Forge's own jar taken out of the installer into
/// the libraries folder, where no server has it. Every library listed is kept,
/// as the official launcher did: the clientreq and serverreq marks were for the
/// installer, and launchwrapper itself is marked for servers only.
fn legacy_profile(installer: &std::path::Path, libraries: &std::path::Path) -> Result<Value> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(installer)?)?;
    let mut s = String::new();
    zip.by_name("install_profile.json")
        .context("installer has neither version.json nor install_profile.json")?
        .read_to_string(&mut s)?;
    let profile: Value = serde_json::from_str(&s)?;
    let install = &profile["install"];
    let mut info = profile["versionInfo"].clone();
    info["id"].as_str().context("install profile without versionInfo.id")?;

    let coords = install["path"].as_str().context("install profile without install.path")?;
    let file = install["filePath"].as_str().context("install profile without install.filePath")?;
    let rel = crate::util::maven_path(coords).context("bad Forge coordinates")?;
    let dest = libraries.join(rel);
    if !dest.exists() {
        std::fs::create_dir_all(dest.parent().context("library path")?)?;
        let tmp = dest.with_extension("jar.part");
        std::io::copy(&mut zip.by_name(file).context("Forge jar missing from installer")?, &mut std::fs::File::create(&tmp)?)?;
        std::fs::rename(&tmp, &dest)?;
    }

    if let Some(libs) = info["libraries"].as_array_mut() {
        for lib in libs {
            let Some(obj) = lib.as_object_mut() else { continue };
            for k in ["checksums", "clientreq", "serverreq", "comment"] {
                obj.remove(k);
            }
            // the old maven address moved; without one, Mojang's library server has it
            if let Some(url) = obj.get("url").and_then(Value::as_str) {
                if url.contains("files.minecraftforge.net") {
                    obj.insert("url".into(), Value::from("https://maven.minecraftforge.net/"));
                }
            }
        }
    }
    Ok(info)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn forge_from_1_7() {
        assert!(forge_era("1.7.10") && forge_era("1.12.2") && forge_era("1.21.1") && forge_era("26.1"));
        assert!(!forge_era("1.6.4") && !forge_era("1.5.2"));
    }

    #[test]
    fn old_forge_installer_profile() {
        let dir = std::env::temp_dir().join(format!("kerto-legacy-forge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let installer = dir.join("installer.jar");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&installer).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("install_profile.json", opts).unwrap();
            z.write_all(br#"{"install":{"path":"net.minecraftforge:forge:1.7.10-10.13.4.1614-1.7.10","filePath":"forge-universal.jar"},
                "versionInfo":{"id":"1.7.10-Forge10.13.4.1614-1.7.10","inheritsFrom":"1.7.10","mainClass":"net.minecraft.launchwrapper.Launch",
                "libraries":[{"name":"net.minecraft:launchwrapper:1.12","serverreq":true},
                             {"name":"org.scala-lang:scala-library:2.11.1","url":"http://files.minecraftforge.net/maven/","checksums":["a"],"clientreq":true}]}}"#).unwrap();
            z.start_file("forge-universal.jar", opts).unwrap();
            z.write_all(b"forge").unwrap();
            z.finish().unwrap();
        }
        let libs = dir.join("libraries");
        let v = legacy_profile(&installer, &libs).unwrap();
        assert_eq!(v["id"], "1.7.10-Forge10.13.4.1614-1.7.10");
        assert_eq!(v["libraries"][0], serde_json::json!({"name": "net.minecraft:launchwrapper:1.12"}));
        assert_eq!(v["libraries"][1]["url"], "https://maven.minecraftforge.net/");
        assert!(v["libraries"][1].get("checksums").is_none());
        let jar = libs.join("net/minecraftforge/forge/1.7.10-10.13.4.1614-1.7.10/forge-1.7.10-10.13.4.1614-1.7.10.jar");
        assert_eq!(std::fs::read(jar).unwrap(), b"forge");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

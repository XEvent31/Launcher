use anyhow::{Context, Result};
use md5::{Digest, Md5};
use serde::{de::DeserializeOwned, Serialize};
use std::path::Path;

pub async fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let bytes = tokio::fs::read(path)
        .await
        .with_context(|| format!("read {}", path.display()))?;
    serde_json::from_slice(&bytes).with_context(|| format!("parse {}", path.display()))
}

/// Writes through a temp file so a crash never leaves half a JSON behind.
pub async fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    write_atomic(path, &serde_json::to_vec_pretty(value)?).await
}

/// Writes a file through a temp file of its own, so writers running at the
/// same time never share one, and readers never see half a file.
pub async fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let tmp = path.with_file_name(format!("{name}.{}-{n}.tmp", std::process::id()));
    tokio::fs::write(&tmp, bytes).await?;
    // Windows refuses to replace a file another process holds open: try again once
    if tokio::fs::rename(&tmp, path).await.is_err() {
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        if let Err(e) = tokio::fs::rename(&tmp, path).await {
            let _ = tokio::fs::remove_file(&tmp).await;
            return Err(e.into());
        }
    }
    Ok(())
}

/// `group:artifact:version[:classifier][@ext]` -> relative maven path
pub fn maven_path(name: &str) -> Option<String> {
    let (coords, ext) = match name.split_once('@') {
        Some((c, e)) => (c, e),
        None => (name, "jar"),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 {
        return None;
    }
    let group = parts[0].replace('.', "/");
    let (artifact, version) = (parts[1], parts[2]);
    let classifier = parts.get(3).map(|c| format!("-{c}")).unwrap_or_default();
    Some(format!(
        "{group}/{artifact}/{version}/{artifact}-{version}{classifier}.{ext}"
    ))
}

/// Identity of a library without its version, used to drop duplicates.
pub fn lib_key(name: &str) -> String {
    let coords = name.split('@').next().unwrap_or(name);
    let parts: Vec<&str> = coords.split(':').collect();
    match parts.len() {
        0..=2 => coords.to_string(),
        3 => format!("{}:{}", parts[0], parts[1]),
        _ => format!("{}:{}:{}", parts[0], parts[1], parts[3]),
    }
}

/// Same UUID the vanilla server gives an offline player (Java's nameUUIDFromBytes).
pub fn offline_uuid(name: &str) -> String {
    let digest = Md5::digest(format!("OfflinePlayer:{name}").as_bytes());
    let mut b: [u8; 16] = digest.into();
    b[6] = (b[6] & 0x0f) | 0x30;
    b[8] = (b[8] & 0x3f) | 0x80;
    uuid::Uuid::from_bytes(b).simple().to_string()
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        // keep Turkish names readable in folder names: "Kopyası" -> "kopyasi"
        let c = match c {
            'ı' | 'İ' => 'i',
            'ş' | 'Ş' => 's',
            'ğ' | 'Ğ' => 'g',
            'ü' | 'Ü' => 'u',
            'ö' | 'Ö' => 'o',
            'ç' | 'Ç' => 'c',
            other => other,
        };
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() { "instance".into() } else { out.chars().take(32).collect() }
}

/// A single file or folder name that stays where it is joined: no separators,
/// no "." or "..", no drive ("C:") and no ":" (an NTFS stream), no NUL.
/// Names from the interface, a modpack or an API go through this before they
/// touch the disk.
pub fn plain_name(name: &str) -> bool {
    use std::path::Component;
    let mut parts = Path::new(name).components();
    matches!((parts.next(), parts.next()), (Some(Component::Normal(_)), None))
        && !name.contains(['/', '\\', ':', '\0'])
        && name != "."
        && name != ".."
}

pub fn err<E: std::fmt::Display>(e: E) -> String {
    format!("{e:#}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offline_uuid_matches_java() {
        // Verified against UUID.nameUUIDFromBytes("OfflinePlayer:Notch")
        assert_eq!(offline_uuid("Notch"), "b50ad385829d3141a2167e7d7539ba7f");
    }
    #[test]
    fn maven() {
        assert_eq!(
            maven_path("org.lwjgl:lwjgl:3.3.3:natives-windows").unwrap(),
            "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar"
        );
        assert_eq!(slug("Fabric Test kopyası"), "fabric-test-kopyasi");
        assert_eq!(lib_key("org.lwjgl:lwjgl:3.3.3:natives-windows"), "org.lwjgl:lwjgl:natives-windows");
    }

    #[test]
    fn plain_names() {
        for ok in ["my-pack", "Sodium 0.5.jar", "a..b.zip", "New World", "mod.jar.disabled"] {
            assert!(plain_name(ok), "{ok}");
        }
        for bad in ["", ".", "..", "../x", "x/..", "a/b", "a\\b", "C:", "C:x", "file:stream", "/abs", r"\\srv\share", "x\0"] {
            assert!(!plain_name(bad), "{bad:?}");
        }
    }
}

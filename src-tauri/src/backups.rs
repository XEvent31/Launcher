//! World backups: each one a zip of a world folder, kept in the instance's own
//! `backups/<world folder>/` so they go with it when it is deleted. Backups made
//! when the game closes are "auto" and only the newest few are kept; the ones
//! the user makes, and the copy taken before a restore, are kept until deleted.

use crate::paths::Paths;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// How many automatic backups of one world are kept.
const AUTO_KEEP: usize = 5;

#[derive(Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Manual,
    Auto,
    /// the world as it was, taken just before a backup was restored over it
    Restore,
}

impl Kind {
    fn suffix(self) -> &'static str {
        match self {
            Kind::Manual => "",
            Kind::Auto => "-auto",
            Kind::Restore => "-restore",
        }
    }
    fn of(file: &str) -> Self {
        let stem = file.trim_end_matches(".zip");
        if stem.ends_with("-auto") {
            Kind::Auto
        } else if stem.ends_with("-restore") {
            Kind::Restore
        } else {
            Kind::Manual
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    /// the world's folder under saves/
    pub world: String,
    pub file: String,
    pub created: i64,
    pub size: u64,
    pub kind: Kind,
}

fn safe(name: &str) -> Result<()> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains("..") {
        bail!("invalid file name");
    }
    Ok(())
}

fn root(paths: &Paths, id: &str) -> PathBuf {
    paths.instance_dir(id).join("backups")
}

fn saves(paths: &Paths, id: &str) -> PathBuf {
    paths.game_dir(id).join("saves")
}

fn modified_ms(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Every file under `dir`, relative with forward slashes, without the lock the game holds.
fn files_of(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if let Ok(rel) = p.strip_prefix(dir) {
                let rel = rel.to_string_lossy().replace('\\', "/");
                if rel != "session.lock" {
                    out.push(rel);
                }
            }
        }
    }
    out
}

fn write_zip(world: &Path, out: &Path, progress: &dyn Fn(u64, u64)) -> Result<()> {
    let files = files_of(world);
    let total = files.len() as u64;
    let tmp = out.with_extension("zip.part");
    let result = (|| -> Result<()> {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&tmp)?);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated)
            .large_file(true);
        let mut buf = Vec::new();
        for (i, rel) in files.iter().enumerate() {
            buf.clear();
            std::fs::File::open(world.join(rel))
                .and_then(|mut f| f.read_to_end(&mut buf))
                .with_context(|| format!("read {rel}"))?;
            zip.start_file(rel.as_str(), opts)?;
            zip.write_all(&buf)?;
            progress(i as u64 + 1, total);
        }
        zip.finish()?;
        Ok(())
    })();
    match result {
        Ok(()) => Ok(std::fs::rename(&tmp, out)?),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Zips one world. Blocking; call from spawn_blocking.
fn backup_blocking(paths: &Paths, id: &str, folder: &str, kind: Kind, progress: &dyn Fn(u64, u64)) -> Result<Backup> {
    safe(folder)?;
    let world = saves(paths, id).join(folder);
    if !world.join("level.dat").exists() {
        bail!("NO_WORLD");
    }
    let dir = root(paths, id).join(folder);
    std::fs::create_dir_all(&dir)?;
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let mut file = format!("{stamp}{}.zip", kind.suffix());
    // two backups in the same second
    let mut n = 2;
    while dir.join(&file).exists() {
        file = format!("{stamp}_{n}{}.zip", kind.suffix());
        n += 1;
    }
    let out = dir.join(&file);
    write_zip(&world, &out, progress)?;
    Ok(Backup {
        world: folder.to_string(),
        size: std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0),
        created: modified_ms(&out),
        file,
        kind,
    })
}

pub fn backup(paths: &Paths, id: &str, folder: &str, progress: &dyn Fn(u64, u64)) -> Result<Backup> {
    backup_blocking(paths, id, folder, Kind::Manual, progress)
}

pub fn list(paths: &Paths, id: &str) -> Vec<Backup> {
    let mut out = Vec::new();
    let Ok(worlds) = std::fs::read_dir(root(paths, id)) else { return out };
    for w in worlds.flatten() {
        let world = w.file_name().to_string_lossy().to_string();
        let Ok(files) = std::fs::read_dir(w.path()) else { continue };
        for f in files.flatten() {
            let file = f.file_name().to_string_lossy().to_string();
            if !file.ends_with(".zip") {
                continue;
            }
            out.push(Backup {
                world: world.clone(),
                created: modified_ms(&f.path()),
                size: f.metadata().map(|m| m.len()).unwrap_or(0),
                kind: Kind::of(&file),
                file,
            });
        }
    }
    out.sort_by_key(|b| std::cmp::Reverse(b.created));
    out
}

pub fn delete(paths: &Paths, id: &str, world: &str, file: &str) -> Result<()> {
    safe(world)?;
    safe(file)?;
    let dir = root(paths, id).join(world);
    std::fs::remove_file(dir.join(file))?;
    // the world's folder goes with its last backup
    let _ = std::fs::remove_dir(&dir);
    Ok(())
}

/// Puts a backup back in place of the world. The world as it is now is backed up
/// first, so a restore can itself be undone. Blocking.
pub fn restore(paths: &Paths, id: &str, world: &str, file: &str, progress: &dyn Fn(u64, u64)) -> Result<()> {
    safe(world)?;
    safe(file)?;
    let zip_path = root(paths, id).join(world).join(file);
    let mut zip = zip::ZipArchive::new(std::fs::File::open(&zip_path).context("NO_BACKUP")?)?;
    let saves = saves(paths, id);
    let target = saves.join(world);
    let tmp = saves.join(format!(".{world}.restoring"));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;
    let total = zip.len() as u64;
    let unpacked = (|| -> Result<()> {
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            let Some(rel) = entry.enclosed_name() else { continue };
            let dest = tmp.join(rel);
            if entry.is_dir() {
                std::fs::create_dir_all(&dest)?;
            } else {
                if let Some(p) = dest.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::io::copy(&mut entry, &mut std::fs::File::create(&dest)?)?;
            }
            progress(i as u64 + 1, total);
        }
        if !tmp.join("level.dat").exists() {
            bail!("WORLD_INVALID");
        }
        Ok(())
    })();
    if let Err(e) = unpacked {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e);
    }
    if target.join("level.dat").exists() {
        backup_blocking(paths, id, world, Kind::Restore, &|_, _| {})?;
    }
    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    std::fs::rename(&tmp, &target)?;
    Ok(())
}

/// The worlds whose level.dat was written after `since_ms`: the ones played in a session.
pub fn played(paths: &Paths, id: &str, since_ms: i64) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(saves(paths, id)) else { return vec![] };
    rd.flatten()
        .filter(|e| modified_ms(&e.path().join("level.dat")) >= since_ms)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .filter(|f| !f.starts_with('.'))
        .collect()
}

/// After the game closes: backs up each world played in the session, then drops
/// the oldest automatic backups past AUTO_KEEP. Blocking.
pub fn auto_backup(paths: &Paths, id: &str, played: &[String], progress: &dyn Fn(u64, u64)) -> Result<()> {
    let n = played.len() as u64;
    for (i, folder) in played.iter().enumerate() {
        let i = i as u64;
        backup_blocking(paths, id, folder, Kind::Auto, &|d, t| progress(i * t.max(1) + d, n * t.max(1)))?;
        let autos = list(paths, id).into_iter().filter(|b| &b.world == folder && b.kind == Kind::Auto);
        // list() is newest first
        for old in autos.skip(AUTO_KEEP) {
            let _ = std::fs::remove_file(root(paths, id).join(folder).join(&old.file));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_restore_and_prune() {
        let root = std::env::temp_dir().join(format!("kerto-backup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths { root: root.clone() };
        let world = paths.game_dir("inst").join("saves").join("World 1");
        std::fs::create_dir_all(world.join("region")).unwrap();
        std::fs::write(world.join("level.dat"), b"one").unwrap();
        std::fs::write(world.join("region").join("r.0.0.mca"), b"blocks").unwrap();
        std::fs::write(world.join("session.lock"), b"x").unwrap();

        let b = backup(&paths, "inst", "World 1", &|_, _| {}).unwrap();
        assert_eq!(list(&paths, "inst").len(), 1);

        // the world changes, then the backup is put back
        std::fs::write(world.join("level.dat"), b"two").unwrap();
        std::fs::write(world.join("new.txt"), b"later").unwrap();
        restore(&paths, "inst", "World 1", &b.file, &|_, _| {}).unwrap();
        assert_eq!(std::fs::read(world.join("level.dat")).unwrap(), b"one");
        assert_eq!(std::fs::read(world.join("region").join("r.0.0.mca")).unwrap(), b"blocks");
        assert!(!world.join("new.txt").exists());
        assert!(!world.join("session.lock").exists());
        // the world as it was before the restore was kept
        assert!(list(&paths, "inst").iter().any(|x| x.kind == Kind::Restore));

        // only the newest automatic backups are kept
        let played = played(&paths, "inst", 0);
        assert_eq!(played, vec!["World 1".to_string()]);
        for _ in 0..AUTO_KEEP + 2 {
            auto_backup(&paths, "inst", &played, &|_, _| {}).unwrap();
        }
        let all = list(&paths, "inst");
        assert_eq!(all.iter().filter(|x| x.kind == Kind::Auto).count(), AUTO_KEEP);
        assert_eq!(all.iter().filter(|x| x.kind == Kind::Manual).count(), 1);

        assert!(restore(&paths, "inst", "../x", "a.zip", &|_, _| {}).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}

//! Files whose authors keep them off other apps. CurseForge gives no download
//! link for them, so the user downloads each one on CurseForge's site and the
//! launcher takes it from the downloads folder, as Prism Launcher does. A file
//! counts only when its size and SHA-1 match what CurseForge says it is.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, SystemTime};
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, oneshot};

/// One file the user is asked to download.
#[derive(Clone)]
pub struct Want {
    pub file_id: u64,
    /// the project's name, as the list shows it
    pub project: String,
    pub file_name: String,
    /// the file's download page on CurseForge
    pub page: Option<String>,
    pub size: Option<u64>,
    pub sha1: Option<String>,
    /// nothing can go on without it (the world itself)
    pub required: bool,
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct FileView {
    file_id: u64,
    project: String,
    file_name: String,
    page: Option<String>,
    required: bool,
    found: bool,
}

/// What the interface shows, sent again whenever a file turns up.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Request {
    id: String,
    title: String,
    /// the folder being watched, empty when the system has none
    folder: String,
    files: Vec<FileView>,
    /// the request is over: found, gone on without, or cancelled
    done: bool,
}

pub enum Action {
    /// go on with the files found so far
    Continue,
    Cancel,
    /// a file the user picked by hand; answers whether it was the right one
    Pick(u64, PathBuf, oneshot::Sender<bool>),
}

static OPEN: LazyLock<Mutex<HashMap<String, mpsc::UnboundedSender<Action>>>> = LazyLock::new(Default::default);

/// Passes the user's choice to a waiting request; false when it is gone.
pub fn act(id: &str, action: Action) -> bool {
    OPEN.lock().unwrap().get(id).is_some_and(|tx| tx.send(action).is_ok())
}

/// Takes the request off the list and tells the interface it is over, however
/// `obtain` ends.
struct Open {
    app: AppHandle,
    req: Request,
}

impl Drop for Open {
    fn drop(&mut self) {
        OPEN.lock().unwrap().remove(&self.req.id);
        self.req.done = true;
        let _ = self.app.emit("manual-download", &self.req);
    }
}

/// Asks the user to download these files on CurseForge and waits for them in
/// the downloads folder. Each one found is copied into `into`; the result maps
/// file ids to those copies. Files still missing when the user goes on are
/// left out. Cancelling fails with DOWNLOAD_CANCELLED.
pub async fn obtain(app: &AppHandle, title: &str, wants: Vec<Want>, into: &Path) -> Result<HashMap<u64, PathBuf>> {
    tokio::fs::create_dir_all(into).await?;
    let folder = dirs::download_dir();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let id = uuid::Uuid::new_v4().simple().to_string();
    OPEN.lock().unwrap().insert(id.clone(), tx);
    let mut open = Open {
        app: app.clone(),
        req: Request {
            id,
            title: title.to_string(),
            folder: folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default(),
            files: wants
                .iter()
                .map(|w| FileView {
                    file_id: w.file_id,
                    project: w.project.clone(),
                    file_name: w.file_name.clone(),
                    page: w.page.clone(),
                    required: w.required,
                    found: false,
                })
                .collect(),
            done: false,
        },
    };

    let mut found: HashMap<u64, PathBuf> = HashMap::new();
    let mut hashes = HashCache::default();
    // a copy left from an earlier try counts
    for w in &wants {
        let copy = copy_path(into, w);
        let (w2, c2) = (w.clone(), copy.clone());
        if tokio::task::spawn_blocking(move || verify(&c2, &w2)).await.unwrap_or(false) {
            found.insert(w.file_id, copy);
        }
    }

    loop {
        // look in the downloads folder for the ones still missing
        let missing: Vec<Want> = wants.iter().filter(|w| !found.contains_key(&w.file_id)).cloned().collect();
        if let (Some(dir), false) = (&folder, missing.is_empty()) {
            let (dir, into2) = (dir.clone(), into.to_path_buf());
            let (cache, got) = tokio::task::spawn_blocking(move || scan(&dir, &missing, &into2, hashes))
                .await
                .context("scan")?;
            hashes = cache;
            found.extend(got);
        }
        for f in &mut open.req.files {
            f.found = found.contains_key(&f.file_id);
        }
        let _ = app.emit("manual-download", &open.req);
        if found.len() == wants.len() {
            return Ok(found);
        }

        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
            action = rx.recv() => match action {
                Some(Action::Continue) => {
                    if wants.iter().any(|w| w.required && !found.contains_key(&w.file_id)) {
                        bail!("DOWNLOAD_CANCELLED");
                    }
                    return Ok(found);
                }
                Some(Action::Cancel) | None => bail!("DOWNLOAD_CANCELLED"),
                Some(Action::Pick(file_id, path, reply)) => {
                    let mut ok = false;
                    if let Some(w) = wants.iter().find(|w| w.file_id == file_id) {
                        let (w2, copy) = (w.clone(), copy_path(into, w));
                        let c2 = copy.clone();
                        ok = tokio::task::spawn_blocking(move || verify(&path, &w2) && std::fs::copy(&path, &c2).is_ok())
                            .await
                            .unwrap_or(false);
                        if ok {
                            found.insert(file_id, copy);
                        }
                    }
                    let _ = reply.send(ok);
                }
            }
        }
    }
}

fn copy_path(into: &Path, w: &Want) -> PathBuf {
    into.join(format!("{}-{}", w.file_id, w.file_name))
}

/// SHA-1 of files already read, by path, length and modification time, so a
/// large downloads folder is not read again every second.
#[derive(Default)]
struct HashCache(HashMap<(PathBuf, u64, SystemTime), String>);

impl HashCache {
    fn get(&mut self, path: &Path, len: u64, modified: SystemTime) -> Option<String> {
        let key = (path.to_path_buf(), len, modified);
        if let Some(h) = self.0.get(&key) {
            return Some(h.clone());
        }
        let h = sha1_file(path)?;
        self.0.insert(key, h.clone());
        Some(h)
    }
}

/// Finds wanted files among the downloads and copies each one into `into`.
/// Files still being written by the browser (.crdownload, .part) do not match
/// in size, so they are passed over until they are done.
fn scan(dir: &Path, wants: &[Want], into: &Path, mut hashes: HashCache) -> (HashCache, HashMap<u64, PathBuf>) {
    let mut got = HashMap::new();
    let Ok(rd) = std::fs::read_dir(dir) else { return (hashes, got) };
    let files: Vec<(PathBuf, String, u64, SystemTime)> = rd
        .flatten()
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            meta.is_file().then(|| {
                (e.path(), e.file_name().to_string_lossy().to_string(), meta.len(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH))
            })
        })
        .collect();
    for w in wants {
        let hit = files.iter().find(|(path, name, len, modified)| match (&w.size, &w.sha1) {
            (Some(size), Some(sha1)) => len == size && hashes.get(path, *len, *modified).is_some_and(|h| h.eq_ignore_ascii_case(sha1)),
            (None, Some(sha1)) => name_matches(name, &w.file_name) && hashes.get(path, *len, *modified).is_some_and(|h| h.eq_ignore_ascii_case(sha1)),
            (Some(size), None) => len == size && name_matches(name, &w.file_name),
            (None, None) => name_matches(name, &w.file_name) && *len > 0,
        });
        if let Some((path, ..)) = hit {
            let copy = copy_path(into, w);
            if std::fs::copy(path, &copy).is_ok() {
                got.insert(w.file_id, copy);
            }
        }
    }
    (hashes, got)
}

/// The name CurseForge gives a file, as a browser may have saved it: spaces
/// as + or _, and " (1)" added when the name was taken.
fn name_matches(saved: &str, wanted: &str) -> bool {
    let norm = |s: &str| s.to_lowercase().replace(['+', '_'], " ");
    let (saved, wanted) = (norm(saved), norm(wanted));
    if saved == wanted {
        return true;
    }
    let (stem, ext) = match wanted.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (wanted.clone(), String::new()),
    };
    saved
        .strip_prefix(&stem)
        .and_then(|rest| rest.strip_suffix(&ext))
        .and_then(|mid| mid.strip_prefix(" (")?.strip_suffix(')'))
        .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Whether a file is the one wanted, by size and SHA-1 where CurseForge gave them.
fn verify(path: &Path, w: &Want) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return false };
    if !meta.is_file() || meta.len() == 0 || w.size.is_some_and(|s| s != meta.len()) {
        return false;
    }
    match &w.sha1 {
        Some(sha1) => sha1_file(path).is_some_and(|h| h.eq_ignore_ascii_case(sha1)),
        None => true,
    }
}

fn sha1_file(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex::encode(hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_names() {
        assert!(name_matches("Skyblock World.zip", "Skyblock World.zip"));
        assert!(name_matches("Skyblock+World.zip", "Skyblock World.zip"));
        assert!(name_matches("skyblock_world (2).zip", "Skyblock World.zip"));
        assert!(!name_matches("Skyblock World (x).zip", "Skyblock World.zip"));
        assert!(!name_matches("Other.zip", "Skyblock World.zip"));
        assert!(!name_matches("Skyblock World.zip.crdownload", "Skyblock World.zip"));
    }

    #[test]
    fn finds_by_size_and_hash_under_any_name() {
        let dir = std::env::temp_dir().join(format!("tezgah-manual-{}", uuid::Uuid::new_v4().simple()));
        let (downloads, into) = (dir.join("dl"), dir.join("into"));
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&into).unwrap();
        std::fs::write(downloads.join("renamed by browser.zip"), b"world bytes").unwrap();
        std::fs::write(downloads.join("same size.zip"), b"other bytes").unwrap();
        let want = Want {
            file_id: 7,
            project: "W".into(),
            file_name: "World.zip".into(),
            page: None,
            size: Some(11),
            sha1: Some(hex::encode(Sha1::digest(b"world bytes"))),
            required: true,
        };
        let (_, got) = scan(&downloads, std::slice::from_ref(&want), &into, HashCache::default());
        let copy = got.get(&7).expect("found");
        assert_eq!(std::fs::read(copy).unwrap(), b"world bytes");
        assert!(verify(copy, &want));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

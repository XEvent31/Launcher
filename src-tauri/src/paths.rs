use std::path::PathBuf;

#[derive(Clone)]
pub struct Paths {
    pub root: PathBuf,
}

/// The app's name, which names its data folder.
const NAME: &str = "Kerto";
/// The name the app had before, whose data folder is taken over once.
const OLD_NAME: &str = "Tezgah";
/// The bundle identifiers, which name the webview's folder (saved selection, sign-in cookies).
const IDENTIFIER: &str = "app.kerto.launcher";
const OLD_IDENTIFIER: &str = "app.tezgah.launcher";

impl Paths {
    pub fn new() -> Self {
        let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        let root = base.join(NAME);
        let old = base.join(OLD_NAME);
        // the folder could not be moved (a file in it was held open): keep using it
        if !root.exists() && old.exists() {
            return Self { root: old };
        }
        Self { root }
    }
}

/// Held for as long as the app runs, so a second launcher can tell it is not alone.
pub struct RunLock(#[allow(dead_code)] std::fs::File);

impl RunLock {
    /// None when another Kerto already holds the lock. It lives in the temp folder
    /// so it stays put while the data folders are renamed.
    pub fn take() -> Option<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(std::env::temp_dir().join("kerto.lock"))
            .ok()?;
        file.try_lock().ok()?;
        Some(Self(file))
    }
}

/// Moves the data of the app's old name to the new one, the first time it starts
/// under the new name: the data folder, and the webview's folder, then rewrites
/// paths saved inside the data that still point into the old folder. Runs before
/// any window opens, and only while holding the RunLock, so no other launcher is
/// using either folder.
pub fn adopt_old_name(_lock: &RunLock) {
    if let Some(local) = dirs::data_local_dir() {
        let (old, new) = (local.join(OLD_IDENTIFIER), local.join(IDENTIFIER));
        if old.exists() && !new.exists() {
            let _ = std::fs::rename(&old, &new);
        }
    }
    let Some(base) = dirs::data_dir() else { return };
    let (old, new) = (base.join(OLD_NAME), base.join(NAME));
    if !old.exists() || new.exists() || std::fs::rename(&old, &new).is_err() {
        return;
    }
    // saved JSON holds absolute paths, written with escaped backslashes
    let escape = |p: &PathBuf| serde_json::to_string(&p.to_string_lossy()).unwrap_or_default();
    let (from, to) = (escape(&old), escape(&new));
    let (from, to) = (from.trim_matches('"').to_string(), to.trim_matches('"').to_string());
    let mut files = Vec::new();
    for dir in [new.clone(), new.join("cache").join("looks"), new.join("skins")] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        files.extend(rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")));
    }
    // each instance's own settings, e.g. a custom Java path under the old runtimes folder
    if let Ok(rd) = std::fs::read_dir(new.join("instances")) {
        files.extend(rd.flatten().map(|e| e.path().join("instance.json")));
    }
    for p in files {
        if let Ok(text) = std::fs::read_to_string(&p) {
            if text.contains(&from) {
                let _ = std::fs::write(&p, text.replace(&from, &to));
            }
        }
    }
}

impl Paths {
    pub fn versions(&self) -> PathBuf {
        self.root.join("versions")
    }
    pub fn libraries(&self) -> PathBuf {
        self.root.join("libraries")
    }
    pub fn assets(&self) -> PathBuf {
        self.root.join("assets")
    }
    pub fn runtimes(&self) -> PathBuf {
        self.root.join("runtimes")
    }
    pub fn natives(&self) -> PathBuf {
        self.root.join("natives")
    }
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }
    pub fn instances(&self) -> PathBuf {
        self.root.join("instances")
    }
    /// An instance's folder. An id that is not a plain folder name (one with
    /// "..", a separator or a drive in it, from a bad caller) gets a path that
    /// no file operation accepts (it holds a NUL), so nothing outside the
    /// instances folder is read, written or deleted through it.
    pub fn instance_dir(&self, id: &str) -> PathBuf {
        if crate::util::plain_name(id) {
            self.instances().join(id)
        } else {
            self.instances().join("\0invalid-instance-id")
        }
    }
    pub fn game_dir(&self, id: &str) -> PathBuf {
        self.instance_dir(id).join("minecraft")
    }
    pub fn settings_file(&self) -> PathBuf {
        self.root.join("settings.json")
    }
    pub fn accounts_file(&self) -> PathBuf {
        self.root.join("accounts.json")
    }
    pub fn version_json(&self, id: &str) -> PathBuf {
        self.versions().join(id).join(format!("{id}.json"))
    }
    pub fn version_jar(&self, id: &str) -> PathBuf {
        self.versions().join(id).join(format!("{id}.jar"))
    }
}

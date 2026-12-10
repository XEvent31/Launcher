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

/// Moves the data of the app's old name to the new one, the first time it starts
/// under the new name: the data folder, and the webview's folder, then rewrites
/// paths saved inside the data that still point into the old folder. Runs before
/// any window opens, so nothing in either folder is open yet.
pub fn adopt_old_name() {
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
    for dir in [new.clone(), new.join("cache").join("looks"), new.join("skins")] {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "json") {
                if let Ok(text) = std::fs::read_to_string(&p) {
                    if text.contains(&from) {
                        let _ = std::fs::write(&p, text.replace(&from, &to));
                    }
                }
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
    pub fn instance_dir(&self, id: &str) -> PathBuf {
        self.instances().join(id)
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

use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::AtomicBool;
use tokio::sync::{Mutex, RwLock};

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub language: String,
    pub ms_client_id: String,
    pub memory_mb: u32,
    pub jvm_args: String,
    pub concurrency: usize,
    pub width: u32,
    pub height: u32,
    pub show_snapshots: bool,
    pub curseforge_key: String,
    /// Home backdrop for every instance: panorama, screenshot, plain or custom.
    pub background: String,
    pub background_image: Option<String>,
    /// Seconds each screenshot of the screenshot backdrop stays; 0 keeps one until changed by hand.
    pub slide_seconds: u32,
    /// Show the game's log on a second screen while it runs, when there is one.
    pub log_window: bool,
    /// Run the game better without mods: tuned garbage collector, higher
    /// priority, the stronger graphics card (see perf.rs).
    pub optimize: bool,
    /// Minimize the launcher while a game runs, and bring it back after.
    pub minimize_on_launch: bool,
    /// Back up the worlds played in a session when the game closes.
    pub auto_backup: bool,
    /// Show the game being played on the user's Discord profile.
    pub discord: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "tr".into(),
            ms_client_id: String::new(),
            memory_mb: 4096,
            jvm_args: String::new(),
            concurrency: 32,
            width: 1280,
            height: 720,
            show_snapshots: false,
            curseforge_key: String::new(),
            background: "panorama".into(),
            background_image: None,
            slide_seconds: 8,
            log_window: true,
            optimize: true,
            minimize_on_launch: true,
            auto_backup: true,
            discord: true,
        }
    }
}

#[allow(dead_code)]
pub struct RunningGame {
    pub pid: u32,
    pub kill: Option<tokio::sync::oneshot::Sender<()>>,
}

pub struct AppState {
    pub paths: Paths,
    pub http: reqwest::Client,
    pub settings: RwLock<Settings>,
    pub running: Mutex<HashMap<String, RunningGame>>,
    /// Instances with an install or launch in progress.
    pub busy: Mutex<std::collections::HashSet<String>>,
    pub logs: std::sync::Mutex<HashMap<String, VecDeque<String>>>,
    pub login_cancel: AtomicBool,
    pub accounts_lock: Mutex<()>,
}

pub const LOG_LINES: usize = 5000;

impl AppState {
    pub fn push_log(&self, instance: &str, line: String) {
        let mut logs = self.logs.lock().unwrap();
        let buf = logs.entry(instance.to_string()).or_default();
        if buf.len() >= LOG_LINES {
            buf.pop_front();
        }
        buf.push_back(line);
    }
}

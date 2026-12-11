use crate::paths::Paths;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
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
    /// Start games fullscreen unless an instance says otherwise.
    pub fullscreen: bool,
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
            fullscreen: false,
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
    pub logs: std::sync::Mutex<HashMap<String, VecDeque<LogLine>>>,
    pub login_cancel: AtomicBool,
    pub accounts_lock: Mutex<()>,
}

pub const LOG_LINES: usize = 5000;

/// One line of a game's log, as the log view shows it.
#[derive(Serialize, Clone, Debug)]
pub struct LogLine {
    /// grows with every line, so the view can tell lines apart as old ones drop off
    pub n: u64,
    pub text: String,
    /// meta (the launcher's own), error, warn, or empty
    pub kind: &'static str,
}

/// How a log line is coloured: the launcher's own lines, errors (log4j ERROR
/// or FATAL, exceptions and their stack lines) and warnings.
pub fn line_kind(l: &str) -> &'static str {
    let stack = {
        let t = l.trim_start();
        t.len() < l.len() && t.starts_with("at ")
    };
    if l.starts_with("[kerto]") {
        "meta"
    } else if l.contains("/ERROR]") || l.contains("/FATAL]") || l.contains("Exception") || stack {
        "error"
    } else if l.contains("/WARN]") {
        "warn"
    } else {
        ""
    }
}

impl AppState {
    /// Keeps a line of the instance's log, the last LOG_LINES of them, and returns it as kept.
    pub fn push_log(&self, instance: &str, text: String) -> LogLine {
        static N: AtomicU64 = AtomicU64::new(0);
        let line = LogLine { n: N.fetch_add(1, Ordering::Relaxed), kind: line_kind(&text), text };
        let mut logs = self.logs.lock().unwrap_or_else(|p| p.into_inner());
        let buf = logs.entry(instance.to_string()).or_default();
        if buf.len() >= LOG_LINES {
            buf.pop_front();
        }
        buf.push_back(line.clone());
        line
    }

    /// The instance's log as it stands.
    pub fn log_lines(&self, instance: &str) -> Vec<LogLine> {
        let logs = self.logs.lock().unwrap_or_else(|p| p.into_inner());
        logs.get(instance).map(|b| b.iter().cloned().collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::line_kind;

    #[test]
    fn kinds_of_log_lines() {
        assert_eq!(line_kind("[kerto] java -jar x"), "meta");
        assert_eq!(line_kind("[12:00:00] [Render thread/ERROR]: boom"), "error");
        assert_eq!(line_kind("[12:00:00] [main/FATAL]: boom"), "error");
        assert_eq!(line_kind("java.lang.NullPointerException: x"), "error");
        assert_eq!(line_kind("	at net.minecraft.Main.main(Main.java:1)"), "error");
        assert_eq!(line_kind("    at a.b(C.java:2)"), "error");
        assert_eq!(line_kind("at the start, not a stack line"), "");
        assert_eq!(line_kind("[12:00:00] [main/WARN]: careful"), "warn");
        assert_eq!(line_kind("[12:00:00] [main/INFO]: fine"), "");
    }
}

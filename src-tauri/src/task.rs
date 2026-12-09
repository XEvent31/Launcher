use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Serialize, Clone, Debug)]
pub struct TaskEvent {
    pub id: String,
    pub instance: Option<String>,
    pub title: String,
    pub stage: String,
    pub done: u64,
    pub total: u64,
    pub state: &'static str,
    pub error: Option<String>,
}

/// One unit of visible work (install, launch, download). The UI renders these
/// as rows with a progress bar.
pub struct Task {
    app: AppHandle,
    ev: Mutex<TaskEvent>,
    last: Mutex<Instant>,
}

impl Task {
    pub fn new(app: &AppHandle, instance: Option<&str>, title: &str) -> std::sync::Arc<Task> {
        let t = std::sync::Arc::new(Task {
            app: app.clone(),
            ev: Mutex::new(TaskEvent {
                id: uuid::Uuid::new_v4().simple().to_string(),
                instance: instance.map(str::to_string),
                title: title.to_string(),
                stage: "prepare".into(),
                done: 0,
                total: 0,
                state: "running",
                error: None,
            }),
            last: Mutex::new(Instant::now() - Duration::from_secs(1)),
        });
        t.emit(true);
        t
    }

    fn emit(&self, force: bool) {
        let mut last = self.last.lock().unwrap();
        if !force && last.elapsed() < Duration::from_millis(80) {
            return;
        }
        *last = Instant::now();
        let ev = self.ev.lock().unwrap().clone();
        let _ = self.app.emit("task", ev);
    }

    pub fn stage(&self, stage: &str) {
        {
            let mut ev = self.ev.lock().unwrap();
            ev.stage = stage.to_string();
            ev.done = 0;
            ev.total = 0;
        }
        self.emit(true);
    }

    pub fn progress(&self, done: u64, total: u64) {
        {
            let mut ev = self.ev.lock().unwrap();
            ev.done = done;
            ev.total = total;
        }
        self.emit(done == total);
    }

    pub fn finish(&self) {
        self.ev.lock().unwrap().state = "done";
        self.emit(true);
    }

    pub fn fail(&self, error: &str) {
        {
            let mut ev = self.ev.lock().unwrap();
            ev.state = "error";
            ev.error = Some(error.to_string());
        }
        self.emit(true);
    }
}

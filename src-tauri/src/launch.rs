use crate::auth::Account;
use crate::instances::{self, Instance};
use crate::java;
use crate::loaders;
use crate::mojang::{self, Arg, Features, OneOrMany};
use crate::net::{self, Dl};
use crate::state::{AppState, LogLine, RunningGame};
use crate::task::Task;
use crate::util::now_ms;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Stdio;
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncBufReadExt, BufReader};

pub struct Prepared {
    pub java: PathBuf,
    pub args: Vec<String>,
    pub game_dir: PathBuf,
}

/// Downloads and installs everything an instance needs. With an account it also
/// builds the command line.
pub async fn prepare(st: &AppState, inst: &mut Instance, account: Option<&Account>, task: &Task) -> Result<Prepared> {
    task.stage("meta");
    let mc = inst.mc_version.clone();
    let vanilla = mojang::ensure_version_json(st, &mc).await?;

    let version_id = if inst.loader == "vanilla" {
        mc.clone()
    } else {
        match &inst.version_id {
            Some(id) if st.paths.version_json(id).exists() => id.clone(),
            _ => {
                let lv = match &inst.loader_version {
                    Some(v) => v.clone(),
                    None => {
                        let list = loaders::list(st, &inst.loader, &mc).await?;
                        let pick = list.iter().find(|l| l.stable).or(list.first()).context("NO_LOADER_VERSION")?;
                        pick.version.clone()
                    }
                };
                task.stage("loader");
                let id = loaders::install(st, &inst.loader, &mc, &lv, |d, t| task.progress(d, t)).await?;
                inst.loader_version = Some(lv);
                inst.version_id = Some(id.clone());
                instances::save(st, inst).await?;
                id
            }
        }
    };

    let v = mojang::resolve(st, &version_id).await?;
    let settings = st.settings.read().await.clone();

    task.stage("java");
    let java = match inst.java_path.as_deref().filter(|p| !p.trim().is_empty()) {
        Some(p) => {
            let p = PathBuf::from(p);
            if !p.exists() {
                bail!("JAVA_MISSING");
            }
            p
        }
        None => {
            let rt = java::runtime_for_version(st, &v, |d, t| task.progress(d, t)).await?;
            java::game_java(&rt)
        }
    };

    task.stage("libraries");
    let feats = Features { custom_resolution: true };
    let plan = mojang::plan_libraries(&v, &st.paths.libraries(), &feats);
    let mut dls = plan.downloads.clone();
    if let Some(client) = vanilla.downloads.as_ref().and_then(|d| d.get("client")) {
        dls.push(Dl { url: client.url.clone(), path: st.paths.version_jar(&mc), sha1: client.sha1.clone(), size: client.size });
    }
    let log_cfg = v.logging.as_ref().and_then(|l| l.client.as_ref()).map(|c| {
        let path = st.paths.assets().join("log_configs").join(&c.file.id);
        dls.push(Dl { url: c.file.url.clone(), path: path.clone(), sha1: c.file.sha1.clone(), size: c.file.size });
        (c.argument.clone(), path)
    });
    net::fetch_all(&st.http, dls, settings.concurrency, |d, t| task.progress(d, t)).await?;

    // Loader profiles launch from a jar named after themselves, like the official launcher.
    let client_jar = st.paths.version_jar(&v.id);
    if v.id != mc && !client_jar.exists() {
        tokio::fs::create_dir_all(client_jar.parent().unwrap()).await?;
        tokio::fs::copy(st.paths.version_jar(&mc), &client_jar).await?;
    }

    task.stage("assets");
    let game_dir = st.paths.game_dir(&inst.id);
    tokio::fs::create_dir_all(&game_dir).await?;
    let assets = mojang::ensure_assets(st, &v, &game_dir, |d, t| task.progress(d, t)).await?;

    task.stage("natives");
    let natives_dir = st.paths.natives().join(&v.id);
    if !plan.natives.is_empty() && !natives_dir.exists() {
        let jars = plan.natives.clone();
        let dest = natives_dir.clone();
        tokio::task::spawn_blocking(move || mojang::extract_natives(&jars, &dest)).await??;
    }
    tokio::fs::create_dir_all(&natives_dir).await?;

    let Some(acc) = account else {
        return Ok(Prepared { java, args: vec![], game_dir });
    };

    let mut classpath: Vec<String> = plan.classpath.iter().map(|p| p.display().to_string()).collect();
    classpath.push(client_jar.display().to_string());
    let sep = if cfg!(windows) { ";" } else { ":" };

    let width = inst.width.unwrap_or(settings.width).to_string();
    let height = inst.height.unwrap_or(settings.height).to_string();
    let assets_root = st.paths.assets().display().to_string();
    let game_assets = assets.legacy_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| assets_root.clone());
    let user_type = if acc.kind == "msa" { "msa" } else { "legacy" };
    let vars: HashMap<&str, String> = HashMap::from([
        ("auth_player_name", acc.name.clone()),
        ("version_name", v.id.clone()),
        ("game_directory", game_dir.display().to_string()),
        ("assets_root", assets_root.clone()),
        ("game_assets", game_assets),
        ("assets_index_name", assets.index_id.clone()),
        ("auth_uuid", acc.uuid.clone()),
        ("auth_access_token", acc.access_token.clone()),
        ("auth_session", acc.access_token.clone()),
        ("auth_xuid", acc.xuid.clone().unwrap_or_else(|| "0".into())),
        ("clientid", settings.ms_client_id.clone()),
        ("user_type", user_type.into()),
        ("user_properties", "{}".into()),
        ("version_type", v.kind.clone().unwrap_or_else(|| "release".into())),
        ("natives_directory", natives_dir.display().to_string()),
        ("launcher_name", "kerto".into()),
        ("launcher_version", env!("CARGO_PKG_VERSION").into()),
        ("classpath", classpath.join(sep)),
        ("classpath_separator", sep.into()),
        ("library_directory", st.paths.libraries().display().to_string()),
        ("resolution_width", width.clone()),
        ("resolution_height", height.clone()),
    ]);
    let subst = |s: &str| -> String {
        let mut out = s.to_string();
        while let Some(start) = out.find("${") {
            let Some(end) = out[start..].find('}') else { break };
            let key = &out[start + 2..start + end];
            let val = vars.get(key).cloned().unwrap_or_default();
            out.replace_range(start..start + end + 1, &val);
        }
        out
    };
    let expand = |list: &[Arg], out: &mut Vec<String>| {
        for a in list {
            match a {
                Arg::Plain(s) => out.push(subst(s)),
                Arg::Ruled { rules, value } => {
                    if mojang::rules_allow(&Some(rules.clone()), &feats) {
                        match value {
                            OneOrMany::One(s) => out.push(subst(s)),
                            OneOrMany::Many(v) => out.extend(v.iter().map(|s| subst(s))),
                        }
                    }
                }
            }
        }
    };

    let memory = inst.memory_mb.unwrap_or(settings.memory_mb).max(512);
    // with the heap its full size from the start, Java never stops to grow it
    let xms = if settings.optimize { memory } else { memory.min(1024) };
    let mut args = vec![format!("-Xmx{memory}M"), format!("-Xms{xms}M")];
    let extra = inst.jvm_args.clone().filter(|s| !s.trim().is_empty()).unwrap_or(settings.jvm_args.clone());
    // JVM arguments of the user's own replace the tuned ones
    if settings.optimize && extra.trim().is_empty() {
        args.extend(crate::perf::GC_FLAGS.iter().map(|s| s.to_string()));
    }
    args.extend(extra.split_whitespace().map(str::to_string));
    if let Some((arg, path)) = &log_cfg {
        args.push(arg.replace("${path}", &path.display().to_string()));
    }
    let has_modern = v.arguments.as_ref().map(|a| !a.jvm.is_empty()).unwrap_or(false);
    if has_modern {
        expand(&v.arguments.as_ref().unwrap().jvm, &mut args);
    } else {
        args.push(subst("-Djava.library.path=${natives_directory}"));
        args.push("-cp".into());
        args.push(vars["classpath"].clone());
    }
    args.push(v.main_class.clone().context("version has no main class")?);
    let modern_game = v.arguments.as_ref().map(|a| !a.game.is_empty()).unwrap_or(false);
    if modern_game {
        expand(&v.arguments.as_ref().unwrap().game, &mut args);
    } else if let Some(legacy) = &v.minecraft_arguments {
        args.extend(legacy.split_whitespace().map(subst));
        args.extend(["--width".into(), width, "--height".into(), height]);
    }
    if inst.fullscreen.unwrap_or(settings.fullscreen) {
        args.push("--fullscreen".into());
    }
    Ok(Prepared { java, args, game_dir })
}

#[derive(Serialize, Clone)]
struct LogEvent<'a> {
    instance: &'a str,
    lines: Vec<LogLine>,
}

#[derive(Serialize, Clone)]
pub struct ExitEvent {
    pub instance: String,
    pub code: Option<i32>,
    /// why the game crashed, when it did
    pub crash: Option<crate::crash::Crash>,
}

/// Minecraft's log4j config prints XML events to stdout; turn them back into lines.
#[derive(Default)]
struct LogParser {
    buf: Option<String>,
}

fn attr(s: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let start = s.find(&key)? + key.len();
    let end = s[start..].find('"')? + start;
    Some(s[start..end].to_string())
}

fn cdata(s: &str, tag: &str) -> Option<String> {
    let open = format!("<log4j:{tag}><![CDATA[");
    let start = s.find(&open)? + open.len();
    let end = s[start..].find("]]>")? + start;
    Some(s[start..end].to_string())
}

impl LogParser {
    fn feed(&mut self, line: &str) -> Vec<String> {
        let t = line.trim_start();
        if self.buf.is_none() && !t.starts_with("<log4j:Event") {
            return vec![line.to_string()];
        }
        let buf = self.buf.get_or_insert_with(String::new);
        buf.push_str(line);
        buf.push('\n');
        if !t.contains("</log4j:Event>") {
            return vec![];
        }
        let ev = self.buf.take().unwrap();
        let level = attr(&ev, "level").unwrap_or_else(|| "INFO".into());
        let thread = attr(&ev, "thread").unwrap_or_default();
        let time = attr(&ev, "timestamp")
            .and_then(|t| t.parse::<i64>().ok())
            .and_then(chrono::DateTime::from_timestamp_millis)
            .map(|d| d.with_timezone(&chrono::Local).format("%H:%M:%S").to_string())
            .unwrap_or_default();
        let mut out = Vec::new();
        let msg = cdata(&ev, "Message").unwrap_or_default();
        for (i, l) in msg.lines().enumerate() {
            if i == 0 {
                out.push(format!("[{time}] [{thread}/{level}]: {l}"));
            } else {
                out.push(l.to_string());
            }
        }
        if let Some(th) = cdata(&ev, "Throwable") {
            out.extend(th.lines().map(str::to_string));
        }
        out
    }
}

/// What the game goes into as soon as it is up, past the title screen.
pub enum Entry {
    Menu,
    Server(String),
    World(String),
}

/// Starts the game; with a server or a world, it goes straight into it.
pub async fn launch(app: AppHandle, instance_id: String, into: Entry) -> Result<()> {
    let st = app.state::<AppState>();
    if st.running.lock().await.contains_key(&instance_id) {
        bail!("ALREADY_RUNNING");
    }
    if !st.busy.lock().await.insert(instance_id.clone()) {
        bail!("BUSY");
    }
    let result = launch_inner(&app, &st, &instance_id, &into).await;
    st.busy.lock().await.remove(&instance_id);
    result
}

async fn launch_inner(app: &AppHandle, st: &AppState, instance_id: &str, into: &Entry) -> Result<()> {
    let task = Task::new(app, Some(instance_id), "launch");
    let run = async {
        let store = crate::auth::load(st).await;
        let active = store.active.clone().context("NO_ACCOUNT")?;
        let account = crate::auth::ready_account(st, &active).await?;
        let mut inst = instances::get(st, instance_id).await?;
        // checked before anything is downloaded
        let extra = match into {
            Entry::Menu => vec![],
            Entry::Server(s) => crate::servers::join_args(&inst.mc_version, s)?,
            Entry::World(w) => crate::servers::world_args(&inst.mc_version, w)?,
        };
        let mut prepared = prepare(st, &mut inst, Some(&account), &task).await?;
        prepared.args.extend(extra);
        task.stage("start");
        spawn_game(app.clone(), inst, prepared, &account).await
    };
    match run.await {
        Ok(()) => {
            task.finish();
            Ok(())
        }
        Err(e) => {
            task.fail(&format!("{e:#}"));
            Err(e)
        }
    }
}

async fn spawn_game(app: AppHandle, inst: Instance, p: Prepared, account: &Account) -> Result<()> {
    let st = app.state::<AppState>();
    let id = inst.id.clone();
    {
        st.logs.lock().unwrap_or_else(|p| p.into_inner()).remove(&id);
        let shown: Vec<String> = p
            .args
            .iter()
            .map(|a| if a == &account.access_token && a.len() > 4 { "********".into() } else { a.clone() })
            .collect();
        st.push_log(&id, format!("[kerto] {} {}", p.java.display(), shown.join(" ")));
    }
    let (optimize, minimize) = {
        let s = st.settings.read().await;
        (s.optimize, s.minimize_on_launch)
    };
    if optimize {
        let java = p.java.clone();
        let _ = tokio::task::spawn_blocking(move || crate::perf::prefer_strong_gpu(&java)).await;
    }
    let env = hook_env(&st, &inst, &p);
    if let Some(pre) = inst.pre_launch.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        run_hook(&st, &id, pre, &env, &p.game_dir, true).await?;
    }
    let wrapper = inst.wrapper.as_deref().map(split_command).unwrap_or_default();
    let mut cmd = match wrapper.split_first() {
        Some((prog, rest)) => {
            let mut c = tokio::process::Command::new(prog);
            c.args(rest).arg(&p.java);
            c
        }
        None => tokio::process::Command::new(&p.java),
    };
    cmd.args(&p.args)
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .current_dir(&p.game_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000 | if optimize { crate::perf::ABOVE_NORMAL_PRIORITY } else { 0 });
    let mut child = cmd.spawn().context("start Java")?;
    let pid = child.id().unwrap_or(0);
    let (kill_tx, kill_rx) = tokio::sync::oneshot::channel();
    st.running.lock().await.insert(id.clone(), RunningGame { pid, kill: Some(kill_tx) });
    let _ = app.emit("game-start", &id);
    if st.settings.read().await.discord {
        let loader = match inst.loader.as_str() {
            "vanilla" => None,
            "neoforge" => Some("NeoForge".to_string()),
            l => Some(l[..1].to_uppercase() + &l[1..]),
        };
        crate::discord::start(crate::discord::Playing {
            instance: id.clone(),
            name: inst.name.clone(),
            version: match loader {
                Some(l) => format!("{} · {l}", inst.mc_version),
                None => inst.mc_version.clone(),
            },
            since: now_ms() / 1000,
        });
    }
    // out of the way while the game runs: a minimized window draws nothing
    if minimize {
        if let Some(w) = app.get_webview_window("main") {
            let _ = w.minimize();
        }
    }
    if st.settings.read().await.log_window {
        crate::logwin::open(&app, &id, &inst.name);
    }

    // Lines are kept as they come, for the crash check, and go to the log view
    // in batches: a modded start prints thousands of lines in seconds, and one
    // message per line would have the view redraw for every one of them.
    let (log_tx, mut log_rx) = tokio::sync::mpsc::unbounded_channel::<LogLine>();
    {
        let app = app.clone();
        let id = id.clone();
        tokio::spawn(async move {
            while let Some(first) = log_rx.recv().await {
                let mut lines = vec![first];
                let until = tokio::time::Instant::now() + std::time::Duration::from_millis(40);
                while lines.len() < 2000 {
                    match tokio::time::timeout_at(until, log_rx.recv()).await {
                        Ok(Some(l)) => lines.push(l),
                        _ => break,
                    }
                }
                let _ = app.emit("game-log", LogEvent { instance: &id, lines });
            }
        });
    }

    for (stream, is_err) in [
        (child.stdout.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), false),
        (child.stderr.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>), true),
    ] {
        let Some(stream) = stream else { continue };
        let app = app.clone();
        let id = id.clone();
        let log_tx = log_tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(stream).split(b'\n');
            let mut parser = LogParser::default();
            while let Ok(Some(raw)) = reader.next_segment().await {
                let line = String::from_utf8_lossy(&raw).trim_end_matches('\r').to_string();
                let lines = if is_err { vec![line] } else { parser.feed(&line) };
                if lines.is_empty() {
                    continue;
                }
                let st = app.state::<AppState>();
                for l in lines {
                    let _ = log_tx.send(st.push_log(&id, l));
                }
            }
        });
    }

    let started = std::time::Instant::now();
    // a second early, for file systems that round modification times
    let since = std::time::SystemTime::now() - std::time::Duration::from_secs(1);
    let game_dir = p.game_dir.clone();
    let post_exit = inst.post_exit.clone();
    tokio::spawn(async move {
        let (status, stopped) = tokio::select! {
            s = child.wait() => (s.ok(), false),
            _ = kill_rx => { let _ = child.kill().await; (child.wait().await.ok(), true) }
        };
        // a clean exit or a stop from the launcher closes the log window; after a crash it stays to be read
        if stopped || status.is_some_and(|s| s.success()) {
            crate::logwin::close(&app, &id);
        }
        crate::discord::stop(&id);
        let st = app.state::<AppState>();
        if let Some(post) = post_exit.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
            let _ = run_hook(&st, &id, post, &env, &game_dir, false).await;
        }
        let none_left = {
            let mut running = st.running.lock().await;
            running.remove(&id);
            running.is_empty()
        };
        if minimize && none_left {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        }
        if let Ok(mut i) = instances::get(&st, &id).await {
            i.play_time += started.elapsed().as_secs();
            i.last_played = Some(now_ms());
            let _ = instances::save(&st, &i).await;
        }
        let code = status.and_then(|s| s.code());
        let failed = !stopped && (status.is_some_and(|s| !s.success()) || crate::crash::wrote_report(&game_dir, since));
        let crash = failed.then(|| {
            let log: Vec<String> = st.log_lines(&id).into_iter().map(|l| l.text).collect();
            crate::crash::analyze(&log, &game_dir, since, code)
        });
        let _ = app.emit("game-exit", ExitEvent { instance: id.clone(), code, crash });

        if st.settings.read().await.auto_backup {
            let since_ms = since.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
            let played = crate::backups::played(&st.paths, &id, since_ms);
            if played.is_empty() {
                return;
            }
            let task = Task::new(&app, Some(&id), "autobackup");
            task.stage("backup");
            let (paths, t) = (st.paths.clone(), task.clone());
            let done =
                tokio::task::spawn_blocking(move || crate::backups::auto_backup(&paths, &id, &played, &|d, n| t.progress(d, n))).await;
            match done {
                Ok(Ok(())) => task.finish(),
                Ok(Err(e)) => task.fail(&format!("{e:#}")),
                Err(e) => task.fail(&e.to_string()),
            }
        }
    });
    Ok(())
}

// ---- commands around a launch ----

/// What the launch commands and the game see: the instance's own lines, and
/// where things are, under the names Prism Launcher gives them.
fn hook_env(st: &AppState, inst: &Instance, p: &Prepared) -> Vec<(String, String)> {
    let mut env = vec![
        ("INST_NAME".to_string(), inst.name.clone()),
        ("INST_ID".to_string(), inst.id.clone()),
        ("INST_DIR".to_string(), st.paths.instance_dir(&inst.id).display().to_string()),
        ("INST_MC_DIR".to_string(), p.game_dir.display().to_string()),
        ("INST_JAVA".to_string(), p.java.display().to_string()),
        ("INST_MC_VERSION".to_string(), inst.mc_version.clone()),
    ];
    env.extend(parse_env(inst.env.as_deref().unwrap_or_default()));
    env
}

/// KEY=VALUE lines; blank lines and lines starting with # are skipped.
pub fn parse_env(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
        })
        .collect()
}

/// A command line split into words; double quotes keep spaces in a word.
pub fn split_command(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let (mut quoted, mut any) = (false, false);
    for c in s.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

/// Runs a launch command through the shell, its output into the game's log.
/// With `must`, a failure is an error that stops the launch.
async fn run_hook(st: &AppState, id: &str, command: &str, env: &[(String, String)], dir: &std::path::Path, must: bool) -> Result<()> {
    st.push_log(id, format!("[kerto] > {command}"));
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("cmd");
        c.arg("/C").raw_arg(command);
        c.creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c").arg(command);
        c
    };
    cmd.envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str()))).current_dir(dir).stdin(Stdio::null());
    let out = match cmd.output().await {
        Ok(o) => o,
        Err(e) if must => bail!("HOOK_FAILED: {e}"),
        Err(_) => return Ok(()),
    };
    for l in String::from_utf8_lossy(&out.stdout).lines().chain(String::from_utf8_lossy(&out.stderr).lines()) {
        st.push_log(id, format!("[kerto] {l}"));
    }
    if must && !out.status.success() {
        bail!("HOOK_FAILED: {}", out.status.code().unwrap_or(-1));
    }
    Ok(())
}

#[cfg(test)]
mod hook_tests {
    use super::*;

    #[test]
    fn env_lines() {
        let e = parse_env("A=1\n# note\n\n B = two words \nBAD\n=x\nC=a=b");
        assert_eq!(e, vec![("A".into(), "1".into()), ("B".into(), "two words".into()), ("C".into(), "a=b".into())]);
    }

    #[test]
    fn command_words() {
        assert_eq!(split_command(r#"prime-run  "C:\Program Files\x.exe" -a"#), vec!["prime-run", r"C:\Program Files\x.exe", "-a"]);
        assert_eq!(split_command("  "), Vec::<String>::new());
        assert_eq!(split_command(r#"a "" b"#), vec!["a", "", "b"]);
    }
}

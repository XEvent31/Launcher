//! Reads why the game crashed: the log it printed, the crash report it wrote and
//! Java's own error file, matched against the failures players run into most.

use regex::Regex;
use serde::Serialize;
use std::path::Path;
use std::sync::LazyLock;
use std::time::SystemTime;

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Crash {
    /// java, memoryReserve, memory, missingDep, wrongMc, outdated, incompatible,
    /// duplicate, mixin, gpu, report or unknown
    pub code: &'static str,
    /// mods named in the error: ids to install for missingDep, names otherwise
    pub mods: Vec<String>,
    /// a required Java version, or the crash report's description
    pub detail: Option<String>,
    pub exit_code: Option<i32>,
}

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).unwrap());
    };
}

re!(CLASS_VERSION, r"class file version (\d+)\.\d+\)?, this version of the Java Runtime only recognizes class file versions up to (\d+)");
re!(FABRIC_JAVA, r"requires (?:version )?(\S+?)(?: or later)? of '[^']*' \(java\)");
re!(FABRIC_INSTALL, r"(?m)^\s*- Install ([\w.\-]+), ");
re!(FABRIC_MISSING, r"requires (?:any version|version \S+(?: or later)?) of (?:mod )?'[^']+' \(([\w.\-]+)\), which is missing");
re!(FORGE_MISSING, r"Mod ID: '([\w.\-]+)', Requested by: '([\w.\-]+)', Expected range: '[^']*', Actual version: '\[MISSING\]'");
re!(FABRIC_WRONG_MC, r"Mod '([^']+)' \([\w.\-]+\) \S+ requires [^\n]*? of '?Minecraft'? \(minecraft\)");
re!(FORGE_WRONG_MC, r"Mod ID: 'minecraft', Requested by: '([\w.\-]+)'");
re!(FABRIC_OUTDATED, r"Mod '([^']+)' \([\w.\-]+\) \S+ requires version \S+(?: or later)? of (?:mod )?'([^']+)' \(([\w.\-]+)\), but only the wrong version is present");
re!(FORGE_OUTDATED, r"Mod ID: '([\w.\-]+)', Requested by: '([\w.\-]+)', Expected range: '[^']*', Actual version: '[^\[][^']*'");
re!(FABRIC_INCOMPAT, r"Mod '([^']+)' \([\w.\-]+\) \S+ (?:is incompatible with|breaks) [^\n]*?'([^']+)' \([\w.\-]+\)");
re!(DUPLICATE, r"(?:Duplicate mod:? |Mod ID: '|Mod ID ')([\w.\-]+)'?(?: from mod files| is provided by multiple)?");
re!(MIXIN_MOD, r"Mixin apply for mod ([\w\-]+)|\[([\w\-]+?)(?:[.\-]client)?\.mixins\.json");
re!(DESCRIPTION, r"(?m)^Description: (.+)$");
re!(SUSPECTS, r"(?m)^Suspected Mods?: (.+)$");

const NOT_MODS: &[&str] = &["minecraft", "java", "fabricloader", "quilt_loader", "forge", "neoforge", "fml"];

fn uniq(v: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in v {
        if !NOT_MODS.contains(&s.as_str()) && !out.contains(&s) {
            out.push(s);
        }
    }
    out.truncate(6);
    out
}

/// The newest file in `dir` whose name passes `keep`, written after `since`.
fn newest_since(dir: &Path, since: SystemTime, keep: impl Fn(&str) -> bool) -> Option<String> {
    let rd = std::fs::read_dir(dir).ok()?;
    let (_, path) = rd
        .flatten()
        .filter(|e| keep(&e.file_name().to_string_lossy()))
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(m, _)| *m >= since)
        .max_by_key(|(m, _)| *m)?;
    let text = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&text).into_owned())
}

/// Whether the game left a crash report during this session.
pub fn wrote_report(game_dir: &Path, since: SystemTime) -> bool {
    newest_since(&game_dir.join("crash-reports"), since, |n| n.ends_with(".txt")).is_some()
}

pub fn analyze(log: &[String], game_dir: &Path, since: SystemTime, exit_code: Option<i32>) -> Crash {
    let report = newest_since(&game_dir.join("crash-reports"), since, |n| n.ends_with(".txt")).unwrap_or_default();
    let native = newest_since(game_dir, since, |n| n.starts_with("hs_err_pid") && n.ends_with(".log")).unwrap_or_default();
    let text = format!("{}\n{report}", log.join("\n"));
    let crash = |code, mods: Vec<String>, detail: Option<String>| Crash { code, mods, detail, exit_code };
    let all = |re: &Regex, group: usize| uniq(re.captures_iter(&text).filter_map(|c| c.get(group)).map(|m| m.as_str().to_string()));

    if let Some(c) = CLASS_VERSION.captures(&text) {
        let need = c[1].parse::<u32>().map(|v| (v.saturating_sub(44)).to_string()).ok();
        return crash("java", vec![], need);
    }
    if let Some(c) = FABRIC_JAVA.captures(&text) {
        return crash("java", vec![], Some(c[1].to_string()));
    }
    if text.contains("Could not reserve enough space")
        || text.contains("Invalid maximum heap size")
        || text.contains("insufficient memory for the Java Runtime")
        || native.contains("insufficient memory for the Java Runtime")
    {
        return crash("memoryReserve", vec![], None);
    }
    if text.contains("java.lang.OutOfMemoryError") {
        return crash("memory", vec![], None);
    }
    let mut missing = all(&FABRIC_INSTALL, 1);
    missing.extend(all(&FABRIC_MISSING, 1));
    missing.extend(all(&FORGE_MISSING, 1));
    let missing = uniq(missing);
    if !missing.is_empty() {
        return crash("missingDep", missing, None);
    }
    let wrong_mc = uniq(all(&FABRIC_WRONG_MC, 1).into_iter().chain(all(&FORGE_WRONG_MC, 1)));
    if !wrong_mc.is_empty() {
        return crash("wrongMc", wrong_mc, None);
    }
    let outdated = uniq(all(&FABRIC_OUTDATED, 2).into_iter().chain(all(&FORGE_OUTDATED, 1)));
    if !outdated.is_empty() {
        return crash("outdated", outdated, None);
    }
    if let Some(c) = FABRIC_INCOMPAT.captures(&text) {
        return crash("incompatible", vec![c[1].to_string(), c[2].to_string()], None);
    }
    if text.contains("uplicate mod") || text.contains("is provided by multiple") {
        return crash("duplicate", all(&DUPLICATE, 1), None);
    }
    if text.contains("Mixin apply") || text.contains("MixinApplyError") || text.contains("InvalidInjectionException") {
        let mods = uniq(MIXIN_MOD.captures_iter(&text).filter_map(|c| c.get(1).or(c.get(2))).map(|m| m.as_str().to_string()));
        return crash("mixin", mods, None);
    }
    let gpu_dll = ["atio6axx.dll", "atioglxx.dll", "nvoglv64.dll", "amdxc64.dll"];
    if text.contains("Pixel format not accelerated")
        || text.contains("GLFW error 65542")
        || text.contains("driver does not appear to support OpenGL")
        || gpu_dll.iter().any(|d| native.contains(d))
        || (native.contains("EXCEPTION_ACCESS_VIOLATION") && native.contains("icd64.dll"))
    {
        return crash("gpu", vec![], None);
    }
    if let Some(desc) = DESCRIPTION.captures(&report) {
        let suspects: Vec<String> = SUSPECTS
            .captures(&report)
            .map(|c| c[1].split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty() && s != "NONE" && s != "None").collect())
            .unwrap_or_default();
        return crash("report", uniq(suspects), Some(desc[1].trim().to_string()));
    }
    crash("unknown", vec![], None)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(log: &str) -> Crash {
        let lines: Vec<String> = log.lines().map(str::to_string).collect();
        analyze(&lines, Path::new("does-not-exist"), SystemTime::UNIX_EPOCH, Some(1))
    }

    #[test]
    fn fabric_missing() {
        let c = run("Incompatible mods found!\nA potential solution has been determined, this may resolve your problem:\n\t - Install fabric-api, any version.\n\t - Install sodium, version 0.5.8 or later.\nMore details:\n\t - Mod 'Sodium Extra' (sodium-extra) 0.5.4 requires any version of mod 'Fabric API' (fabric-api), which is missing!");
        assert_eq!(c.code, "missingDep");
        assert_eq!(c.mods, vec!["fabric-api", "sodium"]);
    }

    #[test]
    fn forge_missing() {
        let c = run("Missing or unsupported mandatory dependencies:\n\tMod ID: 'geckolib', Requested by: 'mowziesmobs', Expected range: '[4.4,)', Actual version: '[MISSING]'");
        assert_eq!(c.code, "missingDep");
        assert_eq!(c.mods, vec!["geckolib"]);
    }

    #[test]
    fn java_version() {
        let c = run("java.lang.UnsupportedClassVersionError: net/x/Y has been compiled by a more recent version of the Java Runtime (class file version 65.0), this version of the Java Runtime only recognizes class file versions up to 61.0");
        assert_eq!(c.code, "java");
        assert_eq!(c.detail.as_deref(), Some("21"));
    }

    #[test]
    fn wrong_minecraft() {
        let c = run("\t - Mod 'Iris' (iris) 1.7.0 requires version 1.20.6 of 'Minecraft' (minecraft), but only the wrong version is present: 1.20.4!");
        assert_eq!(c.code, "wrongMc");
        assert_eq!(c.mods, vec!["Iris"]);
    }

    #[test]
    fn outdated_dependency() {
        let c = run("\t - Mod 'Sodium Extra' (sodium-extra) 0.5.4 requires version 0.5.8 or later of mod 'Sodium' (sodium), but only the wrong version is present: 0.5.3!");
        assert_eq!(c.code, "outdated");
        assert_eq!(c.mods, vec!["Sodium"]);
    }

    #[test]
    fn out_of_memory() {
        assert_eq!(run("Exception in thread \"Render thread\" java.lang.OutOfMemoryError: Java heap space").code, "memory");
        assert_eq!(run("Error occurred during initialization of VM\nCould not reserve enough space for 16777216KB object heap").code, "memoryReserve");
    }

    #[test]
    fn graphics() {
        assert_eq!(run("[Render thread/ERROR]: GLFW error 65542: WGL: The driver does not appear to support OpenGL").code, "gpu");
    }

    #[test]
    fn mixin() {
        let c = run("org.spongepowered.asm.mixin.transformer.throwables.MixinTransformerError: An unexpected critical error was encountered\nCaused by: org.spongepowered.asm.mixin.throwables.MixinApplyError: Mixin [coolmod.mixins.json:MixinFoo] from phase [DEFAULT] in config [coolmod.mixins.json] FAILED during APPLY");
        assert_eq!(c.code, "mixin");
        assert_eq!(c.mods, vec!["coolmod"]);
    }

    #[test]
    fn nothing_known() {
        assert_eq!(run("[main/INFO]: hello").code, "unknown");
    }
}

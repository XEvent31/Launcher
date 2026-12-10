//! Making the game run better without mods: Java's garbage collector tuned
//! for a game, and on Windows a higher process priority and the stronger
//! graphics card.

use std::path::Path;

/// G1 tuned for a game: short, frequent collections of the young generation
/// instead of long pauses that show as stutter. The same flags are widely used
/// for Minecraft (after Aikar's); every one works on Java 8 as well as 21.
pub const GC_FLAGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=200",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:G1NewSizePercent=30",
    "-XX:G1MaxNewSizePercent=40",
    "-XX:G1HeapRegionSize=8M",
    "-XX:G1ReservePercent=20",
    "-XX:G1HeapWastePercent=5",
    "-XX:G1MixedGCCountTarget=4",
    "-XX:InitiatingHeapOccupancyPercent=15",
    "-XX:G1MixedGCLiveThresholdPercent=90",
    "-XX:G1RSetUpdatingPauseTimePercent=5",
    "-XX:SurvivorRatio=32",
    "-XX:+PerfDisableSharedMem",
    "-XX:MaxTenuringThreshold=1",
];

/// ABOVE_NORMAL_PRIORITY_CLASS: the game ahead of background programs, not of Windows itself.
pub const ABOVE_NORMAL_PRIORITY: u32 = 0x0000_8000;

/// Asks Windows to run this Java on the high-performance graphics card, as
/// Settings → System → Display → Graphics does. On a laptop with two cards
/// Java otherwise often lands on the weaker built-in one. A choice already
/// made for this Java, by the user or before, is left as it is.
#[cfg(windows)]
pub fn prefer_strong_gpu(java: &Path) {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    const KEY: &str = r"HKCU\Software\Microsoft\DirectX\UserGpuPreferences";
    let Ok(exe) = std::path::absolute(java) else { return };
    let exe = exe.display().to_string();
    let reg = |args: &[&str]| {
        Command::new("reg")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000) // no console window
            .status()
            .is_ok_and(|s| s.success())
    };
    if reg(&["query", KEY, "/v", &exe]) {
        return;
    }
    reg(&["add", KEY, "/v", &exe, "/t", "REG_SZ", "/d", "GpuPreference=2;", "/f"]);
}

#[cfg(not(windows))]
pub fn prefer_strong_gpu(_java: &Path) {}

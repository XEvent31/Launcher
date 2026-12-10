fn main() {
    cf_key();
    tauri_build::build()
}

/// The CurseForge API key is built into the exe: from the KERTO_CF_KEY
/// environment variable (TEZGAH_CF_KEY, its name before the rename, still works), else from curseforge.key next to this file, which git
/// ignores, so the key never goes into the repository. It is stored masked, so
/// it does not sit in the exe as plain text (src/curseforge.rs unmasks it).
/// Without either the app is built with no key and uses the one set in Settings.
fn cf_key() {
    println!("cargo:rerun-if-env-changed=KERTO_CF_KEY");
    println!("cargo:rerun-if-env-changed=TEZGAH_CF_KEY");
    println!("cargo:rerun-if-changed=curseforge.key");
    let key = ["KERTO_CF_KEY", "TEZGAH_CF_KEY"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|k| !k.trim().is_empty())
        .or_else(|| std::fs::read_to_string("curseforge.key").ok())
        .unwrap_or_default();
    let masked: Vec<u8> = key.trim().bytes().enumerate().map(|(i, b)| b ^ mask(i)).collect();
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("cf_key.bin");
    std::fs::write(out, masked).unwrap();
}

/// Keep in step with `mask` in src/curseforge.rs.
fn mask(i: usize) -> u8 {
    (i as u8).wrapping_mul(73).wrapping_add(0x5c) ^ 0xa7
}

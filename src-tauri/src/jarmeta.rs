//! A mod's name and version from inside its jar, for mods that Modrinth does
//! not know (added by hand, from CurseForge or elsewhere): Fabric's
//! fabric.mod.json, Quilt's quilt.mod.json, Forge's and NeoForge's mods.toml,
//! and the mcmod.info of mods before 1.13.

use serde_json::Value;
use std::io::Read;
use std::path::Path;

#[derive(Debug, PartialEq)]
pub struct JarMeta {
    pub name: String,
    pub version: String,
}

/// What the jar says about itself, or None when it says nothing readable.
pub fn read(path: &Path) -> Option<JarMeta> {
    let mut zip = zip::ZipArchive::new(std::fs::File::open(path).ok()?).ok()?;
    let mut text = |name: &str| -> Option<String> {
        let mut f = zip.by_name(name).ok()?;
        let mut s = String::new();
        f.read_to_string(&mut s).ok()?;
        Some(s)
    };
    let manifest_version = text("META-INF/MANIFEST.MF").and_then(|m| {
        m.lines().find_map(|l| l.strip_prefix("Implementation-Version:").map(|v| v.trim().to_string()))
    });

    if let Some(j) = text("fabric.mod.json").and_then(|s| lenient_json(&s)) {
        return meta(j["name"].as_str().or(j["id"].as_str()), j["version"].as_str(), None);
    }
    if let Some(j) = text("quilt.mod.json").and_then(|s| lenient_json(&s)) {
        let q = &j["quilt_loader"];
        return meta(q["metadata"]["name"].as_str().or(q["id"].as_str()), q["version"].as_str(), None);
    }
    for toml in ["META-INF/neoforge.mods.toml", "META-INF/mods.toml"] {
        if let Some(t) = text(toml) {
            let name = toml_value(&t, "displayName").or_else(|| toml_value(&t, "modId"));
            return meta(name.as_deref(), toml_value(&t, "version").as_deref(), manifest_version.as_deref());
        }
    }
    if let Some(j) = text("mcmod.info").and_then(|s| lenient_json(&s)) {
        // a list of mods, or {"modList": [...]}
        let first = j.as_array().and_then(|a| a.first()).or_else(|| j["modList"].as_array().and_then(|a| a.first()))?;
        return meta(first["name"].as_str().or(first["modid"].as_str()), first["version"].as_str(), manifest_version.as_deref());
    }
    None
}

/// Version placeholders a build was meant to fill in, read from the manifest instead.
fn meta(name: Option<&str>, version: Option<&str>, fallback: Option<&str>) -> Option<JarMeta> {
    let name = name.map(str::trim).filter(|n| !n.is_empty())?;
    let unfilled = |v: &&str| v.contains("${") || v.trim().is_empty();
    let version = version.filter(|v| !unfilled(v)).or(fallback.filter(|v| !unfilled(v))).unwrap_or_default();
    Some(JarMeta { name: name.to_string(), version: version.trim().to_string() })
}

/// JSON as mods write it: some put raw line breaks inside strings.
fn lenient_json(s: &str) -> Option<Value> {
    serde_json::from_str(s).ok().or_else(|| serde_json::from_str(&s.replace(['\n', '\r', '\t'], " ")).ok())
}

/// The first `key = "value"` in the [[mods]] part of a mods.toml (or anywhere, if it has none).
fn toml_value(t: &str, key: &str) -> Option<String> {
    let body = t.split_once("[[mods]]").map(|(_, b)| b).unwrap_or(t);
    body.lines().find_map(|l| {
        let (k, v) = l.split_once('=')?;
        if k.trim() != key {
            return None;
        }
        let v = v.trim();
        let v = if let Some(rest) = v.strip_prefix("'''").or_else(|| v.strip_prefix("\"\"\"")) {
            rest.trim_end_matches(['\'', '"'])
        } else if let Some(rest) = v.strip_prefix('"') {
            rest.split('"').next().unwrap_or_default()
        } else if let Some(rest) = v.strip_prefix('\'') {
            rest.split('\'').next().unwrap_or_default()
        } else {
            v.split('#').next().unwrap_or_default().trim()
        };
        Some(v.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn jar(files: &[(&str, &str)]) -> std::path::PathBuf {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("kerto-jarmeta-{}-{n}.jar", std::process::id()));
        let mut z = zip::ZipWriter::new(std::fs::File::create(&p).unwrap());
        for (name, body) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(body.as_bytes()).unwrap();
        }
        z.finish().unwrap();
        p
    }

    fn check(files: &[(&str, &str)], name: &str, version: &str) {
        let p = jar(files);
        assert_eq!(read(&p), Some(JarMeta { name: name.into(), version: version.into() }));
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn fabric_and_quilt() {
        check(&[("fabric.mod.json", r#"{"id":"sodium","name":"Sodium","version":"0.5.8"}"#)], "Sodium", "0.5.8");
        check(&[("quilt.mod.json", r#"{"quilt_loader":{"id":"q","version":"1.0","metadata":{"name":"Q Mod"}}}"#)], "Q Mod", "1.0");
    }

    #[test]
    fn forge_toml_with_version_from_the_manifest() {
        let toml = "modLoader=\"javafml\"\n[[mods]]\nmodId=\"create\"\nversion=\"${file.jarVersion}\"\ndisplayName=\"Create\" # the name\n";
        check(&[("META-INF/mods.toml", toml), ("META-INF/MANIFEST.MF", "Manifest-Version: 1.0\r\nImplementation-Version: 6.0.4\r\n")], "Create", "6.0.4");
        check(&[("META-INF/neoforge.mods.toml", "[[mods]]\nmodId='jei'\nversion='19.21.0'\n")], "jei", "19.21.0");
    }

    #[test]
    fn old_mcmod_info() {
        check(&[("mcmod.info", "[{\"modid\":\"jei\",\"name\":\"Just Enough Items\",\"version\":\"4.16.1\"}]")], "Just Enough Items", "4.16.1");
        check(&[("mcmod.info", "{\"modList\":[{\"modid\":\"x\",\"name\":\"X\",\"version\":\"1\"}]}")], "X", "1");
    }

    #[test]
    fn nothing_readable() {
        let p = jar(&[("readme.txt", "hi")]);
        assert_eq!(read(&p), None);
        std::fs::remove_file(p).unwrap();
    }
}

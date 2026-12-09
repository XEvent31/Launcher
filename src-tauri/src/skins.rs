//! Skin files: which arm model a skin is drawn for, and the skins an account
//! wore before, so it can go back to one.

use crate::state::AppState;
use crate::util::{read_json, write_atomic, write_json};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::path::PathBuf;

/// How many earlier skins an account keeps.
const RECENT: usize = 9;

/// Decodes a PNG into 8-bit RGBA: (width, height, pixels).
fn rgba(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let mut dec = png::Decoder::new(bytes);
    // palettes, grey and 16-bit all come out as 8-bit samples with alpha
    dec.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width, info.height);
    let px = match info.color_type {
        png::ColorType::Rgba => buf[..info.buffer_size()].to_vec(),
        png::ColorType::GrayscaleAlpha => buf[..info.buffer_size()].chunks(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect(),
        _ => return None,
    };
    Some((w, h, px))
}

/// Whether a skin is drawn for the slim (3 pixel) arms. On a slim skin the
/// strip a wide arm would use past the back of each arm is left empty: x 54–55
/// at y 20–31 for the right arm, x 46–47 at y 52–63 for the left. Old 64×32
/// skins are always wide. None when the file cannot be read.
pub fn is_slim(bytes: &[u8]) -> Option<bool> {
    let (w, h, px) = rgba(bytes)?;
    if (w, h) != (64, 64) {
        return Some(false);
    }
    let empty = |x0: u32, y0: u32| (y0..y0 + 12).all(|y| (x0..x0 + 2).all(|x| px[((y * w + x) * 4 + 3) as usize] == 0));
    Some(empty(54, 20) && empty(46, 52))
}

#[derive(Serialize, Deserialize, Clone)]
struct RecentEntry {
    hash: String,
    slim: bool,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct RecentSkin {
    pub file: String,
    pub slim: bool,
}

/// The launcher's folder for one account's skin files.
pub fn account_dir(st: &AppState, uuid: &str) -> PathBuf {
    st.paths.root.join("skins").join(uuid.replace('-', ""))
}

/// Recent skins are read and written one at a time.
static RECENT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Notes that the account wears this skin now: it moves to the front of the
/// account's recent skins, kept as a copy of its own. Returns the skin's hash.
pub async fn wear(st: &AppState, uuid: &str, file: &str, slim: bool) -> Result<String> {
    let bytes = tokio::fs::read(file).await?;
    let hash = hex::encode(Sha1::digest(&bytes));
    let dir = account_dir(st, uuid);
    let _g = RECENT_LOCK.lock().await;
    let copy = dir.join("recent").join(format!("{hash}.png"));
    if !copy.exists() {
        tokio::fs::create_dir_all(copy.parent().unwrap()).await?;
        write_atomic(&copy, &bytes).await?;
    }
    let index = dir.join("recent.json");
    let mut list: Vec<RecentEntry> = read_json(&index).await.unwrap_or_default();
    if list.first().is_some_and(|e| e.hash == hash && e.slim == slim) {
        return Ok(hash);
    }
    list.retain(|e| e.hash != hash);
    list.insert(0, RecentEntry { hash: hash.clone(), slim });
    // the current skin plus the earlier ones
    for old in list.iter().skip(RECENT + 1) {
        let _ = tokio::fs::remove_file(dir.join("recent").join(format!("{}.png", old.hash))).await;
    }
    list.truncate(RECENT + 1);
    write_json(&index, &list).await?;
    Ok(hash)
}

/// The skins the account wore before, newest first, without the one it wears now.
pub async fn recent(st: &AppState, uuid: &str, wearing: Option<&str>) -> Vec<RecentSkin> {
    let dir = account_dir(st, uuid);
    let _g = RECENT_LOCK.lock().await;
    let list: Vec<RecentEntry> = read_json(&dir.join("recent.json")).await.unwrap_or_default();
    list.into_iter()
        .filter(|e| Some(e.hash.as_str()) != wearing)
        .filter_map(|e| {
            let file = dir.join("recent").join(format!("{}.png", e.hash));
            file.is_file().then(|| RecentSkin { file: file.display().to_string(), slim: e.slim })
        })
        .take(RECENT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 64×64 RGBA skin, opaque everywhere except the given rectangles.
    fn skin(holes: &[(u32, u32, u32, u32)]) -> Vec<u8> {
        let mut px = vec![255u8; 64 * 64 * 4];
        for &(x0, y0, w, h) in holes {
            for y in y0..y0 + h {
                for x in x0..x0 + w {
                    px[((y * 64 + x) * 4 + 3) as usize] = 0;
                }
            }
        }
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 64, 64);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&px).unwrap();
        out
    }

    #[test]
    fn tells_slim_from_wide() {
        assert_eq!(is_slim(&skin(&[])), Some(false));
        assert_eq!(is_slim(&skin(&[(54, 20, 2, 12), (46, 52, 2, 12)])), Some(true));
        // one empty strip alone is not enough
        assert_eq!(is_slim(&skin(&[(54, 20, 2, 12)])), Some(false));
        assert_eq!(is_slim(b"not a png"), None);
    }
}

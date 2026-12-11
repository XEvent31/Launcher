//! The instance's server list: the game keeps it in servers.dat, an
//! uncompressed NBT file. Read to show it, written to add or remove one, and
//! the arguments that make the game join one as it starts.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::Path;

/// An NBT value, enough of the format to read the file and write it back as it was.
#[derive(Clone, Debug, PartialEq)]
enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Bytes(Vec<i8>),
    Str(String),
    /// the element type, kept for an empty list
    List(u8, Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    Ints(Vec<i32>),
    Longs(Vec<i64>),
}

impl Tag {
    fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::Bytes(_) => 7,
            Tag::Str(_) => 8,
            Tag::List(..) => 9,
            Tag::Compound(_) => 10,
            Tag::Ints(_) => 11,
            Tag::Longs(_) => 12,
        }
    }
    fn get(&self, key: &str) -> Option<&Tag> {
        match self {
            Tag::Compound(v) => v.iter().find(|(k, _)| k == key).map(|(_, t)| t),
            _ => None,
        }
    }
    fn str(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Tag::Str(s) => Some(s),
            _ => None,
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8]> {
        if self.0.len() < n {
            bail!("servers.dat ends early");
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn i16(&mut self) -> Result<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into()?))
    }
    fn i32(&mut self) -> Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into()?))
    }
    fn i64(&mut self) -> Result<i64> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into()?))
    }
    fn len(&mut self) -> Result<usize> {
        let n = self.i32()?;
        if n < 0 || n as usize > self.0.len() {
            bail!("bad length in servers.dat");
        }
        Ok(n as usize)
    }
    fn string(&mut self) -> Result<String> {
        let n = self.i16()? as u16 as usize;
        Ok(String::from_utf8_lossy(self.take(n)?).into_owned())
    }
    fn tag(&mut self, id: u8, depth: u32) -> Result<Tag> {
        if depth > 64 {
            bail!("servers.dat nests too deep");
        }
        Ok(match id {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(f32::from_bits(self.i32()? as u32)),
            6 => Tag::Double(f64::from_bits(self.i64()? as u64)),
            7 => {
                let n = self.len()?;
                Tag::Bytes(self.take(n)?.iter().map(|b| *b as i8).collect())
            }
            8 => Tag::Str(self.string()?),
            9 => {
                let el = self.u8()?;
                let n = self.len()?;
                let mut v = Vec::with_capacity(n.min(1024));
                for _ in 0..n {
                    v.push(self.tag(el, depth + 1)?);
                }
                Tag::List(el, v)
            }
            10 => {
                let mut v = Vec::new();
                loop {
                    let t = self.u8()?;
                    if t == 0 {
                        break;
                    }
                    let k = self.string()?;
                    v.push((k, self.tag(t, depth + 1)?));
                }
                Tag::Compound(v)
            }
            11 => {
                let n = self.len()?;
                Tag::Ints((0..n).map(|_| self.i32()).collect::<Result<_>>()?)
            }
            12 => {
                let n = self.len()?;
                Tag::Longs((0..n).map(|_| self.i64()).collect::<Result<_>>()?)
            }
            _ => bail!("unknown tag {id} in servers.dat"),
        })
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    let b = s.as_bytes();
    let n = b.len().min(u16::MAX as usize);
    out.extend((n as u16).to_be_bytes());
    out.extend(&b[..n]);
}

fn write(out: &mut Vec<u8>, t: &Tag) {
    match t {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend(v.to_be_bytes()),
        Tag::Int(v) => out.extend(v.to_be_bytes()),
        Tag::Long(v) => out.extend(v.to_be_bytes()),
        Tag::Float(v) => out.extend(v.to_bits().to_be_bytes()),
        Tag::Double(v) => out.extend(v.to_bits().to_be_bytes()),
        Tag::Bytes(v) => {
            out.extend((v.len() as i32).to_be_bytes());
            out.extend(v.iter().map(|b| *b as u8));
        }
        Tag::Str(s) => write_str(out, s),
        Tag::List(el, v) => {
            out.push(v.first().map(Tag::id).unwrap_or(*el));
            out.extend((v.len() as i32).to_be_bytes());
            v.iter().for_each(|t| write(out, t));
        }
        Tag::Compound(v) => {
            for (k, t) in v {
                out.push(t.id());
                write_str(out, k);
                write(out, t);
            }
            out.push(0);
        }
        Tag::Ints(v) => {
            out.extend((v.len() as i32).to_be_bytes());
            v.iter().for_each(|i| out.extend(i.to_be_bytes()));
        }
        Tag::Longs(v) => {
            out.extend((v.len() as i32).to_be_bytes());
            v.iter().for_each(|i| out.extend(i.to_be_bytes()));
        }
    }
}

/// The file's root compound; an empty one when there is no file yet.
fn read(path: &Path) -> Result<Tag> {
    let Ok(bytes) = std::fs::read(path) else { return Ok(Tag::Compound(Vec::new())) };
    let mut r = Reader(&bytes);
    if r.u8()? != 10 {
        bail!("servers.dat is not a compound");
    }
    r.string()?;
    r.tag(10, 0)
}

fn save(path: &Path, root: &Tag) -> Result<()> {
    let mut out = vec![10];
    write_str(&mut out, "");
    write(&mut out, root);
    // the old file stays as servers.dat_old, as the game itself keeps it
    if path.exists() {
        let _ = std::fs::copy(path, path.with_file_name("servers.dat_old"));
    }
    let tmp = path.with_extension("dat.tmp");
    std::fs::write(&tmp, out)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn entries(root: &Tag) -> Vec<Tag> {
    match root.get("servers") {
        Some(Tag::List(_, v)) => v.clone(),
        _ => Vec::new(),
    }
}

fn set_entries(root: &mut Tag, list: Vec<Tag>) {
    let Tag::Compound(v) = root else { return };
    let list = Tag::List(10, list);
    match v.iter_mut().find(|(k, _)| k == "servers") {
        Some((_, t)) => *t = list,
        None => v.push(("servers".into(), list)),
    }
}

/// One server in the list, as the interface shows it.
#[derive(Serialize)]
pub struct Server {
    pub name: String,
    pub address: String,
    /// the server's own picture as a data URL, saved when the game last pinged it
    pub icon: Option<String>,
}

pub fn list(game_dir: &Path) -> Result<Vec<Server>> {
    let root = read(&game_dir.join("servers.dat"))?;
    Ok(entries(&root)
        .iter()
        // a server the game hides (it came with a "hidden" flag) is not shown there either
        .filter(|s| s.get("hidden") != Some(&Tag::Byte(1)))
        .filter_map(|s| {
            let address = s.str("ip")?.trim().to_string();
            if address.is_empty() {
                return None;
            }
            Some(Server {
                name: s.str("name").unwrap_or(&address).to_string(),
                icon: s.str("icon").filter(|i| !i.is_empty()).map(|i| format!("data:image/png;base64,{i}")),
                address,
            })
        })
        .collect())
}

/// Adds a server to the top of the list, as the game does with a new one.
pub fn add(game_dir: &Path, name: &str, address: &str) -> Result<()> {
    let address = address.trim();
    if address.is_empty() || address.contains(char::is_whitespace) {
        bail!("BAD_ADDRESS");
    }
    let name = match name.trim() {
        "" => "Minecraft Server",
        n => n,
    };
    std::fs::create_dir_all(game_dir)?;
    let path = game_dir.join("servers.dat");
    let mut root = read(&path)?;
    let mut list = entries(&root);
    list.retain(|s| s.str("ip").map(str::trim) != Some(address));
    list.insert(0, Tag::Compound(vec![("ip".into(), Tag::Str(address.into())), ("name".into(), Tag::Str(name.into()))]));
    set_entries(&mut root, list);
    save(&path, &root)
}

/// Takes a server off the list by its address.
pub fn remove(game_dir: &Path, address: &str) -> Result<()> {
    let path = game_dir.join("servers.dat");
    let mut root = read(&path)?;
    let mut list = entries(&root);
    let before = list.len();
    list.retain(|s| s.str("ip").map(str::trim) != Some(address.trim()));
    if list.len() == before {
        return Ok(());
    }
    set_entries(&mut root, list);
    save(&path, &root)
}

/// Whether this Minecraft version takes --quickPlayMultiplayer (1.20 and later);
/// older ones take --server and --port.
fn has_quick_play(mc: &str) -> bool {
    let mut parts = mc.split(['.', '-', ' ']);
    match (parts.next().and_then(|p| p.parse::<u32>().ok()), parts.next().and_then(|p| p.parse::<u32>().ok())) {
        (Some(1), Some(minor)) => minor >= 20,
        (Some(1), None) => false,
        // 26.1 and on; a snapshot like 24w14a
        (Some(_), _) => true,
        _ => mc.split('w').next().and_then(|y| y.parse::<u32>().ok()).is_some_and(|y| y >= 23),
    }
}

/// The game arguments that join `address` as soon as the game is up.
pub fn join_args(mc: &str, address: &str) -> Result<Vec<String>> {
    let address = address.trim();
    if address.is_empty() || address.contains(char::is_whitespace) {
        bail!("BAD_ADDRESS");
    }
    if has_quick_play(mc) {
        return Ok(vec!["--quickPlayMultiplayer".into(), address.into()]);
    }
    // "host:port", "[v6]:port" or just a host
    let (host, port) = match address.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(':') && p.parse::<u16>().is_ok() => (h.trim_matches(['[', ']']), p),
        _ => (address, "25565"),
    };
    let port: u16 = port.parse().context("BAD_ADDRESS")?;
    Ok(vec!["--server".into(), host.into(), "--port".into(), port.to_string()])
}

/// The game arguments that open the world in saves/`folder` as soon as the
/// game is up. Only 1.20 and later can.
pub fn world_args(mc: &str, folder: &str) -> Result<Vec<String>> {
    if !crate::util::plain_name(folder) {
        bail!("NO_WORLD");
    }
    if !has_quick_play(mc) {
        bail!("QUICKPLAY_OLD");
    }
    Ok(vec!["--quickPlaySingleplayer".into(), folder.into()])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("kerto-servers-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn add_list_remove_round_trip() {
        let dir = tmp();
        assert!(list(&dir).unwrap().is_empty());
        add(&dir, "Hypixel", "mc.hypixel.net").unwrap();
        add(&dir, "", "play.example.org:25570").unwrap();
        // the same address again moves it to the top instead of a second entry
        add(&dir, "Hypixel", "mc.hypixel.net").unwrap();
        let l = list(&dir).unwrap();
        assert_eq!(l.iter().map(|s| s.address.as_str()).collect::<Vec<_>>(), ["mc.hypixel.net", "play.example.org:25570"]);
        assert_eq!(l[1].name, "Minecraft Server");
        remove(&dir, "mc.hypixel.net").unwrap();
        assert_eq!(list(&dir).unwrap().len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn keeps_what_it_does_not_know() {
        let dir = tmp();
        // a file as the game writes it, with fields of its own
        let root = Tag::Compound(vec![(
            "servers".into(),
            Tag::List(
                10,
                vec![Tag::Compound(vec![
                    ("ip".into(), Tag::Str("a.b".into())),
                    ("name".into(), Tag::Str("A".into())),
                    ("icon".into(), Tag::Str("iVBO".into())),
                    ("acceptTextures".into(), Tag::Byte(1)),
                ])],
            ),
        )]);
        save(&dir.join("servers.dat"), &root).unwrap();
        add(&dir, "B", "c.d").unwrap();
        let back = read(&dir.join("servers.dat")).unwrap();
        let l = entries(&back);
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].get("acceptTextures"), Some(&Tag::Byte(1)));
        assert_eq!(list(&dir).unwrap()[1].icon.as_deref(), Some("data:image/png;base64,iVBO"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn join_arguments() {
        assert_eq!(join_args("1.21.4", "a.b").unwrap(), ["--quickPlayMultiplayer", "a.b"]);
        assert_eq!(join_args("26.1", "a.b:1").unwrap(), ["--quickPlayMultiplayer", "a.b:1"]);
        assert_eq!(join_args("1.19.2", "a.b:25570").unwrap(), ["--server", "a.b", "--port", "25570"]);
        assert_eq!(join_args("1.12.2", "a.b").unwrap(), ["--server", "a.b", "--port", "25565"]);
        assert!(join_args("1.20", " ").is_err());
    }

    #[test]
    fn world_arguments() {
        assert_eq!(world_args("1.21.1", "New World").unwrap(), ["--quickPlaySingleplayer", "New World"]);
        assert!(world_args("1.19.4", "New World").is_err());
        assert!(world_args("1.21", "../x").is_err());
    }
}

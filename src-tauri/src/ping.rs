//! Asks a Minecraft server how it is, as the game's server list does
//! ("Server List Ping", 1.7 and later): the address is looked up through its
//! _minecraft._tcp SRV record first, then the server is asked for its status
//! and pinged once for the delay.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Serialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub online: bool,
    /// the message of the day, without its colour codes
    pub motd: String,
    pub players: Option<u64>,
    pub max_players: Option<u64>,
    /// the server's version name, as "Paper 1.21.4"
    pub version: String,
    pub ping_ms: Option<u64>,
    /// the server's own picture, a data URL
    pub icon: Option<String>,
}

/// The status of a server; an unreachable one is reported offline, not as an error.
pub async fn status(address: &str) -> Status {
    match tokio::time::timeout(TIMEOUT * 2, ask(address)).await {
        Ok(Ok(s)) => s,
        _ => Status::default(),
    }
}

/// "host", "host:port" or "[v6]:port", as the game takes it.
fn split(address: &str) -> Result<(String, Option<u16>)> {
    let a = address.trim();
    if a.is_empty() || a.contains(char::is_whitespace) {
        bail!("BAD_ADDRESS");
    }
    if let Some(rest) = a.strip_prefix('[') {
        let (host, tail) = rest.split_once(']').context("BAD_ADDRESS")?;
        let port = tail.strip_prefix(':').map(|p| p.parse::<u16>()).transpose().context("BAD_ADDRESS")?;
        return Ok((host.to_string(), port));
    }
    match a.rsplit_once(':') {
        // more than one ':' is an IPv6 address without a port
        Some((h, p)) if !h.contains(':') => Ok((h.to_string(), Some(p.parse().context("BAD_ADDRESS")?))),
        _ => Ok((a.to_string(), None)),
    }
}

/// Where to connect: an address with a port goes there; a bare host is
/// looked up as the game does, through its SRV record, else port 25565.
async fn resolve(host: &str, port: Option<u16>) -> (String, u16) {
    if let Some(p) = port {
        return (host.to_string(), p);
    }
    if host.parse::<std::net::IpAddr>().is_err() {
        if let Ok(builder) = hickory_resolver::TokioResolver::builder_tokio() {
            if let Ok(resolver) = builder.build() {
                if let Ok(Ok(found)) = tokio::time::timeout(TIMEOUT, resolver.srv_lookup(format!("_minecraft._tcp.{host}."))).await {
                    let best = found
                        .answers()
                        .iter()
                        .filter_map(|r| match &r.data {
                            hickory_resolver::proto::rr::RData::SRV(s) => Some(s.clone()),
                            _ => None,
                        })
                        .min_by_key(|s| (s.priority, std::cmp::Reverse(s.weight)));
                    if let Some(s) = best {
                        let target = s.target.to_utf8();
                        return (target.trim_end_matches('.').to_string(), s.port);
                    }
                }
            }
        }
    }
    (host.to_string(), 25565)
}

fn varint(out: &mut Vec<u8>, mut v: i32) {
    loop {
        let mut b = (v & 0x7f) as u8;
        v = ((v as u32) >> 7) as i32;
        if v != 0 {
            b |= 0x80;
        }
        out.push(b);
        if v == 0 {
            break;
        }
    }
}

fn packet(id: i32, body: &[u8]) -> Vec<u8> {
    let mut inner = Vec::new();
    varint(&mut inner, id);
    inner.extend_from_slice(body);
    let mut out = Vec::new();
    varint(&mut out, inner.len() as i32);
    out.extend(inner);
    out
}

async fn read_varint(s: &mut TcpStream) -> Result<i32> {
    let mut v: u32 = 0;
    for i in 0..5 {
        let b = s.read_u8().await?;
        v |= ((b & 0x7f) as u32) << (7 * i);
        if b & 0x80 == 0 {
            return Ok(v as i32);
        }
    }
    bail!("varint too long")
}

async fn ask(address: &str) -> Result<Status> {
    let (host, port) = split(address)?;
    let (target, port) = resolve(&host, port).await;
    let mut s = tokio::time::timeout(TIMEOUT, TcpStream::connect((target.as_str(), port))).await.context("timeout")??;
    s.set_nodelay(true)?;

    // handshake, asking for the status; -1: the version is not known yet.
    // The host sent is the one the user typed, as the game sends it.
    let mut hs = Vec::new();
    varint(&mut hs, -1);
    varint(&mut hs, host.len() as i32);
    hs.extend_from_slice(host.as_bytes());
    hs.extend_from_slice(&port.to_be_bytes());
    varint(&mut hs, 1);
    s.write_all(&packet(0, &hs)).await?;
    s.write_all(&packet(0, &[])).await?;

    let json = tokio::time::timeout(TIMEOUT, async {
        let len = read_varint(&mut s).await?;
        if !(1..=1 << 21).contains(&len) {
            bail!("bad length");
        }
        let id = read_varint(&mut s).await?;
        if id != 0 {
            bail!("unexpected packet");
        }
        let n = read_varint(&mut s).await?;
        if !(0..=1 << 21).contains(&n) {
            bail!("bad length");
        }
        let mut buf = vec![0; n as usize];
        s.read_exact(&mut buf).await?;
        anyhow::Ok(String::from_utf8_lossy(&buf).into_owned())
    })
    .await
    .context("timeout")??;
    let v: Value = serde_json::from_str(&json)?;

    // the delay: one ping, timed; a server that does not answer it is still online
    let sent = Instant::now();
    let ping_ms = async {
        s.write_all(&packet(1, &0x4b65_7274_6f00_0000i64.to_be_bytes())).await?;
        let _len = read_varint(&mut s).await?;
        let mut rest = [0u8; 9];
        s.read_exact(&mut rest).await?;
        anyhow::Ok(sent.elapsed().as_millis() as u64)
    };
    let ping_ms = tokio::time::timeout(TIMEOUT, ping_ms).await.ok().and_then(Result::ok);

    Ok(Status {
        online: true,
        motd: strip_codes(&chat_text(&v["description"])).trim().to_string(),
        players: v["players"]["online"].as_u64(),
        max_players: v["players"]["max"].as_u64(),
        version: strip_codes(v["version"]["name"].as_str().unwrap_or_default()),
        ping_ms,
        icon: v["favicon"].as_str().filter(|f| f.starts_with("data:image/png;base64,")).map(str::to_string),
    })
}

/// The plain text of a chat component: a string, or {"text", "extra": [...]}, or a list.
fn chat_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Array(a) => a.iter().map(chat_text).collect(),
        Value::Object(o) => {
            let mut s = o.get("text").map(chat_text).unwrap_or_default();
            if let Some(Value::Array(extra)) = o.get("extra") {
                s.extend(extra.iter().map(chat_text));
            }
            s
        }
        _ => String::new(),
    }
}

/// Text without the § colour and style codes.
fn strip_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        assert_eq!(split("mc.example.org").unwrap(), ("mc.example.org".into(), None));
        assert_eq!(split("1.2.3.4:25570").unwrap(), ("1.2.3.4".into(), Some(25570)));
        assert_eq!(split("[::1]:25565").unwrap(), ("::1".into(), Some(25565)));
        assert_eq!(split("::1").unwrap(), ("::1".into(), None));
        assert!(split("a b").is_err() && split("a:x").is_err());
    }

    #[test]
    fn motd_text() {
        let v: Value = serde_json::from_str(r#"{"text":"§aHello ","extra":[{"text":"§lworld"},"!"]}"#).unwrap();
        assert_eq!(strip_codes(&chat_text(&v)), "Hello world!");
        assert_eq!(strip_codes("§6A §r§kB"), "A B");
    }

    #[test]
    fn varints() {
        let mut v = Vec::new();
        varint(&mut v, 300);
        assert_eq!(v, [0xac, 0x02]);
        v.clear();
        varint(&mut v, -1);
        assert_eq!(v, [0xff, 0xff, 0xff, 0xff, 0x0f]);
    }

    /// Asks a real server; run by hand with --ignored.
    #[tokio::test]
    #[ignore]
    async fn live() {
        println!("{:?}", status("mc.hypixel.net").await);
    }
}

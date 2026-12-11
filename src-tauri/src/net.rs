use anyhow::{bail, Result};
use futures::StreamExt;
use reqwest::Client;
use serde::de::DeserializeOwned;
use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub fn client() -> Client {
    Client::builder()
        .user_agent(concat!("kerto-launcher/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(60))
        .pool_max_idle_per_host(32)
        .build()
        .expect("http client")
}

#[derive(Clone, Debug)]
pub struct Dl {
    pub url: String,
    pub path: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
}

tokio::task_local! {
    /// Set while an instance is repaired: files on disk are hashed, not only measured.
    pub static VERIFY: bool;
}

fn verifying() -> bool {
    VERIFY.try_with(|v| *v).unwrap_or(false)
}

pub fn file_sha1(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha1::new();
    std::io::copy(&mut f, &mut h).ok()?;
    Some(hex::encode(h.finalize()))
}

/// Size is the fast check the official launcher uses too; hashing thousands of
/// assets on every start would make launches slow. A repair hashes them.
async fn needs_download(d: &Dl, verify: bool) -> bool {
    let wrong_size = match tokio::fs::metadata(&d.path).await {
        Err(_) => return true,
        Ok(m) => match d.size {
            Some(s) if s > 0 => m.len() != s,
            _ => m.len() == 0,
        },
    };
    if wrong_size || !verify {
        return wrong_size;
    }
    let Some(expected) = d.sha1.clone() else { return false };
    let path = d.path.clone();
    let got = tokio::task::spawn_blocking(move || file_sha1(&path)).await.ok().flatten();
    !got.is_some_and(|g| g.eq_ignore_ascii_case(&expected))
}

async fn fetch_once(client: &Client, d: &Dl) -> Result<()> {
    if let Some(parent) = d.path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    let resp = client.get(&d.url).send().await?.error_for_status()?;
    let mut tmp = d.path.clone().into_os_string();
    tmp.push(".part");
    let tmp = PathBuf::from(tmp);
    let mut file = tokio::fs::File::create(&tmp).await?;
    let mut hasher = Sha1::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    drop(file);
    if let Some(expected) = &d.sha1 {
        let got = hex::encode(hasher.finalize());
        if !got.eq_ignore_ascii_case(expected) {
            let _ = tokio::fs::remove_file(&tmp).await;
            bail!("hash mismatch: {}", d.url);
        }
    }
    tokio::fs::rename(&tmp, &d.path).await?;
    Ok(())
}

pub async fn fetch(client: &Client, d: &Dl) -> Result<()> {
    let mut last = None;
    for attempt in 0..3u64 {
        match fetch_once(client, d).await {
            Ok(()) => return Ok(()),
            Err(e) => {
                last = Some(e);
                tokio::time::sleep(Duration::from_millis(400 * (attempt + 1))).await;
            }
        }
    }
    Err(last.unwrap())
}

pub async fn fetch_all(
    client: &Client,
    items: Vec<Dl>,
    concurrency: usize,
    progress: impl Fn(u64, u64),
) -> Result<()> {
    let mut seen = HashSet::new();
    let items: Vec<Dl> = items.into_iter().filter(|d| !d.url.is_empty() && seen.insert(d.path.clone())).collect();
    let verify = verifying();
    let todo: Vec<Dl> = futures::stream::iter(items.into_iter().map(|d| async move { needs_download(&d, verify).await.then_some(d) }))
        .buffer_unordered(if verify { 16 } else { 64 })
        .filter_map(|d| async move { d })
        .collect()
        .await;
    let total = todo.len() as u64;
    progress(0, total);
    if total == 0 {
        return Ok(());
    }
    let mut stream = futures::stream::iter(todo.into_iter().map(|d| {
        let c = client.clone();
        async move { fetch(&c, &d).await }
    }))
    .buffer_unordered(concurrency.max(1));
    let mut done = 0;
    while let Some(r) = stream.next().await {
        r?;
        done += 1;
        progress(done, total);
    }
    Ok(())
}

pub async fn get_json<T: DeserializeOwned>(client: &Client, url: &str) -> Result<T> {
    Ok(client.get(url).send().await?.error_for_status()?.json().await?)
}

/// Fetches when the copy on disk is older than `max_age`, and falls back to the
/// copy on disk when offline.
pub async fn get_json_cached<T: DeserializeOwned>(
    client: &Client,
    url: &str,
    cache: &Path,
    max_age: Duration,
) -> Result<T> {
    let fresh = tokio::fs::metadata(cache)
        .await
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.elapsed().ok())
        .map(|age| age < max_age)
        .unwrap_or(false);
    if fresh {
        if let Ok(v) = crate::util::read_json(cache).await {
            return Ok(v);
        }
    }
    let fetched: Result<serde_json::Value> = async {
        Ok(client.get(url).send().await?.error_for_status()?.json().await?)
    }
    .await;
    match fetched {
        Ok(v) => {
            let _ = crate::util::write_json(cache, &v).await;
            Ok(serde_json::from_value(v)?)
        }
        Err(e) => match crate::util::read_json(cache).await {
            Ok(v) => Ok(v),
            Err(_) => Err(e),
        },
    }
}

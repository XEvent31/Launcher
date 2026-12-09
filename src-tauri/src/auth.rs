use crate::state::AppState;
use crate::util::{now_ms, offline_uuid, read_json, write_json};
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;
use std::time::Duration;

const SCOPE: &str = "XboxLive.signin offline_access";
const TOKEN_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/token";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub uuid: String,
    pub name: String,
    /// "msa" or "offline"
    pub kind: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub expires_at: i64,
    #[serde(default)]
    pub xuid: Option<String>,
    #[serde(default)]
    pub skin_url: Option<String>,
    /// Signed in through login.live.com with the Minecraft Launcher's public client
    #[serde(default)]
    pub live: bool,
    /// Offline accounts: skin and cape files kept by the launcher
    #[serde(default)]
    pub local_skin: Option<String>,
    #[serde(default)]
    pub local_slim: bool,
    #[serde(default)]
    pub local_cape: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
pub struct AccountStore {
    pub active: Option<String>,
    pub accounts: Vec<Account>,
}

/// What the interface may see: never tokens.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct AccountView {
    pub uuid: String,
    pub name: String,
    pub kind: String,
    pub skin_url: Option<String>,
    /// An offline account's own skin, a local file
    pub skin_file: Option<String>,
    pub active: bool,
}

pub async fn load(st: &AppState) -> AccountStore {
    read_json(&st.paths.accounts_file()).await.unwrap_or_default()
}

pub async fn save(st: &AppState, store: &AccountStore) -> Result<()> {
    write_json(&st.paths.accounts_file(), store).await
}

pub fn views(store: &AccountStore) -> Vec<AccountView> {
    store
        .accounts
        .iter()
        .map(|a| AccountView {
            uuid: a.uuid.clone(),
            name: a.name.clone(),
            kind: a.kind.clone(),
            skin_url: a.skin_url.clone(),
            skin_file: a.local_skin.clone(),
            active: store.active.as_deref() == Some(&a.uuid),
        })
        .collect()
}

pub fn valid_offline_name(name: &str) -> bool {
    (3..=16).contains(&name.len()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub async fn upsert(st: &AppState, account: Account) -> Result<()> {
    let _g = st.accounts_lock.lock().await;
    let mut store = load(st).await;
    store.accounts.retain(|a| a.uuid != account.uuid);
    store.active = Some(account.uuid.clone());
    store.accounts.push(account);
    save(st, &store).await
}

pub fn offline_account(name: &str) -> Account {
    Account {
        uuid: offline_uuid(name),
        name: name.to_string(),
        kind: "offline".into(),
        access_token: "0".into(),
        refresh_token: None,
        expires_at: i64::MAX,
        xuid: None,
        skin_url: None,
        live: false,
        local_skin: None,
        local_slim: false,
        local_cape: None,
    }
}

fn client_id(id: &str) -> Result<&str> {
    if id.trim().is_empty() {
        bail!("NO_CLIENT_ID");
    }
    Ok(id.trim())
}

async fn minecraft_login(st: &AppState, ms_access: &str, refresh: Option<String>, live: bool) -> Result<Account> {
    let http = &st.http;
    // Azure v2 tokens go in as "d=", login.live.com tickets as "t="
    let tickets = if live { ["t=", "d="] } else { ["d=", "t="] };
    let mut xbl = None;
    for prefix in tickets {
        let resp = http
            .post("https://user.auth.xboxlive.com/user/authenticate")
            .json(&json!({
                "Properties": { "AuthMethod": "RPS", "SiteName": "user.auth.xboxlive.com", "RpsTicket": format!("{prefix}{ms_access}") },
                "RelyingParty": "http://auth.xboxlive.com",
                "TokenType": "JWT"
            }))
            .send()
            .await?;
        if resp.status().is_success() {
            xbl = Some(resp.json::<Value>().await?);
            break;
        }
    }
    let xbl = xbl.context("Xbox Live")?;
    let xbl_token = xbl["Token"].as_str().context("Xbox token")?;
    let uhs = xbl["DisplayClaims"]["xui"][0]["uhs"].as_str().context("Xbox uhs")?;

    let xsts_resp = http
        .post("https://xsts.auth.xboxlive.com/xsts/authorize")
        .json(&json!({
            "Properties": { "SandboxId": "RETAIL", "UserTokens": [xbl_token] },
            "RelyingParty": "rp://api.minecraftservices.com/",
            "TokenType": "JWT"
        }))
        .send()
        .await?;
    if xsts_resp.status().as_u16() == 401 {
        let body: Value = xsts_resp.json().await.unwrap_or_default();
        let code = body["XErr"].as_u64().unwrap_or(0);
        bail!(match code {
            2148916233 => "NO_XBOX",
            2148916235 => "XBOX_REGION",
            2148916236 | 2148916237 | 2148916238 => "XBOX_CHILD",
            _ => "XSTS",
        });
    }
    let xsts: Value = xsts_resp.error_for_status()?.json().await?;
    let xsts_token = xsts["Token"].as_str().context("XSTS token")?;
    let xuid = xsts["DisplayClaims"]["xui"][0]["xid"].as_str().map(str::to_string);

    let mc_resp = http
        .post("https://api.minecraftservices.com/authentication/login_with_xbox")
        .json(&json!({ "identityToken": format!("XBL3.0 x={uhs};{xsts_token}") }))
        .send()
        .await?;
    if mc_resp.status().as_u16() == 403 {
        bail!("APP_NOT_APPROVED");
    }
    let mc: Value = mc_resp.error_for_status().context("Minecraft services")?.json().await?;
    let mc_token = mc["access_token"].as_str().context("Minecraft token")?.to_string();
    let expires_in = mc["expires_in"].as_i64().unwrap_or(86400);

    let profile_resp = http
        .get("https://api.minecraftservices.com/minecraft/profile")
        .bearer_auth(&mc_token)
        .send()
        .await?;
    if profile_resp.status().as_u16() == 404 {
        bail!("NO_GAME");
    }
    let profile: Value = profile_resp.error_for_status()?.json().await?;
    let skin_url = profile["skins"]
        .as_array()
        .and_then(|s| s.iter().find(|k| k["state"] == "ACTIVE").or(s.first()))
        .and_then(|k| k["url"].as_str())
        .map(|u| u.replacen("http://", "https://", 1));

    Ok(Account {
        uuid: profile["id"].as_str().context("profile id")?.to_string(),
        name: profile["name"].as_str().context("profile name")?.to_string(),
        kind: "msa".into(),
        access_token: mc_token,
        refresh_token: refresh,
        expires_at: now_ms() + expires_in * 1000,
        xuid,
        skin_url,
        live,
        local_skin: None,
        local_slim: false,
        local_cape: None,
    })
}

const PROFILE_URL: &str = "https://api.minecraftservices.com/minecraft/profile";

fn https(u: &str) -> String {
    u.replacen("http://", "https://", 1)
}

pub struct CapeInfo {
    pub id: String,
    pub alias: String,
    pub url: String,
    pub active: bool,
}

pub struct Textures {
    /// active skin url and whether it is the slim model
    pub skin: Option<(String, bool)>,
    /// every cape the profile owns
    pub capes: Vec<CapeInfo>,
}

pub fn textures_of(p: &Value) -> Textures {
    let skin = p["skins"]
        .as_array()
        .and_then(|s| s.iter().find(|k| k["state"] == "ACTIVE"))
        .and_then(|k| {
            let url = https(k["url"].as_str()?);
            Some((url, k["variant"].as_str().is_some_and(|v| v.eq_ignore_ascii_case("slim"))))
        });
    let capes = p["capes"]
        .as_array()
        .map(|cs| {
            cs.iter()
                .filter_map(|c| {
                    Some(CapeInfo {
                        id: c["id"].as_str()?.to_string(),
                        alias: c["alias"].as_str().unwrap_or("").to_string(),
                        url: https(c["url"].as_str()?),
                        active: c["state"] == "ACTIVE",
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Textures { skin, capes }
}

/// The skin and capes of a Microsoft account, read from its profile.
pub async fn profile_textures(st: &AppState, uuid: &str) -> Result<Option<Textures>> {
    let acc = ready_account(st, uuid).await?;
    if acc.kind != "msa" {
        return Ok(None);
    }
    let resp = st.http.get(PROFILE_URL).bearer_auth(&acc.access_token).send().await?;
    Ok(Some(textures_of(&services_answer(resp).await?)))
}

/// The body of a Minecraft services answer, or an error code the interface knows.
async fn services_answer(resp: reqwest::Response) -> Result<Value> {
    match resp.status().as_u16() {
        200..=299 => Ok(resp.json().await.unwrap_or_default()),
        401 => bail!("RELOGIN"),
        429 => bail!("RATE_LIMIT"),
        400 => bail!("SKIN_INVALID"),
        code => bail!("Minecraft services: HTTP {code}"),
    }
}

/// Uploads a skin to the Microsoft account: the game shows it everywhere.
/// Returns the profile as the servers now have it.
pub async fn upload_skin(st: &AppState, uuid: &str, png: Vec<u8>, slim: bool) -> Result<Value> {
    let acc = ready_account(st, uuid).await?;
    let part = reqwest::multipart::Part::bytes(png).file_name("skin.png").mime_str("image/png")?;
    let form = reqwest::multipart::Form::new()
        .text("variant", if slim { "slim" } else { "classic" })
        .part("file", part);
    let resp = st.http.post(format!("{PROFILE_URL}/skins")).bearer_auth(&acc.access_token).multipart(form).send().await?;
    let p = services_answer(resp).await?;
    // keep the face in the account list in step with the new skin
    if let Some((url, _)) = textures_of(&p).skin {
        let _g = st.accounts_lock.lock().await;
        let mut store = load(st).await;
        if let Some(a) = store.accounts.iter_mut().find(|a| a.uuid == uuid) {
            a.skin_url = Some(url);
        }
        save(st, &store).await?;
    }
    Ok(p)
}

/// Shows one of the account's own capes in game, or none. Returns the
/// profile as the servers now have it.
pub async fn set_cape(st: &AppState, uuid: &str, cape_id: Option<&str>) -> Result<Value> {
    let acc = ready_account(st, uuid).await?;
    let url = format!("{PROFILE_URL}/capes/active");
    let req = match cape_id {
        Some(id) => st.http.put(url).json(&json!({ "capeId": id })),
        None => st.http.delete(url),
    };
    services_answer(req.bearer_auth(&acc.access_token).send().await?).await
}

/// Stores an offline account's skin and cape files with the account.
pub async fn set_local_look(st: &AppState, uuid: &str, skin: Option<(String, bool)>, cape: Option<Option<String>>) -> Result<()> {
    let _g = st.accounts_lock.lock().await;
    let mut store = load(st).await;
    let a = store.accounts.iter_mut().find(|a| a.uuid == uuid).ok_or_else(|| anyhow!("NO_ACCOUNT"))?;
    if let Some((file, slim)) = skin {
        a.local_skin = Some(file);
        a.local_slim = slim;
    }
    if let Some(cape) = cape {
        a.local_cape = cape;
    }
    save(st, &store).await
}

pub async fn find(st: &AppState, uuid: &str) -> Result<Account> {
    load(st).await.accounts.into_iter().find(|a| a.uuid == uuid).ok_or_else(|| anyhow!("NO_ACCOUNT"))
}

/// Returns a usable account, refreshing a Microsoft session that is about to expire.
pub async fn ready_account(st: &AppState, uuid: &str) -> Result<Account> {
    let usable = |a: &Account| a.kind != "msa" || a.expires_at > now_ms() + 5 * 60 * 1000;
    let acc = find(st, uuid).await?;
    if usable(&acc) {
        return Ok(acc);
    }
    // One refresh at a time. Microsoft replaces the refresh token on each use,
    // so a second refresh with the old one would fail; a caller that waited
    // here finds the session already renewed.
    static REFRESH: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _r = REFRESH.lock().await;
    let acc = find(st, uuid).await?;
    if usable(&acc) {
        return Ok(acc);
    }
    let refresh = acc.refresh_token.clone().ok_or_else(|| anyhow!("RELOGIN"))?;
    let cid = st.settings.read().await.ms_client_id.clone();
    let req = if acc.live {
        st.http.post(LIVE_TOKEN_URL).form(&[
            ("client_id", LIVE_CLIENT_ID),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("redirect_uri", LIVE_REDIRECT),
            ("scope", LIVE_SCOPE),
        ])
    } else {
        st.http.post(TOKEN_URL).form(&[
            ("client_id", client_id(&cid)?),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh.as_str()),
            ("scope", SCOPE),
        ])
    };
    let resp: Value = req.send().await?.json().await?;
    let Some(ms_access) = resp["access_token"].as_str() else {
        bail!("RELOGIN");
    };
    let new_refresh = resp["refresh_token"].as_str().map(str::to_string).or(Some(refresh));
    let fresh = minecraft_login(st, ms_access, new_refresh, acc.live).await?;
    // swap the session in place: a refresh must not change the active account
    let _g = st.accounts_lock.lock().await;
    let mut store = load(st).await;
    // an account removed while its session was renewed stays removed
    let Some(a) = store.accounts.iter_mut().find(|a| a.uuid == fresh.uuid) else {
        bail!("NO_ACCOUNT");
    };
    *a = fresh.clone();
    save(st, &store).await?;
    Ok(fresh)
}

// ---- Microsoft sign in through the browser (authorization code + PKCE) ----
//
// The system browser opens Microsoft's own sign-in page. After the user signs
// in, Microsoft redirects to http://localhost:<port>, where a one-shot local
// listener picks up the code. The Azure app needs the redirect URI
// "http://localhost" on the "Mobile and desktop applications" platform.

const AUTHORIZE_URL: &str = "https://login.microsoftonline.com/consumers/oauth2/v2.0/authorize";
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);

fn b64url(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..=chunk.len() {
            out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
        }
    }
    out
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|kv| {
        let (k, v) = kv.split_once('=')?;
        (k == key).then(|| urlencoding::decode(&v.replace('+', " ")).map(|s| s.into_owned()).unwrap_or_default())
    })
}

fn result_page(lang: &str, ok: bool) -> String {
    let (title, body) = match (lang, ok) {
        ("tr", true) => ("Giriş alındı", "Bu sekmeyi kapatıp Tezgah'a dönebilirsin."),
        ("tr", false) => ("Giriş tamamlanmadı", "Tezgah'a dönüp tekrar deneyebilirsin."),
        (_, true) => ("Signed in", "You can close this tab and return to Tezgah."),
        (_, false) => ("Sign in did not finish", "Return to Tezgah and try again."),
    };
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Tezgah</title></head>\
         <body style=\"margin:0;height:100vh;display:flex;align-items:center;justify-content:center;\
         background:#141415;color:#ededed;font:15px system-ui,sans-serif\">\
         <div style=\"text-align:center\"><h1 style=\"font-weight:500;font-size:24px;margin:0 0 8px\">{title}</h1>\
         <p style=\"color:#a1a1a6;margin:0\">{body}</p></div></body></html>"
    )
}

/// Waits for Microsoft's redirect on either loopback address and answers the browser.
async fn wait_for_redirect(
    cancel: &std::sync::atomic::AtomicBool,
    lang: &str,
    listeners: &[tokio::net::TcpListener],
    state: &str,
    timeout: Duration,
) -> Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if cancel.load(Ordering::SeqCst) {
            bail!("CANCELLED");
        }
        if tokio::time::Instant::now() > deadline {
            bail!("EXPIRED");
        }
        let accept = async {
            match listeners {
                [a] => a.accept().await,
                [a, b, ..] => tokio::select! { r = a.accept() => r, r = b.accept() => r },
                [] => std::future::pending().await,
            }
        };
        let Ok(Ok((mut sock, _))) = tokio::time::timeout(Duration::from_millis(500), accept).await else { continue };

        let mut buf = vec![0u8; 8192];
        let mut len = 0;
        while len < buf.len() {
            let Ok(Ok(n)) = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf[len..])).await else { break };
            if n == 0 {
                break;
            }
            len += n;
            if buf[..len].windows(4).any(|w| w == b"\r\n\r\n") {
                break;
            }
        }
        let request = String::from_utf8_lossy(&buf[..len]).to_string();
        let target = request.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("/");
        let query = target.split_once('?').map(|x| x.1).unwrap_or("");
        let code = query_param(query, "code");
        let error = query_param(query, "error");
        if code.is_none() && error.is_none() {
            let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            continue;
        }
        let ok = code.is_some() && query_param(query, "state").as_deref() == Some(state);
        let page = result_page(lang, ok);
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            page.len()
        );
        let _ = sock.write_all(head.as_bytes()).await;
        let _ = sock.write_all(page.as_bytes()).await;
        let _ = sock.shutdown().await;

        if let Some(e) = error {
            if e == "access_denied" {
                bail!("CANCELLED");
            }
            bail!("{}", query_param(query, "error_description").unwrap_or(e));
        }
        if !ok {
            bail!("state mismatch in Microsoft redirect");
        }
        return Ok(code.unwrap());
    }
}

/// Signs in with Microsoft in the system browser and returns the Minecraft account.
pub async fn browser_login(st: &AppState) -> Result<Account> {
    use sha2::{Digest, Sha256};
    let cid = st.settings.read().await.ms_client_id.clone();
    let cid = client_id(&cid)?.to_string();
    st.login_cancel.store(false, Ordering::SeqCst);

    // one port for both loopback addresses, since "localhost" may resolve to either
    let v4 = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
    let port = v4.local_addr()?.port();
    let mut listeners = vec![v4];
    if let Ok(v6) = tokio::net::TcpListener::bind(("::1", port)).await {
        listeners.push(v6);
    }
    let redirect = format!("http://localhost:{port}");

    let verifier = format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple());
    let challenge = b64url(&Sha256::digest(verifier.as_bytes()));
    let state = uuid::Uuid::new_v4().simple().to_string();
    let url = format!(
        "{AUTHORIZE_URL}?client_id={}&response_type=code&redirect_uri={}&response_mode=query&scope={}\
         &code_challenge={challenge}&code_challenge_method=S256&state={state}&prompt=select_account",
        urlencoding::encode(&cid),
        urlencoding::encode(&redirect),
        urlencoding::encode(SCOPE),
    );
    tauri_plugin_opener::open_url(url, None::<&str>).map_err(|e| anyhow!("could not open the browser: {e}"))?;

    let lang = st.settings.read().await.language.clone();
    let code = wait_for_redirect(&st.login_cancel, &lang, &listeners, &state, LOGIN_TIMEOUT).await?;
    drop(listeners);

    let resp: Value = st
        .http
        .post(TOKEN_URL)
        .form(&[
            ("client_id", cid.as_str()),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("code_verifier", verifier.as_str()),
            ("scope", SCOPE),
        ])
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = resp["error"].as_str() {
        bail!("{}", resp["error_description"].as_str().unwrap_or(e));
    }
    let ms_access = resp["access_token"].as_str().context("no access_token")?;
    let refresh = resp["refresh_token"].as_str().map(str::to_string);
    minecraft_login(st, ms_access, refresh, false).await
}

// ---- Microsoft sign in without an own Azure app ----
//
// Microsoft's own sign-in page (login.live.com) opens in a Tezgah window, under
// the public client ID the official Minecraft Launcher uses. Microsoft ends the
// sign in on oauth20_desktop.srf, which the window catches before it loads.

const LIVE_CLIENT_ID: &str = "00000000402b5328";
const LIVE_SCOPE: &str = "service::user.auth.xboxlive.com::MBI_SSL";
const LIVE_AUTHORIZE_URL: &str = "https://login.live.com/oauth20_authorize.srf";
const LIVE_TOKEN_URL: &str = "https://login.live.com/oauth20_token.srf";
const LIVE_REDIRECT: &str = "https://login.live.com/oauth20_desktop.srf";
const LIVE_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const LOGIN_WINDOW: &str = "ms-login";

/// The outcome Microsoft put on the redirect, or None when the URL is not the redirect.
fn live_redirect_result(url: &str) -> Option<std::result::Result<String, String>> {
    let rest = url.strip_prefix(LIVE_REDIRECT)?;
    let query = rest.strip_prefix('?').unwrap_or("");
    Some(match (query_param(query, "code"), query_param(query, "error")) {
        (Some(code), _) if !code.is_empty() => Ok(code),
        (_, Some(e)) => Err(e),
        _ => Err("no code in Microsoft redirect".into()),
    })
}

pub async fn live_login(app: &tauri::AppHandle, st: &AppState) -> Result<Account> {
    use tauri::{Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};
    st.login_cancel.store(false, Ordering::SeqCst);
    if let Some(old) = app.get_webview_window(LOGIN_WINDOW) {
        let _ = old.destroy();
    }

    let url = format!(
        "{LIVE_AUTHORIZE_URL}?client_id={LIVE_CLIENT_ID}&response_type=code&scope={}&redirect_uri={}&prompt=select_account",
        urlencoding::encode(LIVE_SCOPE),
        urlencoding::encode(LIVE_REDIRECT),
    );
    let title = if st.settings.read().await.language == "tr" { "Microsoft ile giriş" } else { "Sign in with Microsoft" };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<std::result::Result<String, String>>();
    let nav_tx = tx.clone();
    let mut builder = WebviewWindowBuilder::new(app, LOGIN_WINDOW, WebviewUrl::External(url.parse()?))
        .title(title)
        .inner_size(500.0, 640.0)
        .min_inner_size(400.0, 520.0)
        .center()
        .on_navigation(move |u| match live_redirect_result(u.as_str()) {
            Some(result) => {
                let _ = nav_tx.send(result);
                false
            }
            None => true,
        });
    if let Some(main) = app.get_webview_window("main") {
        builder = builder.parent(&main)?;
    }
    let window = builder.build()?;
    window.on_window_event(move |e| {
        if let WindowEvent::Destroyed = e {
            let _ = tx.send(Err("access_denied".into()));
        }
    });

    let deadline = tokio::time::Instant::now() + LIVE_TIMEOUT;
    let outcome = loop {
        if st.login_cancel.load(Ordering::SeqCst) {
            break Err("access_denied".to_string());
        }
        if tokio::time::Instant::now() > deadline {
            break Err("EXPIRED".to_string());
        }
        match tokio::time::timeout(Duration::from_millis(300), rx.recv()).await {
            Ok(Some(r)) => break r,
            Ok(None) => break Err("access_denied".to_string()),
            Err(_) => continue,
        }
    };
    let _ = window.destroy();
    let code = match outcome {
        Ok(code) => code,
        Err(e) if e == "access_denied" => bail!("CANCELLED"),
        Err(e) if e == "EXPIRED" => bail!("EXPIRED"),
        Err(e) => bail!("{e}"),
    };

    let resp: Value = st
        .http
        .post(LIVE_TOKEN_URL)
        .form(&[
            ("client_id", LIVE_CLIENT_ID),
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", LIVE_REDIRECT),
            ("scope", LIVE_SCOPE),
        ])
        .send()
        .await?
        .json()
        .await?;
    if let Some(e) = resp["error"].as_str() {
        bail!("{}", resp["error_description"].as_str().unwrap_or(e));
    }
    let ms_access = resp["access_token"].as_str().context("no access_token")?;
    let refresh = resp["refresh_token"].as_str().map(str::to_string);
    minecraft_login(st, ms_access, refresh, true).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_matches_rfc7636_example() {
        use sha2::{Digest, Sha256};
        // RFC 7636 appendix B
        let challenge = b64url(&Sha256::digest(b"dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"));
        assert_eq!(challenge, "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM");
        assert_eq!(b64url(b"f"), "Zg");
        assert_eq!(b64url(b"fo"), "Zm8");
    }

    async fn send(port: u16, path: &str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut c = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        c.write_all(format!("GET {path} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).await.unwrap();
        let mut out = String::new();
        c.read_to_string(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn loopback_redirect_returns_code() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let browser = tokio::spawn(async move {
            let favicon = send(port, "/favicon.ico").await;
            let page = send(port, "/?code=M.C5_abc%2Fdef&state=s1").await;
            (favicon, page)
        });
        let code = wait_for_redirect(&cancel, "tr", &[l], "s1", Duration::from_secs(10)).await.unwrap();
        assert_eq!(code, "M.C5_abc/def");
        let (favicon, page) = browser.await.unwrap();
        assert!(favicon.starts_with("HTTP/1.1 404"));
        assert!(page.starts_with("HTTP/1.1 200") && page.contains("Giriş alındı"));
    }

    #[tokio::test]
    async fn loopback_redirect_reports_denied_and_bad_state() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        tokio::spawn(async move { send(port, "/?error=access_denied&state=s1").await });
        let e = wait_for_redirect(&cancel, "en", &[l], "s1", Duration::from_secs(10)).await.unwrap_err();
        assert_eq!(e.to_string(), "CANCELLED");

        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        let page = tokio::spawn(async move { send(port, "/?code=x&state=forged").await });
        assert!(wait_for_redirect(&cancel, "en", &[l], "s1", Duration::from_secs(10)).await.is_err());
        assert!(page.await.unwrap().contains("did not finish"));
    }

    #[test]
    fn catches_live_redirect() {
        assert_eq!(live_redirect_result("https://login.live.com/oauth20_authorize.srf?x=1"), None);
        assert_eq!(live_redirect_result("https://login.live.com/ppsecure/post.srf"), None);
        assert_eq!(
            live_redirect_result("https://login.live.com/oauth20_desktop.srf?code=M.C5_x%2Fy&lc=1033"),
            Some(Ok("M.C5_x/y".into()))
        );
        assert_eq!(
            live_redirect_result("https://login.live.com/oauth20_desktop.srf?error=access_denied&error_description=x"),
            Some(Err("access_denied".into()))
        );
    }

    #[test]
    fn reads_query_params() {
        let q = "code=M.C5_a%2Fb&state=xyz&error_description=a+b";
        assert_eq!(query_param(q, "code").as_deref(), Some("M.C5_a/b"));
        assert_eq!(query_param(q, "state").as_deref(), Some("xyz"));
        assert_eq!(query_param(q, "error_description").as_deref(), Some("a b"));
        assert_eq!(query_param(q, "nope"), None);
    }
}

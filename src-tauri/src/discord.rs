//! "Playing Kerto Launcher" on the user's Discord profile while a game runs.
//! Discord is talked to over its local pipe on a thread of its own: it may
//! not be running, may start later, or may close, and none of that holds up
//! the game.

use discord_rich_presence::activity::{Activity, ActivityType, Assets, Timestamps};
use discord_rich_presence::{DiscordIpc, DiscordIpcClient};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// The application in Discord's developer portal; its name is what profiles show.
/// Empty: no presence at all.
const APP_ID: &str = "1580561239191326742";
const LOGO: &str = "https://raw.githubusercontent.com/XEVENT31/Launcher/master/src-tauri/icons/128x128.png";

/// A game being played, as the profile shows it.
#[derive(Clone)]
pub struct Playing {
    pub instance: String,
    /// the instance's name
    pub name: String,
    /// "1.21.4 · Fabric"
    pub version: String,
    /// seconds since 1970, for the "elapsed" counter
    pub since: i64,
}

enum Msg {
    Start(Playing),
    Stop(String),
    Off,
}

static TX: LazyLock<Mutex<Option<Sender<Msg>>>> = LazyLock::new(|| Mutex::new(None));

fn send(m: Msg) {
    if APP_ID.is_empty() {
        return;
    }
    let mut tx = TX.lock().unwrap();
    if tx.is_none() {
        let (t, r) = channel();
        std::thread::Builder::new().name("discord".into()).spawn(move || run(r)).ok();
        *tx = Some(t);
    }
    if let Some(t) = tx.as_ref() {
        let _ = t.send(m);
    }
}

/// A game started: it is what the profile shows.
pub fn start(p: Playing) {
    send(Msg::Start(p));
}

/// A game ended: the profile shows another one still running, or nothing.
pub fn stop(instance: &str) {
    send(Msg::Stop(instance.to_string()));
}

/// The user turned it off: nothing is shown until the next game.
pub fn off() {
    send(Msg::Off);
}

fn run(rx: Receiver<Msg>) {
    let mut games: Vec<Playing> = Vec::new();
    let mut client: Option<DiscordIpcClient> = None;
    // what Discord was last told, to say it again after it comes back
    let mut dirty = false;
    loop {
        // with a game on and Discord not reached yet, try again now and then
        let wait = if dirty { Duration::from_secs(15) } else { Duration::from_secs(3600) };
        match rx.recv_timeout(wait) {
            Ok(Msg::Start(p)) => {
                games.retain(|g| g.instance != p.instance);
                games.push(p);
            }
            Ok(Msg::Stop(id)) => games.retain(|g| g.instance != id),
            Ok(Msg::Off) => games.clear(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        dirty = !show(&mut client, games.last());
    }
}

/// Tells Discord; false when it could not be reached.
fn show(client: &mut Option<DiscordIpcClient>, game: Option<&Playing>) -> bool {
    let Some(game) = game else {
        // nothing left to show: let go of Discord entirely
        if let Some(mut c) = client.take() {
            let _ = c.clear_activity();
            let _ = c.close();
        }
        return true;
    };
    if client.is_none() {
        let mut c = DiscordIpcClient::new(APP_ID);
        if c.connect().is_err() {
            return false;
        }
        *client = Some(c);
    }
    let activity = Activity::new()
        .name("Kerto Launcher")
        .activity_type(ActivityType::Playing)
        .details(game.name.as_str())
        .state(game.version.as_str())
        .timestamps(Timestamps::new().start(game.since))
        .assets(Assets::new().large_image(LOGO).large_text("Kerto Launcher"));
    let c = client.as_mut().unwrap();
    if c.set_activity(activity).is_ok() {
        return true;
    }
    // Discord closed or restarted: start over next time
    let _ = c.close();
    *client = None;
    false
}

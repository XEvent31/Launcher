//! The game's log on a second screen: while a game runs, its log fills the
//! screen the game is not on, if there is one.

use tauri::{AppHandle, Manager, Monitor, WebviewUrl, WebviewWindowBuilder};

fn label(instance_id: &str) -> String {
    // window labels allow letters, digits and - / : _
    let safe: String = instance_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("log-{safe}")
}

/// A screen other than the primary one, where the game opens.
fn second_screen(app: &AppHandle) -> Option<Monitor> {
    let primary = app.primary_monitor().ok().flatten()?;
    app.available_monitors()
        .ok()?
        .into_iter()
        .find(|m| m.position() != primary.position() || m.size() != primary.size())
}

/// Opens the instance's log window on the second screen, or does nothing when
/// there is only one. A window left open from the last run is reused.
pub fn open(app: &AppHandle, instance_id: &str, title: &str) {
    let Some(screen) = second_screen(app) else { return };
    let scale = screen.scale_factor();
    let (pos, size) = (screen.position().to_logical::<f64>(scale), screen.size().to_logical::<f64>(scale));
    let label = label(instance_id);

    if let Some(win) = app.get_webview_window(&label) {
        let _ = win.unmaximize();
        let _ = win.set_position(tauri::LogicalPosition::new(pos.x + 40.0, pos.y + 40.0));
        let _ = win.maximize();
        let _ = win.show();
        return;
    }
    let url = WebviewUrl::App(format!("index.html?log={}", urlencoding::encode(instance_id)).into());
    let built = WebviewWindowBuilder::new(app, &label, url)
        .title(format!("{title} · log"))
        .background_color(tauri::window::Color(20, 20, 21, 255))
        // placed inside the second screen first, so maximizing fills that screen
        .position(pos.x + 40.0, pos.y + 40.0)
        .inner_size((size.width - 80.0).max(640.0), (size.height - 80.0).max(400.0))
        .visible(false)
        // the game keeps the focus
        .focused(false)
        .build();
    if let Ok(win) = built {
        let _ = win.maximize();
        let _ = win.show();
    }
}

/// Closes the instance's log window, if one is open.
pub fn close(app: &AppHandle, instance_id: &str) {
    if let Some(win) = app.get_webview_window(&label(instance_id)) {
        let _ = win.close();
    }
}

//! ToffeeTwirl, native: the IDE's workbench in Rust on GPUI, one process, no Electron.
//!
//!   twirl-native [FOLDER] [FILE...]
//!
//! Follows VSRustium (VS Code rebuilt in Rust on GPUI): the UI is a native Rust process drawing
//! with GPUI Fast's retained mode, and JavaScript that already works (Grace Agents here, VS Code
//! extensions later) runs unchanged in its own Bun process, started only when needed.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod explorer;
mod grace;
mod memory;
mod search;
mod theme;
mod workbench;

use std::path::PathBuf;

use gpui::*;

actions!(
    twirl,
    [Save, CloseTab, NextTab, PrevTab, ShowExplorer, FindInFiles, ShowGrace, ToggleSidebar, ToggleTheme, OpenFolder, Quit]
);

fn parse_args() -> (Option<PathBuf>, Vec<PathBuf>) {
    let mut folder = None;
    let mut files = Vec::new();
    for arg in std::env::args_os().skip(1) {
        let path = PathBuf::from(&arg);
        if arg.to_string_lossy().starts_with("--") {
            continue;
        }
        if path.is_dir() && folder.is_none() {
            folder = Some(std::fs::canonicalize(&path).unwrap_or(path));
        } else if path.is_file() {
            files.push(path);
        }
    }
    if folder.is_none() {
        // A file alone opens with its folder, as `twirl file` does.
        folder = files.first().and_then(|f| std::fs::canonicalize(f).ok()).and_then(|f| f.parent().map(PathBuf::from));
    }
    (folder, files)
}

fn main() {
    // TWIRL_LOG=info (or debug) prints GPUI's and our logs to stderr, for diagnosing startup.
    if std::env::var_os("TWIRL_LOG").is_some() {
        env_logger::Builder::from_env("TWIRL_LOG").init();
    }
    let (folder, files) = parse_args();
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        theme::init(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-s", Save, None),
            KeyBinding::new("ctrl-w", CloseTab, None),
            KeyBinding::new("ctrl-tab", NextTab, None),
            KeyBinding::new("ctrl-pagedown", NextTab, None),
            KeyBinding::new("ctrl-shift-tab", PrevTab, None),
            KeyBinding::new("ctrl-pageup", PrevTab, None),
            KeyBinding::new("ctrl-shift-e", ShowExplorer, None),
            KeyBinding::new("ctrl-shift-f", FindInFiles, None),
            KeyBinding::new("ctrl-alt-g", ShowGrace, None),
            KeyBinding::new("ctrl-b", ToggleSidebar, None),
            KeyBinding::new("ctrl-alt-t", ToggleTheme, None),
            KeyBinding::new("ctrl-o", OpenFolder, None),
            KeyBinding::new("ctrl-q", Quit, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1280.), px(800.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            app_id: Some("toffeetwirl-native".into()),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| workbench::Workbench::new(folder.clone(), files.clone(), window, cx))
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

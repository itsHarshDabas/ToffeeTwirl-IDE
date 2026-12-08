//! Grace Dark and Grace Light: the IDE's own themes (made from the `grace` extension's VS Code
//! themes by tools/gen_theme.py), following the system's dark or light style at start.

use gpui::{App, Window, WindowAppearance};
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};

const GRACE_THEMES: &str = include_str!("../assets/grace-themes.json");

pub fn init(cx: &mut App) {
    if let Err(e) = ThemeRegistry::global_mut(cx).load_themes_from_str(GRACE_THEMES) {
        eprintln!("twirl-native: Grace themes didn't load: {e}");
        return;
    }
    let themes = ThemeRegistry::global(cx).themes().clone();
    let mode = match std::env::var("TWIRL_THEME").as_deref() {
        Ok("light") => ThemeMode::Light,
        Ok("dark") => ThemeMode::Dark,
        _ => match cx.window_appearance() {
            WindowAppearance::Light | WindowAppearance::VibrantLight => ThemeMode::Light,
            _ => ThemeMode::Dark,
        },
    };
    if let (Some(dark), Some(light)) = (themes.get("Grace Dark").cloned(), themes.get("Grace Light").cloned()) {
        let theme = Theme::global_mut(cx);
        theme.dark_theme = dark;
        theme.light_theme = light;
    }
    Theme::change(mode, None, cx);
    Theme::update(cx, |theme| {
        theme.mono_font_family = "Fira Code".into();
    });
}

pub fn toggle(window: &mut Window, cx: &mut App) {
    let mode = if Theme::global(cx).is_dark() { ThemeMode::Light } else { ThemeMode::Dark };
    Theme::change(mode, Some(window), cx);
}

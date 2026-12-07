#![allow(dead_code)]

use eframe::egui;
use std::sync::Arc;

pub const CREATE_NO_WINDOW: u32 = 0x08000000;
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Language {
    Ukrainian,
    English,
    Russian,
}

impl Language {
    pub fn label(self) -> &'static str {
        match self {
            Language::Ukrainian => "🇺🇦 UA",
            Language::English => "🇬🇧 EN",
            Language::Russian => "🇷🇺 RU",
        }
    }
}

pub fn detect_system_language() -> Language {
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn GetUserDefaultLocaleName(lpLocaleName: *mut u16, cchLocaleName: i32) -> i32;
    }

    unsafe {
        let mut buf = [0u16; 32];
        let len = GetUserDefaultLocaleName(buf.as_mut_ptr(), 32);
        if len > 0 {
            let locale = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
            if locale.starts_with("uk") {
                return Language::Ukrainian;
            } else if locale.starts_with("ru") {
                return Language::Russian;
            } else if locale.starts_with("en") {
                return Language::English;
            }
        }

        let lang_id = GetUserDefaultUILanguage();
        let primary = lang_id & 0x03FF;
        if primary == 0x22 {
            return Language::Ukrainian;
        } else if primary == 0x19 {
            return Language::Russian;
        }
    }

    Language::English
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Zero-allocation case-insensitive ASCII comparison between a NUL-terminated UTF-16 buffer and an ASCII `&str`.
pub fn wide_eq_ignore_ascii_case(wide_buf: &[u16], ascii_target: &str) -> bool {
    let target = ascii_target.as_bytes();
    let len = wide_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(wide_buf.len());
    if len != target.len() {
        return false;
    }
    wide_buf[..len]
        .iter()
        .zip(target.iter())
        .all(|(&w, &b)| w <= 127 && (w as u8).eq_ignore_ascii_case(&b))
}

#[link(name = "shell32")]
extern "system" {
    fn IsUserAnAdmin() -> i32;
    fn ShellExecuteW(
        hwnd: isize,
        lpOperation: *const u16,
        lpFile: *const u16,
        lpParameters: *const u16,
        lpDirectory: *const u16,
        nShowCmd: i32,
    ) -> isize;
}

pub fn is_user_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

pub fn restart_as_admin_with_arg(arg: Option<&str>) -> bool {
    if let Ok(exe_path) = std::env::current_exe() {
        let op = to_wide_null("runas");
        let file = to_wide_null(&exe_path.to_string_lossy());
        let params = arg.map(to_wide_null);
        let dir = exe_path
            .parent()
            .map(|p| to_wide_null(&p.to_string_lossy()));

        let res = unsafe {
            ShellExecuteW(
                0,
                op.as_ptr(),
                file.as_ptr(),
                params.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
                dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
                1, // SW_SHOWNORMAL
            )
        };
        return res > 32;
    }
    false
}

/// Defense-in-depth runtime guard ensuring WPing / WPing_Setup always execute elevated.
pub fn ensure_admin_or_exit() {
    if !is_user_admin() {
        let _ = restart_as_admin_with_arg(None);
        std::process::exit(0);
    }
}

/// Loads Windows symbol fallback font and applies the dark UI palette once on startup.
pub fn configure_egui_context(ctx: &egui::Context, window_fill: [u8; 3], panel_fill: [u8; 3]) {
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        let mut fonts = egui::FontDefinitions::default();
        fonts.font_data.insert(
            "win_seguisym".to_owned(),
            egui::FontData::from_owned(bytes),
        );
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            fam.push("win_seguisym".to_owned());
        }
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
            fam.push("win_seguisym".to_owned());
        }
        ctx.set_fonts(fonts);
    }

    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.dark_mode = true;
    style.visuals.override_text_color = Some(egui::Color32::from_rgb(224, 232, 244));
    style.visuals.window_fill = egui::Color32::from_rgb(window_fill[0], window_fill[1], window_fill[2]);
    style.visuals.panel_fill = egui::Color32::from_rgb(panel_fill[0], panel_fill[1], panel_fill[2]);
    ctx.set_style(style);
}

pub fn load_window_icon() -> Option<Arc<egui::IconData>> {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/wping_icon.png"))
        .ok()
        .map(Arc::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wide_eq_ascii_matches_case_and_nul() {
        let buf: [u16; 12] = [
            b'W' as u16,
            b'P' as u16,
            b'i' as u16,
            b'n' as u16,
            b'g' as u16,
            b'.' as u16,
            b'e' as u16,
            b'x' as u16,
            b'e' as u16,
            0,
            b'X' as u16,
            0,
        ];
        assert!(wide_eq_ignore_ascii_case(&buf, "wping.exe"));
        assert!(wide_eq_ignore_ascii_case(&buf, "WPING.EXE"));
        assert!(!wide_eq_ignore_ascii_case(&buf, "wping.ex"));
        assert!(!wide_eq_ignore_ascii_case(&buf, "wping.exe2"));
        assert!(!wide_eq_ignore_ascii_case(&buf, "cs2.exe"));
    }

    #[test]
    fn wide_eq_ascii_rejects_non_ascii() {
        let buf = [0x041F_u16, 0x0440_u16, 0];
        assert!(!wide_eq_ignore_ascii_case(&buf, "ab"));
    }
}

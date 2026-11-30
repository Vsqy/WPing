#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x08000000;
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINSTALL_REG_SUBKEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\WPing";

static WPING_EXE_BYTES: &[u8] = include_bytes!("../target/release/wping.exe");
static README_BYTES: &[u8] = include_bytes!("../README.md");
static ADMIN_BAT_BYTES: &[u8] = include_bytes!("../Apply_Tweaks_Admin.bat");

#[derive(PartialEq, Clone, Copy, Debug)]
enum Language {
    Ukrainian,
    English,
    Russian,
}

impl Language {
    fn label(&self) -> &'static str {
        match self {
            Language::Ukrainian => "🇺🇦 UA",
            Language::English => "🇬🇧 EN",
            Language::Russian => "🇷🇺 RU",
        }
    }
}

fn detect_system_language() -> Language {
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

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn reg_read_hkcu_sz(subkey: &str, value_name: &str) -> Option<String> {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegOpenKeyExW(
            hKey: isize,
            lpSubKey: *const u16,
            ulOptions: u32,
            samDesired: u32,
            phkResult: *mut isize,
        ) -> i32;
        fn RegQueryValueExW(
            hKey: isize,
            lpValueName: *const u16,
            lpReserved: *mut u32,
            lpType: *mut u32,
            lpData: *mut u8,
            lpcbData: *mut u32,
        ) -> i32;
        fn RegCloseKey(hKey: isize) -> i32;
    }

    const HKEY_CURRENT_USER: isize = -2147483647i32 as isize;
    const KEY_READ: u32 = 0x20019;
    const REG_SZ: u32 = 1;

    let sub_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    let mut hkey: isize = 0;

    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ, &mut hkey) != 0 {
            return None;
        }
        let mut kind: u32 = 0;
        let mut bytes: u32 = 0;
        let rc_size = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            std::ptr::null_mut(),
            &mut bytes,
        );
        if rc_size != 0 || kind != REG_SZ || bytes < 2 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize + 1) / 2];
        let rc_val = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            buf.as_mut_ptr() as *mut u8,
            &mut bytes,
        );
        RegCloseKey(hkey);
        if rc_val != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() { None } else { Some(s) }
    }
}

fn write_uninstall_registry(install_dir: &Path, exe_path: &Path, uninstall_bat: &Path) {
    #[link(name = "advapi32")]
    extern "system" {
        fn RegCreateKeyExW(
            hKey: isize,
            lpSubKey: *const u16,
            Reserved: u32,
            lpClass: *mut u16,
            dwOptions: u32,
            samDesired: u32,
            lpSecurityAttributes: *const std::ffi::c_void,
            phkResult: *mut isize,
            lpdwDisposition: *mut u32,
        ) -> i32;
        fn RegSetValueExW(
            hKey: isize,
            lpValueName: *const u16,
            Reserved: u32,
            dwType: u32,
            lpData: *const u8,
            cbData: u32,
        ) -> i32;
        fn RegCloseKey(hKey: isize) -> i32;
    }

    const HKEY_CURRENT_USER: isize = -2147483647i32 as isize;
    const KEY_WRITE: u32 = 0x20006;
    const REG_SZ: u32 = 1;
    const REG_DWORD: u32 = 4;

    let sub_w = to_wide_null(UNINSTALL_REG_SUBKEY);
    let mut hkey: isize = 0;

    unsafe {
        if RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub_w.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        ) != 0
        {
            return;
        }

        let set_sz = |name: &str, val: &str| {
            let nw = to_wide_null(name);
            let vw = to_wide_null(val);
            let _ = RegSetValueExW(
                hkey,
                nw.as_ptr(),
                0,
                REG_SZ,
                vw.as_ptr() as *const u8,
                (vw.len() * 2) as u32,
            );
        };
        let set_dw = |name: &str, val: u32| {
            let nw = to_wide_null(name);
            let _ = RegSetValueExW(
                hkey,
                nw.as_ptr(),
                0,
                REG_DWORD,
                &val as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            );
        };

        set_sz("DisplayName", "WPing - Game Latency, Potato Mode & FPS Optimizer");
        set_sz("DisplayVersion", APP_VERSION);
        set_sz("Publisher", "Vsqy");
        set_sz("InstallLocation", &install_dir.to_string_lossy());
        set_sz("DisplayIcon", &exe_path.to_string_lossy());
        set_sz(
            "UninstallString",
            &format!("\"{}\"", uninstall_bat.to_string_lossy()),
        );
        set_dw("NoModify", 1);
        set_dw("NoRepair", 1);

        let _ = RegCloseKey(hkey);
    }
}

fn dirs_local_appdata() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|v| PathBuf::from(v).join("Programs"))
}

fn default_install_dir() -> PathBuf {
    dirs_local_appdata()
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"))
        .join("WPing")
}

/// Checks Desktop and Start Menu WPing.lnk shortcuts to find an existing custom installation directory.
fn find_existing_dir_via_shortcuts() -> Option<PathBuf> {
    let ps = "
        $sh = New-Object -ComObject WScript.Shell;
        $cands = @(
            \"$([Environment]::GetFolderPath('Desktop'))\\WPing.lnk\",
            \"$([Environment]::GetFolderPath('StartMenu'))\\Programs\\WPing\\WPing.lnk\"
        );
        foreach ($c in $cands) {
            if (Test-Path $c) {
                $t = $sh.CreateShortcut($c).TargetPath;
                if ($t -and (Test-Path $t)) {
                    Split-Path -Parent $t;
                    break
                }
            }
        }
    ";
    let out = Command::new("powershell")
        .args(&["-NoProfile", "-Command", ps])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let path_str = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if path_str.is_empty() {
        return None;
    }
    let dir = PathBuf::from(path_str);
    if has_installed_exe(&dir) {
        Some(dir)
    } else {
        None
    }
}

fn has_installed_exe(dir: &Path) -> bool {
    dir.join("WPing.exe").is_file()
}

/// Detects the best initial install path and previously installed version (if already installed).
fn detect_existing_installation() -> (PathBuf, bool, Option<String>) {
    let reg_dir = reg_read_hkcu_sz(UNINSTALL_REG_SUBKEY, "InstallLocation").map(PathBuf::from);
    let reg_ver = reg_read_hkcu_sz(UNINSTALL_REG_SUBKEY, "DisplayVersion");

    if let Some(ref d) = reg_dir {
        if has_installed_exe(d) {
            return (d.clone(), true, reg_ver);
        }
    }

    let def = default_install_dir();
    if has_installed_exe(&def) {
        return (def, true, reg_ver);
    }

    if let Some(sc_dir) = find_existing_dir_via_shortcuts() {
        return (sc_dir, true, None);
    }

    (def, false, None)
}

/// Gracefully closes any running WPing.exe processes so WPing.exe can be overwritten cleanly.
/// Returns Err if an elevated instance blocks termination.
fn stop_running_wping_processes() -> Result<bool, String> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
        fn TerminateProcess(hProcess: isize, uExitCode: u32) -> i32;
        fn WaitForSingleObject(hHandle: isize, dwMilliseconds: u32) -> u32;
        fn GetCurrentProcessId() -> u32;
    }

    const PROCESS_TERMINATE: u32 = 0x0001;
    const SYNCHRONIZE: u32 = 0x0010_0000;

    let mut stopped_any = false;
    unsafe {
        let self_pid = GetCurrentProcessId();
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE || snap == 0 {
            return Ok(false);
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snap, &mut entry) != 0 {
            loop {
                if entry.th32ProcessID != self_pid {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                    if exe_name.eq_ignore_ascii_case("WPing.exe") {
                        let h = OpenProcess(
                            PROCESS_TERMINATE | SYNCHRONIZE,
                            0,
                            entry.th32ProcessID,
                        );
                        if h == 0 {
                            CloseHandle(snap);
                            return Err("Access denied terminating running WPing.exe".into());
                        }
                        let term_ok = TerminateProcess(h, 0) != 0;
                        if term_ok {
                            let _ = WaitForSingleObject(h, 2500);
                            stopped_any = true;
                        }
                        CloseHandle(h);
                        if !term_ok {
                            CloseHandle(snap);
                            return Err("Failed to stop running WPing.exe".into());
                        }
                    }
                }
                if Process32NextW(snap, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }

    if stopped_any {
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Ok(stopped_any)
}

fn write_file_with_retry(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut last_err = None;
    for attempt in 0..4 {
        match fs::write(path, bytes) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
            }
        }
    }
    Err(last_err.unwrap())
}

fn restart_installer_as_admin() {
    #[link(name = "shell32")]
    extern "system" {
        fn ShellExecuteW(
            hwnd: isize,
            lpOperation: *const u16,
            lpFile: *const u16,
            lpParameters: *const u16,
            lpDirectory: *const u16,
            nShowCmd: i32,
        ) -> isize;
    }

    if let Ok(exe) = std::env::current_exe() {
        let op = to_wide_null("runas");
        let file = to_wide_null(&exe.to_string_lossy());
        let rc = unsafe {
            ShellExecuteW(
                0,
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                1,
            )
        };
        if rc > 32 {
            std::process::exit(0);
        }
    }
}

fn browse_folder_dialog(initial: &str) -> Option<PathBuf> {
    let safe_init = initial.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
         if (Test-Path '{}') {{ $d.SelectedPath = '{}' }}; \
         $d.ShowNewFolderButton = $true; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ $d.SelectedPath }}",
        safe_init, safe_init
    );
    let out = Command::new("powershell")
        .args(&["-NoProfile", "-STA", "-Command", &script])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if picked.is_empty() {
        None
    } else {
        Some(PathBuf::from(picked))
    }
}

struct SetupApp {
    language: Language,
    install_dir: String,
    last_checked_dir: String,
    is_update_mode: bool,
    previous_version: Option<String>,
    user_customized_tweaks: bool,
    create_desktop_shortcut: bool,
    create_start_menu_shortcut: bool,
    apply_network_tweaks: bool,
    adapt_to_pc: bool,
    launch_after_install: bool,
    status_message: String,
    detected_adapter: String,
    needs_admin_retry: bool,
    is_installed: bool,
    completed_as_update: bool,
    is_installing: bool,
}

impl Default for SetupApp {
    fn default() -> Self {
        let (detected_dir, existing_found, prev_ver) = detect_existing_installation();
        let dir_str = detected_dir.to_string_lossy().to_string();
        let lang = detect_system_language();

        let (initial_status, initial_adapter) = match (lang, existing_found) {
            (Language::Ukrainian, true) => (
                format!("Готово до оновлення встановленого WPing до v{}.", APP_VERSION),
                "Мережевий адаптер ПК".into(),
            ),
            (Language::English, true) => (
                format!("Ready to update installed WPing to v{}.", APP_VERSION),
                "PC Network Adapter".into(),
            ),
            (Language::Russian, true) => (
                format!("Готово к обновлению установленного WPing до v{}.", APP_VERSION),
                "Сетевой адаптер ПК".into(),
            ),
            (Language::Ukrainian, false) => (
                "Натисніть 'Встановити зараз' для початку.".into(),
                "Мережевий адаптер ПК".into(),
            ),
            (Language::English, false) => (
                "Click 'Install Now' to begin.".into(),
                "PC Network Adapter".into(),
            ),
            (Language::Russian, false) => (
                "Нажмите 'Установить сейчас' для начала.".into(),
                "Сетевой адаптер ПК".into(),
            ),
        };

        Self {
            language: lang,
            install_dir: dir_str.clone(),
            last_checked_dir: dir_str,
            is_update_mode: existing_found,
            previous_version: prev_ver,
            user_customized_tweaks: false,
            create_desktop_shortcut: true,
            create_start_menu_shortcut: true,
            // Preserve user's existing tweaks by default when updating; apply cleanly on fresh install.
            apply_network_tweaks: !existing_found,
            adapt_to_pc: !existing_found,
            launch_after_install: true,
            status_message: initial_status,
            detected_adapter: initial_adapter,
            needs_admin_retry: false,
            is_installed: false,
            completed_as_update: false,
            is_installing: false,
        }
    }
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let mut style = (*ctx.style()).clone();
        style.visuals.dark_mode = true;
        style.visuals.override_text_color = Some(egui::Color32::from_rgb(220, 230, 242));
        style.visuals.window_fill = egui::Color32::from_rgb(15, 18, 24);
        style.visuals.panel_fill = egui::Color32::from_rgb(20, 24, 32);
        ctx.set_style(style);

        // Live-sync update vs fresh install mode whenever the target path changes.
        if self.install_dir != self.last_checked_dir {
            self.last_checked_dir = self.install_dir.clone();
            let now_exists = has_installed_exe(Path::new(&self.install_dir));
            self.is_update_mode = now_exists;
            if !self.user_customized_tweaks {
                self.adapt_to_pc = !now_exists;
                self.apply_network_tweaks = !now_exists;
            }
        }

        let lang = self.language;

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(10.0);

            // Title bar
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("⚡ WPING v{} SETUP", APP_VERSION))
                        .font(egui::FontId::proportional(21.0))
                        .color(egui::Color32::from_rgb(0, 230, 153))
                        .strong(),
                );

                let sub_title = match lang {
                    Language::Ukrainian => "Оновлення та встановлення WPing",
                    Language::English => "WPing Installer & Updater",
                    Language::Russian => "Обновление и установка WPing",
                };
                ui.label(
                    egui::RichText::new(sub_title)
                        .font(egui::FontId::proportional(12.0))
                        .color(egui::Color32::from_rgb(140, 160, 185)),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    egui::ComboBox::from_id_salt("setup_lang_combo")
                        .selected_text(self.language.label())
                        .width(75.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(
                                &mut self.language,
                                Language::Ukrainian,
                                Language::Ukrainian.label(),
                            );
                            ui.selectable_value(
                                &mut self.language,
                                Language::English,
                                Language::English.label(),
                            );
                            ui.selectable_value(
                                &mut self.language,
                                Language::Russian,
                                Language::Russian.label(),
                            );
                        });
                });
            });

            ui.label(
                egui::RichText::new("Fortnite Pro, Potato Mode, Ping & FPS Optimizer • Created by Vsqy")
                    .font(egui::FontId::proportional(11.0))
                    .color(egui::Color32::from_rgb(0, 200, 255)),
            );

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(10.0);

            if !self.is_installed {
                // Status banner: existing installation detected -> 1-click Update mode
                if self.is_update_mode {
                    ui.group(|ui| {
                        ui.set_width(ui.available_width());
                        let ver_hint = self
                            .previous_version
                            .as_deref()
                            .map(|v| format!("v{} -> v{}", v, APP_VERSION))
                            .unwrap_or_else(|| format!("-> v{}", APP_VERSION));
                        let upd_banner = match lang {
                            Language::Ukrainian => format!(
                                "🔄 Виявлено встановлений WPing! Швидке оновлення ({}) закриє стару копію, замінить файли та збереже твої твіки.",
                                ver_hint
                            ),
                            Language::English => format!(
                                "🔄 Existing WPing installation detected! Quick update ({}) closes the running app, replaces binaries, and keeps your tweaks.",
                                ver_hint
                            ),
                            Language::Russian => format!(
                                "🔄 Обнаружен установленный WPing! Быстрое обновление ({}) закроет старую копию, обновит файлы и сохранит ваши твики.",
                                ver_hint
                            ),
                        };
                        ui.label(
                            egui::RichText::new(upd_banner)
                                .font(egui::FontId::proportional(11.5))
                                .color(egui::Color32::from_rgb(0, 220, 255))
                                .strong(),
                        );
                    });
                    ui.add_space(8.0);
                }

                let dir_lbl = match lang {
                    Language::Ukrainian => if self.is_update_mode {
                        "Папка встановленого WPing (оновлення):"
                    } else {
                        "Папка для встановлення:"
                    },
                    Language::English => if self.is_update_mode {
                        "Installed WPing Folder (to update):"
                    } else {
                        "Installation Folder:"
                    },
                    Language::Russian => if self.is_update_mode {
                        "Папка установленного WPing (обновление):"
                    } else {
                        "Папка для установки:"
                    },
                };
                ui.label(egui::RichText::new(dir_lbl).strong());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let browse_txt = match lang {
                        Language::Ukrainian => "📂 Обрати...",
                        Language::English => "📂 Browse...",
                        Language::Russian => "📂 Обзор...",
                    };
                    let text_w = (ui.available_width() - 104.0).max(240.0);
                    ui.add_sized(
                        [text_w, 22.0],
                        egui::TextEdit::singleline(&mut self.install_dir),
                    );
                    if ui.button(browse_txt).clicked() {
                        if let Some(picked) = browse_folder_dialog(&self.install_dir) {
                            self.install_dir = picked.to_string_lossy().to_string();
                        }
                    }
                });

                ui.add_space(12.0);
                let opt_heading = match lang {
                    Language::Ukrainian => "Параметри адаптації та встановлення:",
                    Language::English => "Optimization & Setup Options:",
                    Language::Russian => "Параметры адаптации и установки:",
                };
                ui.label(egui::RichText::new(opt_heading).strong());
                ui.add_space(6.0);

                let (chk_adapt, chk_tweaks, chk_desk, chk_start, chk_launch) = match lang {
                    Language::Ukrainian => (
                        "Адаптувати мережеву карту під цей ПК (InterruptMod=Off, Metric=5)",
                        "Застосувати твіки Windows (Nagle, QoS, GameDVR FPS & Win11 0.5ms)",
                        "Оновити / створити ярлик на Робочому столі",
                        "Оновити / додати ярлик у меню 'Пуск'",
                        if self.is_update_mode {
                            format!("Запустити WPing v{} після оновлення", APP_VERSION)
                        } else {
                            format!("Запустити WPing v{} після встановлення", APP_VERSION)
                        },
                    ),
                    Language::English => (
                        "Tune PC network adapter hardware (InterruptMod=Off, Metric=5)",
                        "Apply Windows tweaks (Nagle, QoS, GameDVR FPS & Win11 0.5ms)",
                        "Update / create Desktop shortcut",
                        "Update / add Start Menu shortcut",
                        if self.is_update_mode {
                            format!("Launch WPing v{} after update", APP_VERSION)
                        } else {
                            format!("Launch WPing v{} after installation", APP_VERSION)
                        },
                    ),
                    Language::Russian => (
                        "Адаптировать сетевую карту под этот ПК (InterruptMod=Off, Metric=5)",
                        "Применить твики Windows (Nagle, QoS, GameDVR FPS и Win11 0.5ms)",
                        "Обновить / создать ярлык на Рабочем столе",
                        "Обновить / добавить ярлык в меню 'Пуск'",
                        if self.is_update_mode {
                            format!("Запустить WPing v{} после обновления", APP_VERSION)
                        } else {
                            format!("Запустить WPing v{} после установки", APP_VERSION)
                        },
                    ),
                };

                if ui.checkbox(&mut self.adapt_to_pc, chk_adapt).changed() {
                    self.user_customized_tweaks = true;
                }
                if ui.checkbox(&mut self.apply_network_tweaks, chk_tweaks).changed() {
                    self.user_customized_tweaks = true;
                }
                ui.checkbox(&mut self.create_desktop_shortcut, chk_desk);
                ui.checkbox(&mut self.create_start_menu_shortcut, chk_start);
                ui.checkbox(&mut self.launch_after_install, chk_launch);

                ui.add_space(16.0);

                let (btn_text, btn_fill) = if self.is_installing {
                    let t = match lang {
                        Language::Ukrainian => "⏳ Оновлення та адаптація...",
                        Language::English => "⏳ Updating & Optimizing...",
                        Language::Russian => "⏳ Обновление и адаптация...",
                    };
                    (t.to_string(), egui::Color32::from_rgb(0, 180, 130))
                } else if self.is_update_mode {
                    let t = match lang {
                        Language::Ukrainian => format!("🔄 ОНОВИТИ WPING ДО v{} ЗАРАЗ", APP_VERSION),
                        Language::English => format!("🔄 UPDATE WPING TO v{} NOW", APP_VERSION),
                        Language::Russian => format!("🔄 ОБНОВИТЬ WPING ДО v{} СЕЙЧАС", APP_VERSION),
                    };
                    (t, egui::Color32::from_rgb(0, 215, 255))
                } else {
                    let t = match lang {
                        Language::Ukrainian => "🚀 ВСТАНОВИТИ ЗАРАЗ",
                        Language::English => "🚀 INSTALL NOW",
                        Language::Russian => "🚀 УСТАНОВИТЬ СЕЙЧАС",
                    };
                    (t.to_string(), egui::Color32::from_rgb(0, 230, 153))
                };

                let install_btn = egui::Button::new(
                    egui::RichText::new(btn_text)
                        .font(egui::FontId::proportional(15.5))
                        .color(egui::Color32::BLACK)
                        .strong(),
                )
                .fill(btn_fill)
                .min_size(egui::vec2(ui.available_width(), 44.0));

                if ui.add_enabled(!self.is_installing, install_btn).clicked() {
                    self.perform_installation();
                }

                if self.needs_admin_retry {
                    ui.add_space(6.0);
                    let adm_txt = match lang {
                        Language::Ukrainian => "⚡ ПЕРЕЗАПУСТИТИ УСТАНОВНИК ЯК АДМІНІСТРАТОР",
                        Language::English => "⚡ RESTART INSTALLER AS ADMINISTRATOR",
                        Language::Russian => "⚡ ПЕРЕЗАПУСТИТЬ УСТАНОВЩИК ОТ АДМИНИСТРАТОРА",
                    };
                    if ui
                        .add(
                            egui::Button::new(
                                egui::RichText::new(adm_txt)
                                    .color(egui::Color32::BLACK)
                                    .strong(),
                            )
                            .fill(egui::Color32::from_rgb(255, 190, 40)),
                        )
                        .clicked()
                    {
                        restart_installer_as_admin();
                    }
                }

                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(&self.status_message)
                        .font(egui::FontId::proportional(11.5))
                        .color(if self.needs_admin_retry {
                            egui::Color32::from_rgb(255, 190, 40)
                        } else {
                            egui::Color32::from_rgb(160, 180, 200)
                        }),
                );
            } else {
                ui.vertical_centered(|ui| {
                    ui.add_space(20.0);
                    let done_title = match (lang, self.completed_as_update) {
                        (Language::Ukrainian, true) => "🎉 ОНОВЛЕННЯ ЗАВЕРШЕНО!",
                        (Language::English, true) => "🎉 UPDATE COMPLETE!",
                        (Language::Russian, true) => "🎉 ОБНОВЛЕНИЕ ЗАВЕРШЕНО!",
                        (Language::Ukrainian, false) => "🎉 ВСТАНОВЛЕННЯ ЗАВЕРШЕНО!",
                        (Language::English, false) => "🎉 INSTALLATION COMPLETE!",
                        (Language::Russian, false) => "🎉 УСТАНОВКА ЗАВЕРШЕНА!",
                    };
                    ui.label(
                        egui::RichText::new(done_title)
                            .font(egui::FontId::proportional(22.0))
                            .color(egui::Color32::from_rgb(0, 255, 128))
                            .strong(),
                    );
                    ui.add_space(8.0);

                    let installed_msg = match (lang, self.completed_as_update) {
                        (Language::Ukrainian, true) => format!(
                            "WPing успішно оновлено до v{} у папці:\n{}",
                            APP_VERSION, self.install_dir
                        ),
                        (Language::English, true) => format!(
                            "WPing successfully updated to v{} in:\n{}",
                            APP_VERSION, self.install_dir
                        ),
                        (Language::Russian, true) => format!(
                            "WPing успешно обновлён до v{} в папке:\n{}",
                            APP_VERSION, self.install_dir
                        ),
                        (Language::Ukrainian, false) => format!(
                            "WPing успішно адаптовано та встановлено в:\n{}",
                            self.install_dir
                        ),
                        (Language::English, false) => format!(
                            "WPing successfully optimized and installed to:\n{}",
                            self.install_dir
                        ),
                        (Language::Russian, false) => format!(
                            "WPing успешно адаптирован и установлен в:\n{}",
                            self.install_dir
                        ),
                    };
                    ui.label(
                        egui::RichText::new(installed_msg)
                            .font(egui::FontId::proportional(13.0))
                            .color(egui::Color32::from_rgb(200, 215, 235)),
                    );

                    ui.add_space(10.0);
                    let (det_lbl, relay_lbl) = match lang {
                        Language::Ukrainian => (
                            format!("✔ Виявлено адаптер: {}", self.detected_adapter),
                            "✔ Налаштовано фоновий замір релеїв кожні 10 секунд".to_string(),
                        ),
                        Language::English => (
                            format!("✔ Detected adapter: {}", self.detected_adapter),
                            "✔ 10-second background relay pinging active".to_string(),
                        ),
                        Language::Russian => (
                            format!("✔ Обнаружен адаптер: {}", self.detected_adapter),
                            "✔ Настроен фоновый замер релеев каждые 10 секунд".to_string(),
                        ),
                    };

                    ui.label(
                        egui::RichText::new(det_lbl)
                            .font(egui::FontId::proportional(12.0))
                            .color(egui::Color32::from_rgb(0, 230, 153)),
                    );
                    ui.label(
                        egui::RichText::new(relay_lbl)
                            .font(egui::FontId::proportional(12.0))
                            .color(egui::Color32::from_rgb(0, 210, 255)),
                    );

                    ui.add_space(24.0);
                    let finish_btn_text = match lang {
                        Language::Ukrainian => "ГОТОВО (ЗАКРИТИ)",
                        Language::English => "FINISH (CLOSE)",
                        Language::Russian => "ГОТОВО (ЗАКРЫТЬ)",
                    };
                    let close_btn = egui::Button::new(
                        egui::RichText::new(finish_btn_text)
                            .font(egui::FontId::proportional(15.0))
                            .color(egui::Color32::WHITE)
                            .strong(),
                    )
                    .fill(egui::Color32::from_rgb(30, 140, 90))
                    .min_size(egui::vec2(220.0, 42.0));

                    if ui.add(close_btn).clicked() {
                        std::process::exit(0);
                    }
                });
            }
        });
    }
}

impl SetupApp {
    fn perform_installation(&mut self) {
        self.is_installing = true;
        self.needs_admin_retry = false;
        let lang = self.language;
        let target_dir = PathBuf::from(&self.install_dir);
        let was_existing = has_installed_exe(&target_dir);

        // 1. Stop any running WPing.exe before replacing files on disk.
        if let Err(e) = stop_running_wping_processes() {
            self.needs_admin_retry = true;
            self.status_message = match lang {
                Language::Ukrainian => format!(
                    "⚠ Не вдалося закрити запущений WPing.exe ({}). Закрийте програму в треї або запустіть установник як Адміністратор.",
                    e
                ),
                Language::English => format!(
                    "⚠ Could not close running WPing.exe ({}). Exit it from the tray or restart installer as Administrator.",
                    e
                ),
                Language::Russian => format!(
                    "⚠ Не удалось закрыть запущенный WPing.exe ({}). Закройте его в трее или запустите установщик от Администратора.",
                    e
                ),
            };
            self.is_installing = false;
            return;
        }

        self.status_message = match lang {
            Language::Ukrainian => "Визначення апаратних налаштувань ПК...".into(),
            Language::English => "Detecting PC hardware settings...".into(),
            Language::Russian => "Определение аппаратных настроек ПК...".into(),
        };

        // 2. Detect active network adapter on this PC (prefer physical).
        let adapter_out = Command::new("powershell")
            .args(&[
                "-NoProfile",
                "-Command",
                "$a = Get-NetAdapter | Where-Object { $_.Status -eq 'Up' -and $_.Virtual -eq $false -and $_.InterfaceDescription -notmatch 'VPN|Virtual|Radmin|Hamachi|TAP' } | Select-Object -First 1; \
                 if (-not $a) { $a = Get-NetAdapter | Where-Object Status -eq 'Up' | Select-Object -First 1 }; \
                 if ($a) { $a.InterfaceDescription }",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();

        if let Ok(out) = adapter_out {
            let name = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !name.is_empty() {
                self.detected_adapter = name;
            }
        }

        // 3. Create target directory.
        if let Err(e) = fs::create_dir_all(&target_dir) {
            self.needs_admin_retry = e.kind() == std::io::ErrorKind::PermissionDenied;
            self.status_message = format!("Error creating folder: {}", e);
            self.is_installing = false;
            return;
        }

        // 4. Write WPing.exe safely with retry after process unlock.
        let exe_path = target_dir.join("WPing.exe");
        if let Err(e) = write_file_with_retry(&exe_path, WPING_EXE_BYTES) {
            self.needs_admin_retry = e.kind() == std::io::ErrorKind::PermissionDenied;
            self.status_message = match lang {
                Language::Ukrainian => format!(
                    "✖ Не вдалося оновити WPing.exe ({}). Закрийте програму або натисніть кнопку Адміністратора.",
                    e
                ),
                Language::English => format!(
                    "✖ Failed to overwrite WPing.exe ({}). Close WPing or use Administrator retry.",
                    e
                ),
                Language::Russian => format!(
                    "✖ Не удалось перезаписать WPing.exe ({}). Закройте программу или запустите от Администратора.",
                    e
                ),
            };
            self.is_installing = false;
            return;
        }

        // 5. Write README.md, Apply_Tweaks_Admin.bat & Uninstall.bat.
        let _ = fs::write(target_dir.join("README.md"), README_BYTES);
        let admin_bat = target_dir.join("Apply_Tweaks_Admin.bat");
        let _ = fs::write(&admin_bat, ADMIN_BAT_BYTES);

        let uninstall_bat = target_dir.join("Uninstall.bat");
        let uninstall_content = format!(
            "@echo off\r\n\
             echo Uninstalling WPing...\r\n\
             taskkill /F /IM WPing.exe >nul 2>&1\r\n\
             reg delete \"HKCU\\{}\" /f >nul 2>&1\r\n\
             powershell -Command \"Remove-Item -Path '$([Environment]::GetFolderPath('Desktop'))\\WPing.lnk' -Force -ErrorAction SilentlyContinue\"\r\n\
             powershell -Command \"Remove-Item -Path '$([Environment]::GetFolderPath('StartMenu'))\\Programs\\WPing' -Recurse -Force -ErrorAction SilentlyContinue\"\r\n\
             cd ..\r\n\
             rmdir /S /Q \"{}\"\r\n\
             echo WPing has been removed successfully.\r\n\
             pause\r\n",
            UNINSTALL_REG_SUBKEY,
            target_dir.to_string_lossy()
        );
        let _ = fs::write(&uninstall_bat, uninstall_content);

        // Save install location + version to HKCU Uninstall registry for seamless future updates.
        write_uninstall_registry(&target_dir, &exe_path, &uninstall_bat);

        // 6. Desktop shortcut.
        if self.create_desktop_shortcut {
            let safe_exe = exe_path.to_string_lossy().replace('\'', "''");
            let safe_dir = target_dir.to_string_lossy().replace('\'', "''");
            let script = format!(
                "$WshShell = New-Object -ComObject WScript.Shell; \
                 $Shortcut = $WshShell.CreateShortcut(\"$([Environment]::GetFolderPath('Desktop'))\\WPing.lnk\"); \
                 $Shortcut.TargetPath = '{}'; \
                 $Shortcut.WorkingDirectory = '{}'; \
                 $Shortcut.Description = 'WPing - Game Latency, Potato Mode & FPS Optimizer (Created by Vsqy)'; \
                 $Shortcut.Save()",
                safe_exe, safe_dir,
            );
            let _ = Command::new("powershell")
                .args(&["-NoProfile", "-Command", &script])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        // 7. Start Menu shortcut.
        if self.create_start_menu_shortcut {
            let safe_exe = exe_path.to_string_lossy().replace('\'', "''");
            let safe_dir = target_dir.to_string_lossy().replace('\'', "''");
            let script = format!(
                "$dir = \"$([Environment]::GetFolderPath('StartMenu'))\\Programs\\WPing\"; \
                 New-Item -ItemType Directory -Path $dir -Force | Out-Null; \
                 $WshShell = New-Object -ComObject WScript.Shell; \
                 $Shortcut = $WshShell.CreateShortcut(\"$dir\\WPing.lnk\"); \
                 $Shortcut.TargetPath = '{}'; \
                 $Shortcut.WorkingDirectory = '{}'; \
                 $Shortcut.Save()",
                safe_exe, safe_dir,
            );
            let _ = Command::new("powershell")
                .args(&["-NoProfile", "-Command", &script])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        // 8. Optional PC network adapter tuning.
        if self.adapt_to_pc {
            let adapt_script = "
                Get-NetAdapter | Where-Object { $_.Status -eq 'Up' -and $_.Virtual -eq $false } | ForEach-Object {
                    Enable-NetAdapterRss -Name $_.Name -ErrorAction SilentlyContinue;
                    Disable-NetAdapterPowerManagement -Name $_.Name -ErrorAction SilentlyContinue;
                    Set-NetIPInterface -InterfaceIndex $_.InterfaceIndex -InterfaceMetric 5 -ErrorAction SilentlyContinue;
                }
                Get-NetAdapter | Where-Object { $_.Virtual -eq $true -or $_.InterfaceDescription -match 'VPN|Virtual|Radmin|Hamachi|TAP|ZeroTier' -or $_.Name -match 'VPN|Radmin|Hamachi' } | ForEach-Object {
                    Set-NetIPInterface -InterfaceIndex $_.InterfaceIndex -InterfaceMetric 50 -ErrorAction SilentlyContinue;
                }
            ";
            let _ = Command::new("powershell")
                .args(&["-NoProfile", "-Command", adapt_script])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }

        // 9. Optional Windows registry/driver tweaks.
        if self.apply_network_tweaks {
            let safe_bat = admin_bat.to_string_lossy().replace('\'', "''");
            let _ = Command::new("powershell")
                .args(&[
                    "-NoProfile",
                    "-Command",
                    &format!("Start-Process -FilePath '{}' -Verb RunAs", safe_bat),
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .spawn();
        }

        // 10. Launch updated WPing.exe.
        if self.launch_after_install {
            let _ = Command::new(&exe_path)
                .current_dir(&target_dir)
                .spawn();
        }

        self.completed_as_update = was_existing;
        self.is_installed = true;
        self.is_installing = false;
        self.status_message = match (lang, was_existing) {
            (Language::Ukrainian, true) => format!("WPing успішно оновлено до v{}!", APP_VERSION),
            (Language::English, true) => format!("WPing updated to v{}!", APP_VERSION),
            (Language::Russian, true) => format!("WPing успешно обновлён до v{}!", APP_VERSION),
            (Language::Ukrainian, false) => "Встановлення та адаптацію завершено!".into(),
            (Language::English, false) => "Installation and optimization completed!".into(),
            (Language::Russian, false) => "Установка и адаптация завершены!".into(),
        };
    }
}

fn main() -> eframe::Result<()> {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([560.0, 505.0])
        .with_resizable(false)
        .with_title(format!("WPing v{} Setup & Updater", APP_VERSION));
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../assets/wping_icon.png")) {
        viewport = viewport.with_icon(std::sync::Arc::new(icon));
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "WPing Setup",
        native_options,
        Box::new(|cc| {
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
                cc.egui_ctx.set_fonts(fonts);
            }
            Ok(Box::new(SetupApp::default()))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_installed_exe_detects_missing_and_present() {
        let base = std::env::temp_dir().join("wping_setup_test_dir");
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        assert!(!has_installed_exe(&base));
        fs::write(base.join("WPing.exe"), b"test").unwrap();
        assert!(has_installed_exe(&base));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn stop_running_wping_does_not_fail_when_not_running() {
        // Ensures ToolHelp32 scan works safely cleanly without panic.
        let _ = stop_running_wping_processes();
    }
}

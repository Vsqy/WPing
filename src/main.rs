#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(
    clippy::needless_borrows_for_generic_args,
    clippy::collapsible_if,
    clippy::collapsible_else_if,
    clippy::field_reassign_with_default,
    clippy::manual_c_str_literals,
    clippy::manual_dangling_ptr,
    clippy::manual_div_ceil,
    clippy::manual_is_multiple_of,
    clippy::unnecessary_map_or,
    clippy::upper_case_acronyms,
    clippy::missing_transmute_annotations
)]

mod common;
mod net_tweaks;
mod sys_native;
mod ui_tabs;

use common::{
    configure_egui_context, detect_system_language, ensure_admin_or_exit, is_user_admin,
    load_window_icon, restart_as_admin_with_arg, to_wide_null, Language, APP_VERSION,
};
use eframe::egui;
use net_tweaks::{
    apply_max_ping_fix, audit_network_health, default_dns_presets, fallback_valve_regions,
    fetch_valve_regions_live, query_network_adapters, DnsPreset, NetworkAdapter,
    NetworkHealthReport, TweakOptions, ValveRegion,
};
use std::collections::VecDeque;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::{mpsc, Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};
use sys_native::{
    activate_power_plan, activate_ultimate_or_high_perf, apply_filterkeys,
    apply_game_cpu_affinity, balance_processes_for_gaming, clean_ram_and_standby,
    disable_05ms_timer, disable_filterkeys, discover_optimal_mtu, enable_05ms_timer,
    flush_dns_and_arp_cache, get_active_power_plan, inspect_fortnite_state,
    inspect_nvidia_potato_state, inspect_windows_visual_fx, is_mouse_accel_enabled,
    native_icmp_ping, query_active_power_plan_guid_reg, query_cpu_topology, query_filterkeys,
    query_memory_stats, query_timer_resolution, resolve_ipv4, restore_balanced_processes,
    restore_game_cpu_affinity, scan_for_games, set_wifi_scan_enabled, CpuTopology, DetectedGame,
    FortniteDiagnostics, GameDefinition, IcmpProber, MemoryStats, NvidiaPotatoStatus,
    WindowsVisualFxState,
};
use tray_item::{IconSource, TrayItem};

const APP_WINDOW_TITLE: &str = concat!(
    "WPing v",
    env!("CARGO_PKG_VERSION"),
    " - Fortnite, Potato Mode, Ping & FPS Optimizer"
);
static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);

#[derive(PartialEq, Clone, Copy)]
enum AppTab {
    Dashboard,
    InputFps,
    NetworkDns,
    LocalTweaks,
    Diagnostics,
}

#[derive(Clone)]
struct ServerNode {
    name: &'static str,
    loc_ua: &'static str,
    loc_en: &'static str,
    loc_ru: &'static str,
    host: &'static str,
    ping_ms: Option<f32>,
}

impl ServerNode {
    fn location(&self, lang: Language) -> &'static str {
        match lang {
            Language::Ukrainian => self.loc_ua,
            Language::English => self.loc_en,
            Language::Russian => self.loc_ru,
        }
    }
}

#[derive(Clone, Copy)]
struct PingTelemetrySample {
    rtt_ms: Option<f32>,
}

fn ping_with_prober(
    prober: Option<&IcmpProber>,
    target: &str,
    src_ip: Option<Ipv4Addr>,
    timeout_ms: u32,
) -> Option<f32> {
    if let (Some(p), Some(dst)) = (prober, resolve_ipv4(target)) {
        return p.ping_ipv4(dst, src_ip, 32, false, timeout_ms);
    }
    let src_str = src_ip.map(|ip| ip.to_string());
    native_icmp_ping(target, src_str.as_deref(), 32, false, timeout_ms)
}

pub(crate) struct AppState {
    language: Language,
    current_tab: AppTab,
    is_admin: bool,

    // Games database & detection
    supported_games: Vec<GameDefinition>,
    selected_game: usize,
    detected_game: Option<DetectedGame>,
    auto_boost_on_detect: bool,

    // Boost Master State
    is_boosted: bool,
    boost_start_time: Option<Instant>,
    auto_apply_timer_res: bool,
    auto_apply_filterkeys: bool,
    auto_apply_power_plan: bool,
    auto_clean_ram: bool,
    auto_throttle_bg_procs: bool,
    auto_wifi_antiscan: bool,
    wifi_scan_disabled_adapter: Option<String>,
    saved_power_plan_guid: Option<String>,
    cached_power_guid: Option<String>,
    active_power_plan_name: String,
    adjusted_bg_pids: Vec<(u32, u32)>,
    last_ram_clean: Option<Instant>,

    // Live Network Bottleneck Scanner
    health: NetworkHealthReport,
    health_busy: bool,
    health_rx: Option<mpsc::Receiver<NetworkHealthReport>>,

    // Tweaks Options & Logs
    tweak_opts: TweakOptions,
    tweak_status_log: Vec<String>,
    tweaks_busy: bool,
    tweaks_rx: Option<mpsc::Receiver<Vec<String>>>,

    // Network Adapters & DNS & MTU
    adapters: Vec<NetworkAdapter>,
    selected_adapter_idx: usize,
    shared_adapter_ip: Arc<RwLock<Option<String>>>,
    dns_presets: Vec<DnsPreset>,
    dns_bench_rx: Option<mpsc::Receiver<(usize, Option<f32>)>>,
    is_benching_dns: bool,
    mtu_result: Option<u16>,
    mtu_status_msg: String,
    is_probing_mtu: bool,
    mtu_rx: Option<mpsc::Receiver<(Option<u16>, String)>>,

    // Valve CS2 Server Picker & Region Lock
    valve_regions: Vec<ValveRegion>,
    valve_probe_rx: Option<mpsc::Receiver<Vec<ValveRegion>>>,
    is_probing_regions: bool,
    cs2_cfg_copied: bool,

    // Cloud Relays
    nodes: Vec<ServerNode>,
    selected_node: usize,
    auto_select_best_node: bool,
    last_node_update: Instant,
    node_ping_rx: Option<mpsc::Receiver<(usize, Option<f32>)>>,

    // Diagnostics
    diag_host: String,
    diag_results: Vec<String>,
    is_pinging: bool,
    diag_rx: Option<mpsc::Receiver<(String, bool)>>,

    // Real-time Telemetry Chart & Exact Stats
    ping_history: VecDeque<f32>,
    recent_outcomes: VecDeque<bool>,
    current_ping: f32,
    packet_loss: f32,
    jitter: f32,
    ping_rx: Option<mpsc::Receiver<PingTelemetrySample>>,
    boost_cancel: Option<Arc<AtomicBool>>,

    // Timer Resolution (0.500ms)
    timer_res_enabled: bool,
    timer_res_current_100ns: u32,
    timer_res_min_100ns: u32,
    timer_res_max_100ns: u32,

    // FilterKeys & Raw Mouse
    filterkeys_enabled: bool,
    filterkeys_delay_ms: u32,
    filterkeys_repeat_ms: u32,
    filterkeys_test_input: String,
    mouse_accel_enabled: bool,

    // Live Memory Stats
    mem_stats: MemoryStats,
    ram_clean_status: String,
    last_metrics_poll: Instant,

    // Fortnite Pro Telemetry & Config
    fn_diag: FortniteDiagnostics,
    fn_status_msg: String,

    // NVIDIA DRS Potato Mode (Native nvapi64.dll)
    nv_potato: NvidiaPotatoStatus,
    nv_potato_level: u8,
    nv_potato_msg: String,

    // Windows Visual FX & Transparency Offload (DWM / GPU)
    win_visual_fx: WindowsVisualFxState,
    win_fx_msg: String,

    // Per-Game CPU Affinity (Physical Cores / No SMT)
    cpu_topo: CpuTopology,
    game_affinity_mode: u8,
    auto_apply_game_affinity: bool,
    saved_game_affinity: Option<(u32, usize)>,
    game_affinity_msg: String,

    // Async Receivers
    detect_rx: Option<mpsc::Receiver<Option<DetectedGame>>>,
    adapters_rx: Option<mpsc::Receiver<Vec<NetworkAdapter>>>,

    // System Tray & Window Tracking
    _tray: Option<TrayItem>,
    tray_show_rx: Option<mpsc::Receiver<()>>,
    allow_exit: bool,
    is_hidden_to_tray: bool,
    hwnd_lookup_attempts: u8,
}

impl Default for AppState {
    fn default() -> Self {
        let lang = detect_system_language();
        let mut history = VecDeque::with_capacity(40);
        for _ in 0..40 {
            history.push_back(12.0);
        }

        let supported_games = vec![
            GameDefinition { name: "Fortnite", exe: "FortniteClient-Win64-Shipping.exe", server_idx: 0 },
            GameDefinition { name: "Counter-Strike 2", exe: "cs2.exe", server_idx: 6 },
            GameDefinition { name: "Valorant", exe: "VALORANT-Win64-Shipping.exe", server_idx: 1 },
            GameDefinition { name: "Dota 2", exe: "dota2.exe", server_idx: 6 },
            GameDefinition { name: "Apex Legends", exe: "r5apex.exe", server_idx: 1 },
            GameDefinition { name: "PUBG: BATTLEGROUNDS", exe: "TslGame.exe", server_idx: 1 },
            GameDefinition { name: "League of Legends", exe: "League of Legends.exe", server_idx: 1 },
            GameDefinition { name: "Overwatch 2", exe: "Overwatch.exe", server_idx: 1 },
            GameDefinition { name: "Deadlock", exe: "project8.exe", server_idx: 6 },
            GameDefinition { name: "Escape from Tarkov", exe: "EscapeFromTarkov.exe", server_idx: 6 },
            GameDefinition { name: "Rust", exe: "RustClient.exe", server_idx: 1 },
            GameDefinition { name: "Rainbow Six Siege", exe: "RainbowSix.exe", server_idx: 1 },
            GameDefinition { name: "Call of Duty: Warzone", exe: "cod.exe", server_idx: 1 },
            GameDefinition { name: "Grand Theft Auto V", exe: "GTA5.exe", server_idx: 1 },
            GameDefinition { name: "Rocket League", exe: "RocketLeague.exe", server_idx: 1 },
            GameDefinition { name: "Marvel Rivals", exe: "Marvel-Win64-Shipping.exe", server_idx: 1 },
            GameDefinition { name: "The Finals", exe: "Discovery.exe", server_idx: 1 },
            GameDefinition { name: "Minecraft", exe: "javaw.exe", server_idx: 7 },
            GameDefinition { name: "Roblox", exe: "RobloxPlayerBeta.exe", server_idx: 7 },
        ];

        let initial_logs = match lang {
            Language::Ukrainian => vec![format!(
                "WPing v{} готовий. Сканування мережі, Fortnite та NVIDIA DRS...",
                APP_VERSION
            )],
            Language::English => vec![format!(
                "WPing v{} ready. Scanning network stack, Fortnite & NVIDIA DRS...",
                APP_VERSION
            )],
            Language::Russian => vec![format!(
                "WPing v{} готов. Сканирование сети, Fortnite и NVIDIA DRS...",
                APP_VERSION
            )],
        };

        let cached_power_guid = query_active_power_plan_guid_reg();
        let active_plan_name = get_active_power_plan()
            .map(|p| p.name)
            .unwrap_or_else(|| "Windows Default".to_string());

        let detected_nv = inspect_nvidia_potato_state();
        let initial_potato_lvl = if detected_nv.lod_bias_dx >= 50 {
            2
        } else if detected_nv.lod_bias_dx >= 12 {
            1
        } else if detected_nv.lod_bias_dx >= 1 {
            0
        } else {
            1
        };

        Self {
            language: lang,
            current_tab: AppTab::Dashboard,
            is_admin: is_user_admin(),

            supported_games,
            selected_game: 0,
            detected_game: None,
            auto_boost_on_detect: true,

            is_boosted: false,
            boost_start_time: None,
            auto_apply_timer_res: true,
            auto_apply_filterkeys: true,
            auto_apply_power_plan: true,
            auto_clean_ram: true,
            auto_throttle_bg_procs: true,
            auto_wifi_antiscan: true,
            wifi_scan_disabled_adapter: None,
            saved_power_plan_guid: None,
            cached_power_guid,
            active_power_plan_name: active_plan_name,
            adjusted_bg_pids: Vec::new(),
            last_ram_clean: None,

            health: NetworkHealthReport::default(),
            health_busy: false,
            health_rx: None,

            tweak_opts: TweakOptions::default(),
            tweak_status_log: initial_logs,
            tweaks_busy: false,
            tweaks_rx: None,

            adapters: Vec::new(),
            selected_adapter_idx: 0,
            shared_adapter_ip: Arc::new(RwLock::new(None)),
            dns_presets: default_dns_presets(),
            dns_bench_rx: None,
            is_benching_dns: false,
            mtu_result: None,
            mtu_status_msg: String::new(),
            is_probing_mtu: false,
            mtu_rx: None,

            valve_regions: fallback_valve_regions(),
            valve_probe_rx: None,
            is_probing_regions: false,
            cs2_cfg_copied: false,

            nodes: vec![
                ServerNode {
                    name: "Fortnite Live EU Server",
                    loc_ua: "Fortnite DE (Франкфурт) 🎮",
                    loc_en: "Fortnite DE (Frankfurt) 🎮",
                    loc_ru: "Fortnite DE (Франкфурт) 🎮",
                    host: "18.157.3.179",
                    ping_ms: None,
                },
                ServerNode {
                    name: "Fortnite / AWS Central",
                    loc_ua: "AWS Франкфурт (DE) 🇩🇪",
                    loc_en: "AWS Frankfurt (DE) 🇩🇪",
                    loc_ru: "AWS Франкфурт (DE) 🇩🇪",
                    host: "dynamodb.eu-central-1.amazonaws.com",
                    ping_ms: None,
                },
                ServerNode {
                    name: "AWS Global Accelerator",
                    loc_ua: "AWS Edge (Найшвидший) ⚡",
                    loc_en: "AWS Edge (Nearest) ⚡",
                    loc_ru: "AWS Edge (Ближайший) ⚡",
                    host: "13.248.158.1",
                    ping_ms: None,
                },
                ServerNode {
                    name: "Fortnite / AWS North",
                    loc_ua: "AWS Стокгольм 🇸🇪",
                    loc_en: "AWS Stockholm 🇸🇪",
                    loc_ru: "AWS Стокгольм 🇸🇪",
                    host: "dynamodb.eu-north-1.amazonaws.com",
                    ping_ms: None,
                },
                ServerNode {
                    name: "Fortnite / AWS West",
                    loc_ua: "AWS Лондон (GB) 🇬🇧",
                    loc_en: "AWS London (GB) 🇬🇧",
                    loc_ru: "AWS Лондон (GB) 🇬🇧",
                    host: "dynamodb.eu-west-2.amazonaws.com",
                    ping_ms: None,
                },
                ServerNode {
                    name: "Fortnite / AWS France",
                    loc_ua: "AWS Париж (FR) 🇫🇷",
                    loc_en: "AWS Paris (FR) 🇫🇷",
                    loc_ru: "AWS Париж (FR) 🇫🇷",
                    host: "dynamodb.eu-west-3.amazonaws.com",
                    ping_ms: None,
                },
                ServerNode {
                    name: "Valve Game Relay",
                    loc_ua: "Варшава (EU East) 🇵🇱",
                    loc_en: "Warsaw (EU East) 🇵🇱",
                    loc_ru: "Варшава (EU East) 🇵🇱",
                    host: "155.133.230.1",
                    ping_ms: None,
                },
                ServerNode {
                    name: "Cloudflare Anycast",
                    loc_ua: "Cloudflare Edge ⚡",
                    loc_en: "Cloudflare Edge ⚡",
                    loc_ru: "Cloudflare Edge ⚡",
                    host: "1.1.1.1",
                    ping_ms: None,
                },
            ],
            selected_node: 0,
            auto_select_best_node: true,
            last_node_update: Instant::now(),
            node_ping_rx: None,

            diag_host: "18.157.3.179".into(),
            diag_results: vec![],
            is_pinging: false,
            diag_rx: None,

            ping_history: history,
            recent_outcomes: VecDeque::with_capacity(20),
            current_ping: 10.0,
            packet_loss: 0.0,
            jitter: 0.5,
            ping_rx: None,
            boost_cancel: None,

            timer_res_enabled: false,
            timer_res_current_100ns: 10000,
            timer_res_min_100ns: 156250,
            timer_res_max_100ns: 5000,

            filterkeys_enabled: false,
            filterkeys_delay_ms: 150,
            filterkeys_repeat_ms: 25,
            filterkeys_test_input: String::new(),
            mouse_accel_enabled: false,

            mem_stats: query_memory_stats(),
            ram_clean_status: String::new(),
            last_metrics_poll: Instant::now(),

            fn_diag: inspect_fortnite_state(),
            fn_status_msg: String::new(),

            nv_potato: detected_nv,
            nv_potato_level: initial_potato_lvl,
            nv_potato_msg: String::new(),

            win_visual_fx: inspect_windows_visual_fx(),
            win_fx_msg: String::new(),

            cpu_topo: query_cpu_topology(),
            game_affinity_mode: 1,
            auto_apply_game_affinity: false,
            saved_game_affinity: None,
            game_affinity_msg: String::new(),

            detect_rx: None,
            adapters_rx: None,

            _tray: None,
            tray_show_rx: None,
            allow_exit: false,
            is_hidden_to_tray: false,
            hwnd_lookup_attempts: 0,
        }
    }
}

impl Drop for AppState {
    fn drop(&mut self) {
        self.stop_boost_session();
    }
}

impl AppState {
    fn sync_system_metrics(&mut self) {
        let (min, max, cur) = query_timer_resolution();
        self.timer_res_min_100ns = min;
        self.timer_res_max_100ns = max;
        self.timer_res_current_100ns = cur;
        self.timer_res_enabled = cur <= 6000;

        let (fk_on, delay, repeat) = query_filterkeys();
        self.filterkeys_enabled = fk_on;
        if fk_on {
            self.filterkeys_delay_ms = delay;
            self.filterkeys_repeat_ms = repeat;
        }
        self.mouse_accel_enabled = is_mouse_accel_enabled();
        self.mem_stats = query_memory_stats();

        if let Some(guid) = query_active_power_plan_guid_reg() {
            if self.cached_power_guid.as_deref() != Some(guid.as_str()) {
                self.cached_power_guid = Some(guid);
                if let Some(p) = get_active_power_plan() {
                    self.active_power_plan_name = p.name;
                }
            }
        } else if self.cached_power_guid.is_none() {
            if let Some(p) = get_active_power_plan() {
                self.cached_power_guid = Some(p.guid);
                self.active_power_plan_name = p.name;
            }
        }
    }

    pub(crate) fn run_health_audit(&mut self) {
        if self.health_busy {
            return;
        }
        let adapter = self
            .adapters
            .get(self.selected_adapter_idx)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        if adapter.is_empty() {
            return;
        }
        self.health_busy = true;
        let (tx, rx) = mpsc::channel();
        self.health_rx = Some(rx);
        thread::spawn(move || {
            let rep = audit_network_health(&adapter);
            let _ = tx.send(rep);
        });
    }

    pub(crate) fn run_one_click_max_ping_fix(&mut self) {
        if self.tweaks_busy {
            return;
        }
        self.tweaks_busy = true;
        let adapter = self
            .adapters
            .get(self.selected_adapter_idx)
            .map(|a| a.name.clone())
            .unwrap_or_default();
        let game_exe = self.supported_games[self.selected_game].exe.to_string();
        let fix_dns = self.health.dns_servers.starts_with("192.168.")
            || self.health.dns_servers.starts_with("10.")
            || self.health.dns_servers.is_empty();
        let (tx, rx) = mpsc::channel();
        self.tweaks_rx = Some(rx);

        thread::spawn(move || {
            let res = apply_max_ping_fix(&adapter, &game_exe, fix_dns);
            let _ = tx.send(res);
        });
    }

    pub(crate) fn enable_timer_resolution(&mut self) {
        enable_05ms_timer();
        let (min, max, cur) = query_timer_resolution();
        self.timer_res_min_100ns = min;
        self.timer_res_max_100ns = max;
        self.timer_res_current_100ns = cur;
        self.timer_res_enabled = cur <= 6000;
    }

    pub(crate) fn disable_timer_resolution(&mut self) {
        disable_05ms_timer(self.timer_res_min_100ns);
        let (min, max, cur) = query_timer_resolution();
        self.timer_res_min_100ns = min;
        self.timer_res_max_100ns = max;
        self.timer_res_current_100ns = cur;
        self.timer_res_enabled = cur <= 6000;
    }

    pub(crate) fn apply_fk(&mut self) {
        if apply_filterkeys(self.filterkeys_delay_ms, self.filterkeys_repeat_ms) {
            self.filterkeys_enabled = true;
        }
    }

    pub(crate) fn disable_fk(&mut self) {
        if disable_filterkeys() {
            self.filterkeys_enabled = false;
        }
    }

    pub(crate) fn trigger_ram_clean(&mut self) {
        let active_pid = self.detected_game.as_ref().map(|g| g.pid);
        let (freed_mb, standby_ok) = clean_ram_and_standby(self.is_admin, active_pid);
        self.mem_stats = query_memory_stats();
        self.last_ram_clean = Some(Instant::now());
        self.ram_clean_status = match self.language {
            Language::Ukrainian => {
                if standby_ok {
                    format!("✔ Очищено Standby + кеш фонових програм: звільнено {} MB RAM", freed_mb)
                } else {
                    format!("✔ Очищено кеш фонових програм: +{} MB (Для Standby запустіть як Admin)", freed_mb)
                }
            }
            Language::English => {
                if standby_ok {
                    format!("✔ Purged Standby List & trimmed bloat apps: freed {} MB RAM", freed_mb)
                } else {
                    format!("✔ Trimmed background bloat: +{} MB (Run as Admin to purge Standby)", freed_mb)
                }
            }
            Language::Russian => {
                if standby_ok {
                    format!("✔ Очищен Standby + кэш фоновых программ: освобождено {} MB RAM", freed_mb)
                } else {
                    format!("✔ Очищен кэш фоновых программ: +{} MB (Для Standby запустите от Admin)", freed_mb)
                }
            }
        };
    }

    pub(crate) fn start_boost_session(&mut self) {
        if self.is_boosted {
            return;
        }
        self.is_boosted = true;
        self.boost_start_time = Some(Instant::now());
        self.recent_outcomes.clear();
        self.packet_loss = 0.0;
        flush_dns_and_arp_cache();
        self.start_real_ping_thread();

        if self.auto_apply_timer_res {
            self.enable_timer_resolution();
        }
        if self.auto_apply_filterkeys {
            self.apply_fk();
        }
        if self.auto_apply_power_plan {
            if let Some(prev) = get_active_power_plan() {
                let low = prev.name.to_lowercase();
                if !low.contains("ultimate") && !low.contains("максимальн") {
                    self.saved_power_plan_guid = Some(prev.guid);
                }
            }
            let (ok, name) = activate_ultimate_or_high_perf();
            if ok {
                self.active_power_plan_name = name;
                self.cached_power_guid = query_active_power_plan_guid_reg();
            }
        }
        if self.auto_clean_ram {
            self.trigger_ram_clean();
        }
        if self.auto_throttle_bg_procs {
            let active_pid = self.detected_game.as_ref().map(|g| g.pid);
            self.adjusted_bg_pids = balance_processes_for_gaming(active_pid);
        }
        if self.auto_apply_game_affinity && self.game_affinity_mode > 0 {
            self.apply_selected_game_affinity(self.game_affinity_mode);
        }
        if self.auto_wifi_antiscan {
            if let Some(a) = self.adapters.get(self.selected_adapter_idx) {
                let d_low = a.description.to_lowercase();
                if (d_low.contains("wi-fi") || d_low.contains("wireless") || d_low.contains("802.11"))
                    && set_wifi_scan_enabled(&a.name, false)
                {
                    self.wifi_scan_disabled_adapter = Some(a.name.clone());
                }
            }
        }
    }

    pub(crate) fn apply_selected_game_affinity(&mut self, mode: u8) {
        let lang = self.language;
        let target_exe = self
            .detected_game
            .as_ref()
            .map(|g| g.exe.clone())
            .unwrap_or_else(|| self.supported_games[self.selected_game].exe.to_string());

        match apply_game_cpu_affinity(&target_exe, mode) {
            Ok((pid, applied_mask, old_mask)) => {
                if mode > 0 && self.saved_game_affinity.is_none() {
                    self.saved_game_affinity = Some((pid, old_mask));
                } else if mode == 0 {
                    self.saved_game_affinity = None;
                }
                let cores = applied_mask.count_ones();
                self.game_affinity_msg = match lang {
                    Language::Ukrainian => format!(
                        "✔ {} (PID {}): прив'язано до {} потоків (0x{:X})",
                        target_exe, pid, cores, applied_mask
                    ),
                    Language::English => format!(
                        "✔ {} (PID {}): bound to {} threads (0x{:X})",
                        target_exe, pid, cores, applied_mask
                    ),
                    Language::Russian => format!(
                        "✔ {} (PID {}): привязано к {} потокам (0x{:X})",
                        target_exe, pid, cores, applied_mask
                    ),
                };
            }
            Err(e) if e.starts_with("NOT_RUNNING:") => {
                self.game_affinity_msg = match lang {
                    Language::Ukrainian => format!("⚠ Запустіть {} спочатку, щоб прив'язати ядра", target_exe),
                    Language::English => format!("⚠ Launch {} first to bind CPU cores", target_exe),
                    Language::Russian => format!("⚠ Запустите {} сначала, чтобы привязать ядра", target_exe),
                };
            }
            Err(e) if e == "ACCESS_DENIED" => {
                self.game_affinity_msg = match lang {
                    Language::Ukrainian => format!(
                        "⚠ Немає доступу до {}: античіт EAC/Vanguard блокує зміну ядер",
                        target_exe
                    ),
                    Language::English => format!(
                        "⚠ Access denied to {}: EAC/Vanguard kernel anti-cheat blocks affinity",
                        target_exe
                    ),
                    Language::Russian => format!(
                        "⚠ Нет доступа к {}: античит EAC/Vanguard блокирует смену ядер",
                        target_exe
                    ),
                };
            }
            Err(e) => {
                self.game_affinity_msg = format!("✖ {}", e);
            }
        }
    }

    pub(crate) fn stop_boost_session(&mut self) {
        if !self.is_boosted
            && self.adjusted_bg_pids.is_empty()
            && self.saved_game_affinity.is_none()
            && self.saved_power_plan_guid.is_none()
            && self.wifi_scan_disabled_adapter.is_none()
        {
            return;
        }
        self.is_boosted = false;
        self.boost_start_time = None;
        if let Some(c) = &self.boost_cancel {
            c.store(false, Ordering::Relaxed);
        }
        if self.auto_apply_timer_res {
            self.disable_timer_resolution();
        }
        if !self.adjusted_bg_pids.is_empty() {
            restore_balanced_processes(&self.adjusted_bg_pids);
            self.adjusted_bg_pids.clear();
        }
        if let Some((pid, old_mask)) = self.saved_game_affinity.take() {
            let _ = restore_game_cpu_affinity(pid, old_mask);
        }
        if let Some(wlan_name) = self.wifi_scan_disabled_adapter.take() {
            let _ = set_wifi_scan_enabled(&wlan_name, true);
        }
        if let Some(prev_guid) = self.saved_power_plan_guid.take() {
            if activate_power_plan(&prev_guid) {
                self.cached_power_guid = Some(prev_guid);
                if let Some(p) = get_active_power_plan() {
                    self.active_power_plan_name = p.name;
                }
            }
        }
    }

    pub(crate) fn refresh_adapters(&mut self) {
        let (tx, rx) = mpsc::channel();
        self.adapters_rx = Some(rx);
        thread::spawn(move || {
            let list = query_network_adapters();
            let _ = tx.send(list);
        });
    }

    pub(crate) fn refresh_nodes_ping(&mut self) {
        let nodes: Vec<(usize, String)> = self
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| (i, n.host.to_string()))
            .collect();
        let (tx, rx) = mpsc::channel();
        self.node_ping_rx = Some(rx);
        let bind_ip = self.shared_adapter_ip.read().ok().and_then(|g| g.clone());

        thread::spawn(move || {
            let prober = IcmpProber::new();
            let src_ip = bind_ip.and_then(|s| s.trim().parse().ok());
            for (idx, host) in nodes {
                let ping = ping_with_prober(prober.as_ref(), &host, src_ip, 800);
                let _ = tx.send((idx, ping));
            }
        });
    }

    pub(crate) fn refresh_valve_regions_ping(&mut self, fetch_live: bool) {
        if self.is_probing_regions {
            return;
        }
        self.is_probing_regions = true;
        let current = self.valve_regions.clone();
        let bind_ip = self.shared_adapter_ip.read().ok().and_then(|g| g.clone());
        let (tx, rx) = mpsc::channel();
        self.valve_probe_rx = Some(rx);

        thread::spawn(move || {
            let mut regions = if fetch_live {
                fetch_valve_regions_live()
            } else {
                current
            };
            let prober = IcmpProber::new();
            let src_ip = bind_ip.and_then(|s| s.trim().parse().ok());
            for r in &mut regions {
                r.ping_ms = ping_with_prober(prober.as_ref(), &r.probe_ip, src_ip, 700);
            }
            let _ = tx.send(regions);
        });
    }

    pub(crate) fn run_dns_benchmark(&mut self) {
        self.is_benching_dns = true;
        let targets: Vec<(usize, &'static str)> = self
            .dns_presets
            .iter()
            .enumerate()
            .map(|(i, d)| (i, d.primary))
            .collect();
        let bind_ip = self.shared_adapter_ip.read().ok().and_then(|g| g.clone());
        let (tx, rx) = mpsc::channel();
        self.dns_bench_rx = Some(rx);

        thread::spawn(move || {
            let prober = IcmpProber::new();
            let src_ip = bind_ip.and_then(|s| s.trim().parse().ok());
            for (idx, ip) in targets {
                let mut sum = 0.0f32;
                let mut cnt = 0;
                for _ in 0..3 {
                    if let Some(ms) = ping_with_prober(prober.as_ref(), ip, src_ip, 700) {
                        sum += ms;
                        cnt += 1;
                    }
                    thread::sleep(Duration::from_millis(35));
                }
                let avg = if cnt > 0 { Some(sum / (cnt as f32)) } else { None };
                let _ = tx.send((idx, avg));
            }
        });
    }

    pub(crate) fn run_mtu_discovery(&mut self) {
        self.is_probing_mtu = true;
        let target = self.nodes[self.selected_node].host.to_string();
        let bind_ip = self.shared_adapter_ip.read().ok().and_then(|g| g.clone());
        let lang = self.language;
        let (tx, rx) = mpsc::channel();
        self.mtu_rx = Some(rx);

        thread::spawn(move || {
            let mtu = discover_optimal_mtu("1.1.1.1", bind_ip.as_deref())
                .or_else(|| discover_optimal_mtu(&target, bind_ip.as_deref()));

            let msg = match mtu {
                Some(m) => match lang {
                    Language::Ukrainian => format!("✔ Оптимальний Path MTU без фрагментації: {} байт", m),
                    Language::English => format!("✔ Optimal non-fragmenting Path MTU: {} bytes", m),
                    Language::Russian => format!("✔ Оптимальный Path MTU без фрагментации: {} байт", m),
                },
                None => match lang {
                    Language::Ukrainian => "⚠ Не вдалося визначити MTU (ICMP заблоковано)".into(),
                    Language::English => "⚠ Failed to probe Path MTU (ICMP blocked)".into(),
                    Language::Russian => "⚠ Не удалось определить MTU (ICMP заблокирован)".into(),
                },
            };
            let _ = tx.send((mtu, msg));
        });
    }

    fn start_real_ping_thread(&mut self) {
        if let Some(old_c) = &self.boost_cancel {
            old_c.store(false, Ordering::Relaxed);
        }

        let (tx, rx) = mpsc::channel();
        self.ping_rx = Some(rx);
        let target_host = self.nodes[self.selected_node].host.to_string();
        let adapter_ip_arc = self.shared_adapter_ip.clone();

        let cancel = Arc::new(AtomicBool::new(true));
        self.boost_cancel = Some(cancel.clone());

        thread::spawn(move || {
            let prober = IcmpProber::new();
            let dest_ip = resolve_ipv4(&target_host);

            while cancel.load(Ordering::Relaxed) {
                let bind_ip_str = adapter_ip_arc.read().ok().and_then(|g| g.clone());
                let src_ip = bind_ip_str.and_then(|s| s.trim().parse().ok());

                let rtt = match (&prober, dest_ip) {
                    (Some(p), Some(dst)) => p.ping_ipv4(dst, src_ip, 32, false, 850),
                    _ => native_icmp_ping(&target_host, None, 32, false, 850),
                };

                let _ = tx.send(PingTelemetrySample { rtt_ms: rtt });
                thread::sleep(Duration::from_millis(850));
            }
        });
    }

    pub(crate) fn run_diag_test(&mut self, burst_mode: bool) {
        self.is_pinging = true;
        self.diag_results.clear();
        let host = self.diag_host.trim().to_string();
        let bind_ip = self.shared_adapter_ip.read().ok().and_then(|g| g.clone());
        let lang = self.language;

        let count = if burst_mode { 30 } else { 10 };
        let interval_ms = if burst_mode { 50 } else { 150 };

        let start_msg = match lang {
            Language::Ukrainian => format!(
                "▶ {} ({} пакетів, інтервал {}ms) до '{}'...",
                if burst_mode { "Тест Bufferbloat / Стрибків" } else { "Нативний ICMP тест" },
                count,
                interval_ms,
                host
            ),
            Language::English => format!(
                "▶ {} ({} packets, {}ms interval) to '{}'...",
                if burst_mode { "Bufferbloat / Jitter Burst Test" } else { "Native ICMP Diagnostics" },
                count,
                interval_ms,
                host
            ),
            Language::Russian => format!(
                "▶ {} ({} пакетов, интервал {}ms) к '{}'...",
                if burst_mode { "Тест Bufferbloat / Скачков" } else { "Нативный ICMP тест" },
                count,
                interval_ms,
                host
            ),
        };
        self.diag_results.push(start_msg);

        let (tx, rx) = mpsc::channel();
        self.diag_rx = Some(rx);

        thread::spawn(move || {
            let resolved = resolve_ipv4(&host);
            let Some(dst_ip) = resolved else {
                let err = match lang {
                    Language::Ukrainian => format!("✖ Не вдалося розпізнати адресу '{}'", host),
                    Language::English => format!("✖ Failed to resolve host '{}'", host),
                    Language::Russian => format!("✖ Не удалось распознать адрес '{}'", host),
                };
                let _ = tx.send((err, true));
                return;
            };

            let src_ip = bind_ip.and_then(|s| s.trim().parse().ok());
            let Some(prober) = IcmpProber::new() else {
                let _ = tx.send(("✖ Failed to open Windows IcmpHandle.".into(), true));
                return;
            };

            let _ = tx.send((format!("Resolved IPv4: {}", dst_ip), false));

            let mut rtts: Vec<f32> = Vec::with_capacity(count);
            let mut lost = 0usize;

            for i in 1..=count {
                if let Some(ms) = prober.ping_ipv4(dst_ip, src_ip, 32, false, 900) {
                    rtts.push(ms);
                    if !burst_mode || i % 3 == 0 || ms > 50.0 {
                        let _ = tx.send((
                            format!("[{:02}/{}] Reply from {}: time={:.2} ms", i, count, dst_ip, ms),
                            false,
                        ));
                    }
                } else {
                    lost += 1;
                    let _ = tx.send((
                        format!("[{:02}/{}] Request timed out (PACKET LOSS!)", i, count),
                        false,
                    ));
                }
                thread::sleep(Duration::from_millis(interval_ms));
            }

            if !rtts.is_empty() {
                let min = rtts.iter().cloned().fold(f32::INFINITY, f32::min);
                let max = rtts.iter().cloned().fold(0.0f32, f32::max);
                let avg = rtts.iter().sum::<f32>() / (rtts.len() as f32);
                let jitter = if rtts.len() > 1 {
                    let sum_diff: f32 = rtts.windows(2).map(|w| (w[1] - w[0]).abs()).sum();
                    sum_diff / ((rtts.len() - 1) as f32)
                } else {
                    0.0
                };
                let loss_pct = (lost as f32 / count as f32) * 100.0;

                let _ = tx.send(("─────────────────────────────────────────────".into(), false));
                let summary = format!(
                    "✔ Min: {:.1}ms | Avg: {:.1}ms | Max: {:.1}ms | Jitter: {:.2}ms | Loss: {:.1}%",
                    min, avg, max, jitter, loss_pct
                );
                let _ = tx.send((summary, true));
            } else {
                let _ = tx.send((
                    "✖ 100% Packet Loss — target unreachable or blocks ICMP.".into(),
                    true,
                ));
            }
        });
    }
}

impl eframe::App for AppState {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if MAIN_HWND.load(Ordering::Relaxed) == 0 && self.hwnd_lookup_attempts < 10 {
            self.hwnd_lookup_attempts += 1;
            unsafe {
                use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
                let title = to_wide_null(APP_WINDOW_TITLE);
                let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
                if hwnd != 0 {
                    MAIN_HWND.store(hwnd as isize, Ordering::Relaxed);
                }
            }
        }

        if self.last_metrics_poll.elapsed() >= Duration::from_secs(1) {
            self.last_metrics_poll = Instant::now();
            self.sync_system_metrics();
        }

        if self.is_boosted && self.auto_clean_ram {
            let should_clean = self
                .last_ram_clean
                .is_some_and(|t| t.elapsed() >= Duration::from_secs(180));
            if should_clean && self.mem_stats.load_percent >= 70 {
                self.trigger_ram_clean();
            }
        }

        if ctx.input(|i| i.viewport().close_requested()) && !self.allow_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.is_hidden_to_tray = true;
            let hwnd = MAIN_HWND.load(Ordering::Relaxed);
            if hwnd != 0 {
                unsafe {
                    use windows_sys::Win32::UI::WindowsAndMessaging::{ShowWindow, SW_HIDE};
                    ShowWindow(hwnd as _, SW_HIDE);
                }
            } else {
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            }
        }

        if let Some(rx) = &self.tray_show_rx {
            while rx.try_recv().is_ok() {
                self.is_hidden_to_tray = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            }
        }

        // Poll network adapters
        let mut new_adapters = None;
        if let Some(rx) = &self.adapters_rx {
            while let Ok(list) = rx.try_recv() {
                if !list.is_empty() {
                    new_adapters = Some(list);
                }
            }
        }
        if let Some(list) = new_adapters {
            let first_load = self.adapters.is_empty();
            self.adapters = list;
            if first_load || self.selected_adapter_idx >= self.adapters.len() {
                self.selected_adapter_idx = 0;
                if let Some(a) = self.adapters.first() {
                    if let Ok(mut lock) = self.shared_adapter_ip.write() {
                        *lock = a.ip.clone();
                    }
                }
                if first_load {
                    self.refresh_nodes_ping();
                    self.run_health_audit();
                    self.refresh_valve_regions_ping(true);
                }
            }
        }

        // Poll Network Health Audit
        if let Some(rx) = &self.health_rx {
            while let Ok(rep) = rx.try_recv() {
                self.health = rep;
                self.health_busy = false;
            }
        }

        // Poll 10-second Node Ping updates
        if let Some(rx) = &self.node_ping_rx {
            let mut updated_any = false;
            while let Ok((idx, val)) = rx.try_recv() {
                if idx < self.nodes.len() {
                    self.nodes[idx].ping_ms = val;
                    updated_any = true;
                }
            }
            if updated_any {
                self.last_node_update = Instant::now();
                if self.auto_select_best_node {
                    if let Some((best_idx, _)) = self
                        .nodes
                        .iter()
                        .enumerate()
                        .filter_map(|(i, n)| n.ping_ms.map(|p| (i, p)))
                        .min_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
                    {
                        self.selected_node = best_idx;
                        if !self.is_boosted {
                            if let Some(p) = self.nodes[best_idx].ping_ms {
                                self.current_ping = p;
                            }
                        }
                    }
                }
            }
        }

        // Poll Valve SDR regions ping
        if let Some(rx) = &self.valve_probe_rx {
            while let Ok(list) = rx.try_recv() {
                self.valve_regions = list;
                self.is_probing_regions = false;
            }
        }

        // Poll DNS Benchmark
        if let Some(rx) = &self.dns_bench_rx {
            let mut any_recv = false;
            while let Ok((idx, val)) = rx.try_recv() {
                if idx < self.dns_presets.len() {
                    self.dns_presets[idx].ping_ms = val;
                }
                any_recv = true;
            }
            if any_recv && self.dns_presets.iter().all(|d| d.ping_ms.is_some()) {
                self.is_benching_dns = false;
            }
        }

        // Poll MTU discovery
        if let Some(rx) = &self.mtu_rx {
            while let Ok((mtu, msg)) = rx.try_recv() {
                self.mtu_result = mtu;
                self.mtu_status_msg = msg;
                self.is_probing_mtu = false;
            }
        }

        // Poll Tweaks Async Runner -> auto re-audit health!
        if let Some(rx) = &self.tweaks_rx {
            let mut finished = false;
            while let Ok(lines) = rx.try_recv() {
                for l in lines {
                    self.tweak_status_log.push(l);
                }
                self.tweaks_busy = false;
                finished = true;
            }
            if finished {
                self.run_health_audit();
            }
        }

        // Poll game detection channel
        let mut detect_events = Vec::new();
        if let Some(rx) = &self.detect_rx {
            while let Ok(detected) = rx.try_recv() {
                detect_events.push(detected);
            }
        }
        for detected in detect_events {
            match detected {
                Some(game) => {
                    let was_none = self.detected_game.is_none();
                    if let Some(idx) = self
                        .supported_games
                        .iter()
                        .position(|g| g.exe.eq_ignore_ascii_case(&game.exe))
                    {
                        self.selected_game = idx;
                        if !self.auto_select_best_node {
                            self.selected_node = self.supported_games[idx].server_idx;
                        }
                    }
                    self.detected_game = Some(game);

                    if was_none && self.auto_boost_on_detect && !self.is_boosted {
                        self.start_boost_session();
                    }
                }
                None => {
                    if self.detected_game.is_some() {
                        self.detected_game = None;
                    }
                }
            }
        }

        // Poll real telemetry channel
        if let Some(rx) = &self.ping_rx {
            while let Ok(sample) = rx.try_recv() {
                if self.recent_outcomes.len() >= 20 {
                    self.recent_outcomes.pop_front();
                }
                match sample.rtt_ms {
                    Some(ms) => {
                        self.recent_outcomes.push_back(true);
                        let prev = self.current_ping;
                        self.current_ping = ms;
                        let delta = (ms - prev).abs();
                        self.jitter = self.jitter + (delta - self.jitter) / 8.0;
                        if self.ping_history.len() >= 40 {
                            self.ping_history.pop_front();
                        }
                        self.ping_history.push_back(ms);
                    }
                    None => {
                        self.recent_outcomes.push_back(false);
                    }
                }
                if !self.recent_outcomes.is_empty() {
                    let lost = self.recent_outcomes.iter().filter(|&&ok| !ok).count();
                    self.packet_loss = (lost as f32 / self.recent_outcomes.len() as f32) * 100.0;
                }
            }
        }

        // Poll diag channel
        if let Some(rx) = &self.diag_rx {
            while let Ok((msg, done)) = rx.try_recv() {
                self.diag_results.push(msg);
                if done {
                    self.is_pinging = false;
                }
            }
        }

        let repaint_ms = if self.is_hidden_to_tray {
            2000
        } else if self.is_boosted
            || self.is_pinging
            || self.tweaks_busy
            || self.is_probing_mtu
            || self.is_benching_dns
        {
            300
        } else {
            500
        };
        ctx.request_repaint_after(Duration::from_millis(repaint_ms));

        let lang = self.language;

        // Top Header
        egui::TopBottomPanel::top("top_header").show(ctx, |ui| {
            ui.add_space(7.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("⚡ WPING")
                        .font(egui::FontId::proportional(22.0))
                        .color(egui::Color32::from_rgb(0, 235, 160))
                        .strong(),
                );
                ui.label(
                    egui::RichText::new(format!("v{}", APP_VERSION))
                        .font(egui::FontId::proportional(12.0))
                        .color(egui::Color32::from_rgb(0, 200, 255))
                        .strong(),
                );
                ui.label(
                    egui::RichText::new("FORTNITE PRO, POTATO MODE & PING OPTIMIZER")
                        .font(egui::FontId::proportional(11.0))
                        .color(egui::Color32::from_rgb(120, 140, 165)),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_label = match lang {
                        Language::Ukrainian => "❌ Вийти",
                        Language::English => "❌ Exit",
                        Language::Russian => "❌ Выйти",
                    };
                    if ui.button(close_label).clicked() {
                        self.stop_boost_session();
                        self.allow_exit = true;
                        std::process::exit(0);
                    }

                    ui.add_space(4.0);
                    egui::ComboBox::from_id_salt("lang_selector_combo")
                        .selected_text(self.language.label())
                        .width(72.0)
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

                    ui.add_space(4.0);
                    if self.is_admin {
                        ui.label(
                            egui::RichText::new("⚡ ADMIN")
                                .font(egui::FontId::proportional(11.0))
                                .color(egui::Color32::from_rgb(0, 255, 140))
                                .strong(),
                        );
                    } else {
                        let elev_txt = match lang {
                            Language::Ukrainian => "⚠ Адмін ↻",
                            Language::English => "⚠ Admin ↻",
                            Language::Russian => "⚠ Админ ↻",
                        };
                        let btn = egui::Button::new(
                            egui::RichText::new(elev_txt)
                                .font(egui::FontId::proportional(11.0))
                                .color(egui::Color32::BLACK)
                                .strong(),
                        )
                        .fill(egui::Color32::from_rgb(255, 190, 60));
                        if ui.add(btn).clicked() && restart_as_admin_with_arg(None) {
                            self.stop_boost_session();
                            self.allow_exit = true;
                            std::process::exit(0);
                        }
                    }

                    ui.add_space(6.0);
                    if self.is_boosted {
                        let active_label = match lang {
                            Language::Ukrainian => "● БУСТ АКТИВНИЙ",
                            Language::English => "● BOOST ACTIVE",
                            Language::Russian => "● БУСТ АКТИВЕН",
                        };
                        ui.label(
                            egui::RichText::new(active_label)
                                .color(egui::Color32::from_rgb(0, 255, 128))
                                .strong(),
                        );
                    } else {
                        let std_label = match lang {
                            Language::Ukrainian => "○ СТАНДАРТ",
                            Language::English => "○ STANDBY",
                            Language::Russian => "○ СТАНДАРТ",
                        };
                        ui.label(
                            egui::RichText::new(std_label)
                                .color(egui::Color32::from_rgb(135, 145, 160)),
                        );
                    }
                });
            });

            ui.add_space(5.0);
            ui.separator();
            ui.add_space(5.0);

            ui.horizontal(|ui| {
                let tab_titles = match lang {
                    Language::Ukrainian => [
                        (AppTab::Dashboard, "🎮 Оптимізатор"),
                        (AppTab::InputFps, "⚡ Інпут, 0.5ms & FPS"),
                        (AppTab::NetworkDns, "🌐 Мережа, DNS & Сервери"),
                        (AppTab::LocalTweaks, "⚙ Твіки Windows"),
                        (AppTab::Diagnostics, "📊 Діагностика"),
                    ],
                    Language::English => [
                        (AppTab::Dashboard, "🎮 Game Optimizer"),
                        (AppTab::InputFps, "⚡ Input, 0.5ms & FPS"),
                        (AppTab::NetworkDns, "🌐 Network, DNS & Servers"),
                        (AppTab::LocalTweaks, "⚙ Windows Tweaks"),
                        (AppTab::Diagnostics, "📊 Diagnostics"),
                    ],
                    Language::Russian => [
                        (AppTab::Dashboard, "🎮 Оптимизатор"),
                        (AppTab::InputFps, "⚡ Инпут, 0.5ms & FPS"),
                        (AppTab::NetworkDns, "🌐 Сеть, DNS и Серверы"),
                        (AppTab::LocalTweaks, "⚙ Твики Windows"),
                        (AppTab::Diagnostics, "📊 Диагностика"),
                    ],
                };

                for (tab, title) in tab_titles {
                    let is_selected = self.current_tab == tab;
                    let btn = egui::Button::new(
                        egui::RichText::new(title)
                            .font(egui::FontId::proportional(13.5))
                            .color(if is_selected {
                                egui::Color32::from_rgb(0, 235, 160)
                            } else {
                                egui::Color32::from_rgb(180, 195, 212)
                            }),
                    )
                    .fill(if is_selected {
                        egui::Color32::from_rgb(26, 36, 48)
                    } else {
                        egui::Color32::TRANSPARENT
                    });

                    if ui.add(btn).clicked() {
                        self.current_tab = tab;
                    }
                }
            });
            ui.add_space(5.0);
        });

        // Bottom Bar
        egui::TopBottomPanel::bottom("bottom_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let adapter_summary = if let Some(a) = self.adapters.get(self.selected_adapter_idx) {
                    format!("{} ({})", a.description, a.ip.as_deref().unwrap_or("No IP"))
                } else {
                    match lang {
                        Language::Ukrainian => "Пошук адаптера...".into(),
                        Language::English => "Detecting adapter...".into(),
                        Language::Russian => "Поиск адаптера...".into(),
                    }
                };

                let timer_ms = self.timer_res_current_100ns as f32 / 10000.0;
                let bot_label = format!(
                    "WPing v{} • {} • Timer: {:.3}ms",
                    APP_VERSION, adapter_summary, timer_ms
                );
                ui.label(
                    egui::RichText::new(bot_label)
                        .font(egui::FontId::proportional(11.0))
                        .color(egui::Color32::from_rgb(120, 138, 158)),
                );

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "RAM: {}% Free: {:.1}GB | Jitter: {:.1}ms | Loss: {:.0}%",
                            self.mem_stats.load_percent,
                            self.mem_stats.avail_mb as f32 / 1024.0,
                            self.jitter,
                            self.packet_loss
                        ))
                        .font(egui::FontId::proportional(11.0))
                        .color(egui::Color32::from_rgb(0, 215, 145)),
                    );
                });
            });
            ui.add_space(4.0);
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.add_space(6.0);
            match self.current_tab {
                AppTab::Dashboard => self.render_dashboard(ui),
                AppTab::InputFps => self.render_input_fps(ui),
                AppTab::NetworkDns => self.render_network_dns(ui),
                AppTab::LocalTweaks => self.render_local_tweaks(ui),
                AppTab::Diagnostics => self.render_diagnostics(ui),
            }
        });
    }
}

fn main() -> eframe::Result<()> {
    ensure_admin_or_exit();

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([920.0, 650.0])
        .with_min_inner_size([860.0, 560.0])
        .with_title(APP_WINDOW_TITLE);
    if let Some(icon) = load_window_icon() {
        viewport = viewport.with_icon(icon);
    }

    let native_options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        APP_WINDOW_TITLE,
        native_options,
        Box::new(|cc| {
            configure_egui_context(&cc.egui_ctx, [13, 16, 22], [17, 21, 28]);

            let mut app = AppState::default();
            app.sync_system_metrics();

            // Background Network Adapters Detection
            let (adapter_tx, adapter_rx) = mpsc::channel();
            app.adapters_rx = Some(adapter_rx);
            let egui_ctx_adapters = cc.egui_ctx.clone();
            thread::spawn(move || {
                let list = query_network_adapters();
                let _ = adapter_tx.send(list);
                egui_ctx_adapters.request_repaint();
            });

            // Background Native ICMP Relay Monitor (reuses single kernel ICMP handle)
            let (node_tx, node_rx) = mpsc::channel();
            app.node_ping_rx = Some(node_rx);
            let nodes_info: Vec<(usize, String)> = app
                .nodes
                .iter()
                .enumerate()
                .map(|(i, n)| (i, n.host.to_string()))
                .collect();
            let egui_ctx_nodes = cc.egui_ctx.clone();
            let adapter_ip_arc = app.shared_adapter_ip.clone();

            thread::spawn(move || {
                let prober = IcmpProber::new();
                loop {
                    let bind_ip = adapter_ip_arc.read().ok().and_then(|g| g.clone());
                    let src_ip = bind_ip.and_then(|s| s.trim().parse().ok());
                    for &(idx, ref host) in &nodes_info {
                        let ping = ping_with_prober(prober.as_ref(), host, src_ip, 800);
                        let _ = node_tx.send((idx, ping));
                    }
                    egui_ctx_nodes.request_repaint();
                    thread::sleep(Duration::from_secs(10));
                }
            });

            // Background Game Auto-Detector thread
            let (detect_tx, detect_rx) = mpsc::channel();
            app.detect_rx = Some(detect_rx);
            let games_list = app.supported_games.clone();
            let egui_ctx_games = cc.egui_ctx.clone();

            thread::spawn(move || loop {
                let found = scan_for_games(&games_list);
                let _ = detect_tx.send(found);
                egui_ctx_games.request_repaint();
                thread::sleep(Duration::from_millis(1500));
            });

            // Setup Localized Tray Icon
            let (show_tx, show_rx) = mpsc::channel();
            app.tray_show_rx = Some(show_rx);
            let lang = app.language;

            let icon = unsafe {
                #[link(name = "kernel32")]
                extern "system" {
                    fn GetModuleHandleW(lpModuleName: *const u16) -> isize;
                }
                let hinst = GetModuleHandleW(std::ptr::null());
                let custom = windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW(
                    hinst,
                    1usize as *const u16,
                );
                if custom != 0 {
                    custom
                } else {
                    windows_sys::Win32::UI::WindowsAndMessaging::LoadIconW(
                        0,
                        windows_sys::Win32::UI::WindowsAndMessaging::IDI_APPLICATION,
                    )
                }
            };

            let mut tray = TrayItem::new(APP_WINDOW_TITLE, IconSource::RawIcon(icon))
                .or_else(|_| TrayItem::new("WPing", IconSource::Resource("")))
                .ok();

            if let Some(tray_item) = &mut tray {
                let _ = tray_item.add_label(&format!("⚡ WPing v{} • Created by Vsqy", APP_VERSION));
                let _ = tray_item.add_label("───────────────");

                let show_txt = match lang {
                    Language::Ukrainian => "Показати WPing",
                    Language::English => "Show WPing",
                    Language::Russian => "Показать WPing",
                };
                let exit_txt = match lang {
                    Language::Ukrainian => "❌ Вийти з програми",
                    Language::English => "❌ Exit WPing",
                    Language::Russian => "❌ Выйти из программы",
                };

                let show_tx_c = show_tx.clone();
                let ctx_c1 = cc.egui_ctx.clone();
                let _ = tray_item.add_menu_item(show_txt, move || {
                    let _ = show_tx_c.send(());
                    let hwnd = MAIN_HWND.load(Ordering::Relaxed);
                    unsafe {
                        use windows_sys::Win32::UI::WindowsAndMessaging::{
                            FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
                        };
                        let target = if hwnd != 0 {
                            hwnd as _
                        } else {
                            let title = to_wide_null(APP_WINDOW_TITLE);
                            FindWindowW(std::ptr::null(), title.as_ptr())
                        };

                        if target != 0 {
                            ShowWindow(target, SW_SHOW);
                            ShowWindow(target, SW_RESTORE);
                            SetForegroundWindow(target);
                        }
                    }
                    ctx_c1.request_repaint();
                });

                let _ = tray_item.add_label("───────────────");

                let _ = tray_item.add_menu_item(exit_txt, move || {
                    std::process::exit(0);
                });
            }

            app._tray = tray;
            Ok(Box::new(app))
        }),
    )
}

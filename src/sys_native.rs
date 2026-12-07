pub use crate::common::CREATE_NO_WINDOW;
use crate::common::{to_wide_null, wide_eq_ignore_ascii_case};
use std::net::{Ipv4Addr, SocketAddr, ToSocketAddrs};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::str::FromStr;
use std::time::Instant;

#[derive(Clone, Copy, Debug)]
pub struct MemoryStats {
    pub load_percent: u32,
    pub total_mb: u64,
    pub avail_mb: u64,
    pub used_mb: u64,
}

#[derive(Clone, Debug)]
pub struct PowerPlanInfo {
    pub guid: String,
    pub name: String,
    pub is_active: bool,
}

#[derive(Clone)]
pub struct GameDefinition {
    pub name: &'static str,
    pub exe: &'static str,
    pub server_idx: usize,
}

#[derive(Clone)]
pub struct DetectedGame {
    pub name: String,
    pub exe: String,
    pub pid: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
#[allow(non_snake_case)]
pub struct FILTERKEYS {
    pub cbSize: u32,
    pub dwFlags: u32,
    pub iWaitMSec: u32,
    pub iDelayMSec: u32,
    pub iRepeatMSec: u32,
    pub iBounceMSec: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct IpOptionInformation {
    ttl: u8,
    tos: u8,
    flags: u8,
    options_size: u8,
    options_data: *mut u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct IcmpEchoReply {
    address: u32,
    status: u32,
    round_trip_time: u32,
    data_size: u16,
    reserved: u16,
    data: *mut u8,
    options: IpOptionInformation,
}

#[repr(C)]
#[allow(non_snake_case)]
struct MEMORYSTATUSEX {
    dwLength: u32,
    dwMemoryLoad: u32,
    ullTotalPhys: u64,
    ullAvailPhys: u64,
    ullTotalPageFile: u64,
    ullAvailPageFile: u64,
    ullTotalVirtual: u64,
    ullAvailVirtual: u64,
    ullAvailExtendedVirtual: u64,
}

#[repr(C)]
#[allow(non_snake_case)]
struct LUID {
    LowPart: u32,
    HighPart: i32,
}

#[repr(C)]
#[allow(non_snake_case)]
struct LUID_AND_ATTRIBUTES {
    Luid: LUID,
    Attributes: u32,
}

#[repr(C)]
#[allow(non_snake_case)]
struct TOKEN_PRIVILEGES {
    PrivilegeCount: u32,
    Privileges: [LUID_AND_ATTRIBUTES; 1],
}

const SPI_GETMOUSE: u32 = 0x0003;
const SPI_SETMOUSE: u32 = 0x0004;
const SPI_GETFILTERKEYS: u32 = 0x0032;
const SPI_SETFILTERKEYS: u32 = 0x0033;
const SPIF_UPDATEINIFILE: u32 = 0x0001;
const SPIF_SENDCHANGE: u32 = 0x0002;
const FKF_FILTERKEYSON: u32 = 0x00000001;
const FKF_AVAILABLE: u32 = 0x00000002;

const TOKEN_ADJUST_PRIVILEGES: u32 = 0x0020;
const TOKEN_QUERY: u32 = 0x0008;
const SE_PRIVILEGE_ENABLED: u32 = 0x00000002;

const PROCESS_SET_QUOTA: u32 = 0x0100;
const PROCESS_SET_INFORMATION: u32 = 0x0200;
const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

const NORMAL_PRIORITY_CLASS: u32 = 0x00000020;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x00004000;
const HIGH_PRIORITY_CLASS: u32 = 0x00000080;

#[link(name = "user32")]
extern "system" {
    fn SystemParametersInfoW(
        uiAction: u32,
        uiParam: u32,
        pvParam: *mut std::ffi::c_void,
        fWinIni: u32,
    ) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtSetTimerResolution(desired: u32, set: u8, current: *mut u32) -> i32;
    fn NtQueryTimerResolution(min: *mut u32, max: *mut u32, cur: *mut u32) -> i32;
    fn NtSetSystemInformation(
        system_info_class: i32,
        system_info: *mut std::ffi::c_void,
        system_info_len: u32,
    ) -> i32;
}

#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(uPeriod: u32) -> u32;
    fn timeEndPeriod(uPeriod: u32) -> u32;
}

#[link(name = "iphlpapi")]
extern "system" {
    fn IcmpCreateFile() -> isize;
    fn IcmpCloseHandle(handle: isize) -> i32;
    fn IcmpSendEcho2Ex(
        icmp_handle: isize,
        event: isize,
        apc_routine: isize,
        apc_context: isize,
        source_address: u32,
        destination_address: u32,
        request_data: *const u8,
        request_size: u16,
        request_options: *const IpOptionInformation,
        reply_buffer: *mut u8,
        reply_size: u32,
        timeout: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GlobalMemoryStatusEx(lpBuffer: *mut MEMORYSTATUSEX) -> i32;
    fn GetCurrentProcess() -> isize;
    fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
    fn CloseHandle(hObject: isize) -> i32;
    fn SetProcessWorkingSetSize(hProcess: isize, dwMinimumWorkingSetSize: usize, dwMaximumWorkingSetSize: usize) -> i32;
    fn SetPriorityClass(hProcess: isize, dwPriorityClass: u32) -> i32;
    fn GetPriorityClass(hProcess: isize) -> u32;
}

#[link(name = "advapi32")]
extern "system" {
    fn OpenProcessToken(ProcessHandle: isize, DesiredAccess: u32, TokenHandle: *mut isize) -> i32;
    fn LookupPrivilegeValueW(lpSystemName: *const u16, lpName: *const u16, lpLuid: *mut LUID) -> i32;
    fn AdjustTokenPrivileges(
        TokenHandle: isize,
        DisableAllPrivileges: i32,
        NewState: *const TOKEN_PRIVILEGES,
        BufferLength: u32,
        PreviousState: *mut std::ffi::c_void,
        ReturnLength: *mut u32,
    ) -> i32;
}

// ---------------- NATIVE ICMP PING & PATH MTU ----------------

pub fn resolve_ipv4(host_or_ip: &str) -> Option<Ipv4Addr> {
    let trimmed = host_or_ip.trim();
    if let Ok(ip) = Ipv4Addr::from_str(trimmed) {
        return Some(ip);
    }
    if let Ok(addrs) = format!("{}:80", trimmed).to_socket_addrs() {
        for addr in addrs {
            if let SocketAddr::V4(v4) = addr {
                return Some(*v4.ip());
            }
        }
    }
    None
}

pub struct IcmpProber {
    handle: isize,
}

impl IcmpProber {
    pub fn new() -> Option<Self> {
        let h = unsafe { IcmpCreateFile() };
        if h == -1 || h == 0 {
            None
        } else {
            Some(Self { handle: h })
        }
    }

    /// Sends a real kernel ICMP echo bound to optional source IPv4, returning exact ms via QPC/Instant.
    pub fn ping_ipv4(
        &self,
        dest_ip: Ipv4Addr,
        source_ip: Option<Ipv4Addr>,
        payload_size: usize,
        dont_fragment: bool,
        timeout_ms: u32,
    ) -> Option<f32> {
        static ICMP_PAYLOAD: [u8; 1500] = [0x61u8; 1500];

        let dst = u32::from_ne_bytes(dest_ip.octets());
        let src = source_ip.map(|ip| u32::from_ne_bytes(ip.octets())).unwrap_or(0);
        let len = payload_size.clamp(8, 1500);
        let reply_size = std::mem::size_of::<IcmpEchoReply>() + len + 64;
        let mut reply_buf = [0u8; 1664];
        debug_assert!(reply_size <= reply_buf.len());

        let opt = IpOptionInformation {
            ttl: 128,
            tos: 0,
            flags: if dont_fragment { 0x02 } else { 0 },
            options_size: 0,
            options_data: std::ptr::null_mut(),
        };

        let t0 = Instant::now();
        let ret = unsafe {
            IcmpSendEcho2Ex(
                self.handle,
                0,
                0,
                0,
                src,
                dst,
                ICMP_PAYLOAD.as_ptr(),
                len as u16,
                &opt,
                reply_buf.as_mut_ptr(),
                reply_size.min(reply_buf.len()) as u32,
                timeout_ms,
            )
        };
        let dt_ms = t0.elapsed().as_secs_f32() * 1000.0;

        if ret > 0 {
            let reply = unsafe { &*(reply_buf.as_ptr() as *const IcmpEchoReply) };
            if reply.status == 0 {
                return Some(dt_ms.max(0.2));
            }
        }
        None
    }
}

impl Drop for IcmpProber {
    fn drop(&mut self) {
        if self.handle != 0 && self.handle != -1 {
            unsafe {
                IcmpCloseHandle(self.handle);
            }
        }
    }
}

pub fn native_icmp_ping(
    target: &str,
    source_ip_str: Option<&str>,
    payload_size: usize,
    dont_fragment: bool,
    timeout_ms: u32,
) -> Option<f32> {
    let dest_ip = resolve_ipv4(target)?;
    let source_ip = source_ip_str.and_then(|s| Ipv4Addr::from_str(s.trim()).ok());
    let prober = IcmpProber::new()?;
    prober.ping_ipv4(dest_ip, source_ip, payload_size, dont_fragment, timeout_ms)
}

/// Binary searches highest non-fragmented Path MTU (range 1200..=1500) using IP_FLAG_DF.
pub fn discover_optimal_mtu(target: &str, source_ip_str: Option<&str>) -> Option<u16> {
    let dest_ip = resolve_ipv4(target)?;
    let source_ip = source_ip_str.and_then(|s| Ipv4Addr::from_str(s.trim()).ok());
    let prober = IcmpProber::new()?;

    // Verify target responds to basic DF ping first
    prober.ping_ipv4(dest_ip, source_ip, 572, true, 900)?;

    // Quick test 1472 (1500 MTU) directly first
    if prober.ping_ipv4(dest_ip, source_ip, 1472, true, 800).is_some() {
        return Some(1500);
    }

    let mut low: usize = 1200;
    let mut high: usize = 1471;
    let mut best: usize = 1200;

    while low <= high {
        let mid = (low + high) / 2;
        if prober.ping_ipv4(dest_ip, source_ip, mid, true, 700).is_some() {
            best = mid;
            low = mid + 1;
        } else {
            if mid == 0 {
                break;
            }
            high = mid - 1;
        }
    }

    Some((best + 28) as u16)
}

// ---------------- TIMER RESOLUTION ----------------

pub fn query_timer_resolution() -> (u32, u32, u32) {
    unsafe {
        let mut min = 156250u32;
        let mut max = 5000u32;
        let mut cur = 10000u32;
        NtQueryTimerResolution(&mut min, &mut max, &mut cur);
        (min, max, cur)
    }
}

pub fn enable_05ms_timer() {
    unsafe {
        timeBeginPeriod(1);
        let mut cur = 0u32;
        NtSetTimerResolution(5000, 1, &mut cur);
    }
}

pub fn disable_05ms_timer(min_100ns: u32) {
    unsafe {
        let mut cur = 0u32;
        let min = if min_100ns > 0 { min_100ns } else { 156250 };
        NtSetTimerResolution(min, 0, &mut cur);
        timeEndPeriod(1);
    }
}

// ---------------- FILTERKEYS & MOUSE 1:1 ----------------

pub fn query_filterkeys() -> (bool, u32, u32) {
    let mut fk = FILTERKEYS {
        cbSize: std::mem::size_of::<FILTERKEYS>() as u32,
        dwFlags: 0,
        iWaitMSec: 0,
        iDelayMSec: 0,
        iRepeatMSec: 0,
        iBounceMSec: 0,
    };
    unsafe {
        if SystemParametersInfoW(
            SPI_GETFILTERKEYS,
            fk.cbSize,
            &mut fk as *mut _ as *mut std::ffi::c_void,
            0,
        ) != 0
        {
            let on = (fk.dwFlags & FKF_FILTERKEYSON) != 0;
            let delay = if fk.iDelayMSec >= 50 && fk.iDelayMSec <= 2000 {
                fk.iDelayMSec
            } else {
                150
            };
            let repeat = if fk.iRepeatMSec >= 5 && fk.iRepeatMSec <= 1000 {
                fk.iRepeatMSec
            } else {
                25
            };
            return (on, delay, repeat);
        }
    }
    (false, 150, 25)
}

pub fn apply_filterkeys(delay_ms: u32, repeat_ms: u32) -> bool {
    let mut fk = FILTERKEYS {
        cbSize: std::mem::size_of::<FILTERKEYS>() as u32,
        dwFlags: FKF_FILTERKEYSON | FKF_AVAILABLE,
        iWaitMSec: 0,
        iDelayMSec: delay_ms,
        iRepeatMSec: repeat_ms,
        iBounceMSec: 0,
    };
    unsafe {
        SystemParametersInfoW(
            SPI_SETFILTERKEYS,
            fk.cbSize,
            &mut fk as *mut _ as *mut std::ffi::c_void,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        ) != 0
    }
}

pub fn disable_filterkeys() -> bool {
    let mut fk = FILTERKEYS {
        cbSize: std::mem::size_of::<FILTERKEYS>() as u32,
        dwFlags: FKF_AVAILABLE,
        iWaitMSec: 0,
        iDelayMSec: 1000,
        iRepeatMSec: 500,
        iBounceMSec: 0,
    };
    unsafe {
        SystemParametersInfoW(
            SPI_SETFILTERKEYS,
            fk.cbSize,
            &mut fk as *mut _ as *mut std::ffi::c_void,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        ) != 0
    }
}

pub fn is_mouse_accel_enabled() -> bool {
    let mut mouse = [0i32; 3];
    unsafe {
        if SystemParametersInfoW(SPI_GETMOUSE, 0, mouse.as_mut_ptr() as *mut _, 0) != 0 {
            return mouse[2] != 0;
        }
    }
    false
}

pub fn set_mouse_accel(enable: bool) -> bool {
    let mut mouse = if enable { [6i32, 10, 1] } else { [0i32, 0, 0] };
    unsafe {
        SystemParametersInfoW(
            SPI_SETMOUSE,
            0,
            mouse.as_mut_ptr() as *mut _,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        ) != 0
    }
}

// ---------------- RAM TELEMETRY & STANDBY CLEANER ----------------

pub fn query_memory_stats() -> MemoryStats {
    let mut mem: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    mem.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    unsafe {
        if GlobalMemoryStatusEx(&mut mem) != 0 {
            let total_mb = mem.ullTotalPhys / (1024 * 1024);
            let avail_mb = mem.ullAvailPhys / (1024 * 1024);
            return MemoryStats {
                load_percent: mem.dwMemoryLoad,
                total_mb,
                avail_mb,
                used_mb: total_mb.saturating_sub(avail_mb),
            };
        }
    }
    MemoryStats {
        load_percent: 0,
        total_mb: 0,
        avail_mb: 0,
        used_mb: 0,
    }
}

fn enable_profile_privilege() {
    unsafe {
        let mut token: isize = 0;
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token) != 0 {
            let priv_name: Vec<u16> = "SeProfileSingleProcessPrivilege\0".encode_utf16().collect();
            let mut luid = LUID { LowPart: 0, HighPart: 0 };
            if LookupPrivilegeValueW(std::ptr::null(), priv_name.as_ptr(), &mut luid) != 0 {
                let tp = TOKEN_PRIVILEGES {
                    PrivilegeCount: 1,
                    Privileges: [LUID_AND_ATTRIBUTES {
                        Luid: luid,
                        Attributes: SE_PRIVILEGE_ENABLED,
                    }],
                };
                AdjustTokenPrivileges(
                    token,
                    0,
                    &tp,
                    std::mem::size_of::<TOKEN_PRIVILEGES>() as u32,
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
            }
            CloseHandle(token);
        }
    }
}

/// Trims unused working sets of heavy background apps AND purges Windows Standby List when elevated.
/// Returns MB of physical RAM freed.
pub fn clean_ram_and_standby(is_admin: bool, exclude_game_pid: Option<u32>) -> (u64, bool) {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    let before = query_memory_stats();

    let trim_targets = [
        "chrome.exe",
        "msedge.exe",
        "opera.exe",
        "firefox.exe",
        "brave.exe",
        "discord.exe",
        "spotify.exe",
        "steamwebhelper.exe",
        "epicwebhelper.exe",
        "onedrive.exe",
        "slack.exe",
        "teams.exe",
        "searchhost.exe",
        "widgets.exe",
    ];

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot != INVALID_HANDLE_VALUE && snapshot != 0 {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    let pid = entry.th32ProcessID;
                    if Some(pid) != exclude_game_pid
                        && trim_targets
                            .iter()
                            .any(|&t| wide_eq_ignore_ascii_case(&entry.szExeFile, t))
                    {
                        let h = OpenProcess(PROCESS_SET_QUOTA | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                        if h != 0 {
                            SetProcessWorkingSetSize(h, usize::MAX, usize::MAX);
                            CloseHandle(h);
                        }
                    }
                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }
            windows_sys::Win32::Foundation::CloseHandle(snapshot);
        }
    }

    let mut standby_purged = false;
    if is_admin {
        enable_profile_privilege();
        unsafe {
            // SystemMemoryListInformation = 80
            // MemoryFlushModifiedList = 3, MemoryPurgeStandbyList = 4
            let mut cmd_flush: i32 = 3;
            let _ = NtSetSystemInformation(80, &mut cmd_flush as *mut _ as *mut _, 4);
            let mut cmd_purge: i32 = 4;
            let status = NtSetSystemInformation(80, &mut cmd_purge as *mut _ as *mut _, 4);
            if status == 0 {
                standby_purged = true;
            }
        }
    }

    let after = query_memory_stats();
    let freed_mb = after.avail_mb.saturating_sub(before.avail_mb);
    (freed_mb, standby_purged)
}

// ---------------- GAME DETECTION & LIVE PROCESS PRIORITY BALANCER ----------------

pub fn scan_for_games(supported_games: &[GameDefinition]) -> Option<DetectedGame> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot == 0 {
            return None;
        }

        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                for game in supported_games {
                    if wide_eq_ignore_ascii_case(&entry.szExeFile, game.exe) {
                        let pid = entry.th32ProcessID;
                        CloseHandle(snapshot);
                        return Some(DetectedGame {
                            name: game.name.to_string(),
                            exe: game.exe.to_string(),
                            pid,
                        });
                    }
                }

                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }

        CloseHandle(snapshot);
    }

    None
}

/// Lowers CPU priority of heavy background bloat processes during gaming, and tries boosting the detected game PID.
/// Returns list of (pid, original_priority) for safe restoration on Stop.
pub fn balance_processes_for_gaming(active_game_pid: Option<u32>) -> Vec<(u32, u32)> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };

    let bg_hogs = [
        "chrome.exe",
        "msedge.exe",
        "opera.exe",
        "firefox.exe",
        "brave.exe",
        "onedrive.exe",
        "searchindexer.exe",
        "widgets.exe",
        "tiworker.exe",
        "trustedinstaller.exe",
    ];

    let mut adjusted = Vec::new();

    unsafe {
        if let Some(gpid) = active_game_pid {
            let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, gpid);
            if h != 0 {
                let old = GetPriorityClass(h);
                if old == NORMAL_PRIORITY_CLASS {
                    if SetPriorityClass(h, HIGH_PRIORITY_CLASS) != 0 {
                        adjusted.push((gpid, old));
                    }
                }
                CloseHandle(h);
            }
        }

        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot != INVALID_HANDLE_VALUE && snapshot != 0 {
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;

            if Process32FirstW(snapshot, &mut entry) != 0 {
                loop {
                    let pid = entry.th32ProcessID;
                    if Some(pid) != active_game_pid
                        && bg_hogs
                            .iter()
                            .any(|&b| wide_eq_ignore_ascii_case(&entry.szExeFile, b))
                    {
                        let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, pid);
                        if h != 0 {
                            let old = GetPriorityClass(h);
                            if old == NORMAL_PRIORITY_CLASS && SetPriorityClass(h, BELOW_NORMAL_PRIORITY_CLASS) != 0 {
                                adjusted.push((pid, old));
                            }
                            CloseHandle(h);
                        }
                    }
                    if Process32NextW(snapshot, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snapshot);
        }
    }

    adjusted
}

pub fn restore_balanced_processes(adjusted: &[(u32, u32)]) {
    unsafe {
        for &(pid, old_prio) in adjusted {
            let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
            if h != 0 {
                SetPriorityClass(h, old_prio);
                CloseHandle(h);
            }
        }
    }
}

// ---------------- CPU TOPOLOGY & PER-GAME AFFINITY ENGINE ----------------

#[derive(Clone, Debug, Default)]
pub struct CpuTopology {
    pub physical_cores: u32,
    pub logical_threads: u32,
    pub all_mask: usize,
    pub physical_only_mask: usize,
    pub physical_skip_core0_mask: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct SystemLogicalProcessorInfo {
    processor_mask: usize,
    relationship: u32,
    _reserved: [u64; 2],
}

/// Queries physical cores vs SMT/Hyper-Threading topology via Win32 GetLogicalProcessorInformation.
pub fn query_cpu_topology() -> CpuTopology {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLogicalProcessorInformation(
            buf: *mut SystemLogicalProcessorInfo,
            len: *mut u32,
        ) -> i32;
    }

    let mut topo = CpuTopology::default();
    unsafe {
        let mut len: u32 = 0;
        GetLogicalProcessorInformation(std::ptr::null_mut(), &mut len);
        if len == 0 {
            return topo;
        }
        let item_sz = std::mem::size_of::<SystemLogicalProcessorInfo>();
        let count = (len as usize) / item_sz;
        let mut buf = vec![
            SystemLogicalProcessorInfo {
                processor_mask: 0,
                relationship: 0,
                _reserved: [0; 2],
            };
            count
        ];
        if GetLogicalProcessorInformation(buf.as_mut_ptr(), &mut len) == 0 {
            return topo;
        }
        let actual = (len as usize) / item_sz;
        for entry in buf.iter().take(actual) {
            if entry.relationship == 0 && entry.processor_mask != 0 {
                topo.physical_cores += 1;
                topo.logical_threads += entry.processor_mask.count_ones();
                topo.all_mask |= entry.processor_mask;
                let primary_bit = entry.processor_mask & entry.processor_mask.wrapping_neg();
                topo.physical_only_mask |= primary_bit;
            }
        }
    }

    topo.physical_skip_core0_mask = if topo.physical_cores >= 4 && topo.physical_only_mask != 0 {
        let first_bit = topo.physical_only_mask & topo.physical_only_mask.wrapping_neg();
        topo.physical_only_mask & !first_bit
    } else {
        topo.physical_only_mask
    };

    topo
}

fn find_process_pid_by_exe(exe_name: &str) -> Option<u32> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };

    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot == 0 {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = None;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                if wide_eq_ignore_ascii_case(&entry.szExeFile, exe_name) {
                    found = Some(entry.th32ProcessID);
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}

/// Applies CPU affinity mask to a running game process.
/// mode: 0 = All Threads, 1 = Physical Cores Only (No SMT/HT), 2 = Physical Cores skipping Core 0.
/// Returns (pid, applied_mask, previous_mask) on success.
pub fn apply_game_cpu_affinity(game_exe: &str, mode: u8) -> Result<(u32, usize, usize), String> {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetProcessAffinityMask(
            hProcess: isize,
            lpProcessAffinityMask: *mut usize,
            lpSystemAffinityMask: *mut usize,
        ) -> i32;
        fn SetProcessAffinityMask(hProcess: isize, dwProcessAffinityMask: usize) -> i32;
    }

    let pid = find_process_pid_by_exe(game_exe)
        .ok_or_else(|| format!("NOT_RUNNING:{}", game_exe))?;

    let topo = query_cpu_topology();
    let desired = match mode {
        1 => topo.physical_only_mask,
        2 => topo.physical_skip_core0_mask,
        _ => topo.all_mask,
    };
    if desired == 0 {
        return Err("CPU topology unavailable".into());
    }

    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION, 0, pid);
        if h == 0 {
            return Err("ACCESS_DENIED".into());
        }

        let mut old_mask: usize = 0;
        let mut sys_mask: usize = 0;
        let ok_get = GetProcessAffinityMask(h, &mut old_mask, &mut sys_mask);
        let target_mask = if ok_get != 0 && sys_mask != 0 {
            let masked = desired & sys_mask;
            if masked != 0 { masked } else { sys_mask }
        } else {
            desired
        };

        let ok_set = SetProcessAffinityMask(h, target_mask);
        CloseHandle(h);

        if ok_set == 0 {
            return Err("SET_AFFINITY_FAILED".into());
        }

        Ok((pid, target_mask, old_mask))
    }
}

pub fn restore_game_cpu_affinity(pid: u32, old_mask: usize) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn SetProcessAffinityMask(hProcess: isize, dwProcessAffinityMask: usize) -> i32;
    }
    if pid == 0 || old_mask == 0 {
        return false;
    }
    unsafe {
        let h = OpenProcess(PROCESS_SET_INFORMATION, 0, pid);
        if h == 0 {
            return false;
        }
        let ok = SetProcessAffinityMask(h, old_mask) != 0;
        CloseHandle(h);
        ok
    }
}

// ---------------- WINDOWS POWER PLAN MANAGER ----------------

pub fn list_power_plans() -> Vec<PowerPlanInfo> {
    let mut plans = Vec::new();
    let out = Command::new("powercfg")
        .args(&["/list"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(o) = out {
        let text = String::from_utf8_lossy(&o.stdout);
        for line in text.lines() {
            // Format: Power Scheme GUID: xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx  (Name) *
            if let Some(pos) = line.find("GUID:") {
                let rest = line[pos + 5..].trim();
                let mut parts = rest.splitn(2, ' ');
                if let (Some(guid), Some(tail)) = (parts.next(), parts.next()) {
                    let guid = guid.trim().to_string();
                    let is_active = tail.trim_end().ends_with('*');
                    let name = if let (Some(s), Some(e)) = (tail.find('('), tail.rfind(')')) {
                        tail[s + 1..e].to_string()
                    } else {
                        tail.replace('*', "").trim().to_string()
                    };
                    if guid.len() >= 32 {
                        plans.push(PowerPlanInfo { guid, name, is_active });
                    }
                }
            }
        }
    }
    plans
}

pub fn get_active_power_plan() -> Option<PowerPlanInfo> {
    list_power_plans().into_iter().find(|p| p.is_active)
}

/// Zero-spawn registry lookup for active Windows Power Scheme GUID (avoids polling `powercfg.exe`).
pub fn query_active_power_plan_guid_reg() -> Option<String> {
    reg_read_sz(
        HKEY_LOCAL_MACHINE,
        r"SYSTEM\CurrentControlSet\Control\Power\User\PowerSchemes",
        "ActivePowerScheme",
    )
}

pub fn activate_power_plan(guid: &str) -> bool {
    Command::new("powercfg")
        .args(&["/setactive", guid])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Activates Ultimate Performance (or duplicates Microsoft Ultimate template if missing, falling back to High Performance).
/// Returns (activated_ok, active_plan_name_or_guid).
pub fn activate_ultimate_or_high_perf() -> (bool, String) {
    let plans = list_power_plans();

    // 1. Prefer existing Ultimate Performance plan (GUID ends or contains or name matches)
    for p in &plans {
        let lower = p.name.to_lowercase();
        if lower.contains("ultimate") || lower.contains("максимальн") {
            if activate_power_plan(&p.guid) {
                return (true, p.name.clone());
            }
        }
    }

    // 2. Try unlocking Windows hidden Ultimate Performance template
    let dup = Command::new("powercfg")
        .args(&["-duplicatescheme", "e9a42b02-d5df-448d-aa00-03f14749eb61"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    if let Ok(o) = dup {
        let out_str = String::from_utf8_lossy(&o.stdout);
        for tok in out_str.split_whitespace() {
            if tok.len() == 36 && tok.chars().filter(|&c| c == '-').count() == 4 {
                if activate_power_plan(tok) {
                    return (true, "Ultimate Performance".to_string());
                }
            }
        }
    }

    // 3. Fallback to High Performance standard GUID
    let high_guid = "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c";
    if activate_power_plan(high_guid) {
        return (true, "High Performance".to_string());
    }

    for p in &plans {
        let lower = p.name.to_lowercase();
        if lower.contains("high") || lower.contains("висок") || lower.contains("высок") {
            if activate_power_plan(&p.guid) {
                return (true, p.name.clone());
            }
        }
    }

    (false, "Unavailable".to_string())
}

// ---------------- WI-FI ANTI-SCAN & NETWORK SESSION OPTIMIZATIONS ----------------

pub fn flush_dns_and_arp_cache() {
    let _ = Command::new("ipconfig")
        .args(&["/flushdns"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

/// Pauses Windows WLAN background SSID scanning during Boost (prevents every-60s 100ms+ Wi-Fi ping spikes).
/// Safely ignored on Ethernet; re-enabled on Stop Boost / Exit.
pub fn set_wifi_scan_enabled(adapter_name: &str, enable: bool) -> bool {
    if adapter_name.is_empty() {
        return false;
    }
    let state = if enable { "yes" } else { "no" };
    Command::new("netsh")
        .args(&[
            "wlan",
            "set",
            "autoconfig",
            &format!("enabled={}", state),
            &format!("interface={}", adapter_name),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// ---------------- FORTNITE PRO ENGINE (CONFIG + TELEMETRY PARSER) ----------------

#[derive(Clone, Debug)]
pub struct FortniteDiagnostics {
    pub installed: bool,
    pub config_path: String,
    pub reflex_mode: i32,
    pub low_latency_tweak1: bool,
    pub cosmetic_streaming_disabled: bool,
    pub eu_qos_summary: String,
    pub last_match_server: String,
    pub has_backup: bool,
    pub feature_level: String,
    pub mesh_quality_low: bool,
    pub resolution_quality: f32,
    pub all_heavy_gfx_zero: bool,
}

impl Default for FortniteDiagnostics {
    fn default() -> Self {
        Self {
            installed: false,
            config_path: String::new(),
            reflex_mode: 0,
            low_latency_tweak1: false,
            cosmetic_streaming_disabled: false,
            eu_qos_summary: String::new(),
            last_match_server: String::new(),
            has_backup: false,
            feature_level: String::new(),
            mesh_quality_low: false,
            resolution_quality: 100.0,
            all_heavy_gfx_zero: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct WindowsVisualFxState {
    pub transparency_disabled: bool,
    pub best_performance_fx: bool,
}

fn fortnite_config_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(|v| std::path::PathBuf::from(v).join("FortniteGame").join("Saved"))
}

/// Bounded reader keeping up to `head_bytes` from the start and `tail_bytes` from the end
/// so huge FortniteGame.log files never allocate tens of megabytes in memory.
pub fn read_log_head_and_tail(
    path: &std::path::Path,
    head_bytes: usize,
    tail_bytes: usize,
) -> std::io::Result<String> {
    use std::io::{Read, Seek, SeekFrom};

    let mut file = std::fs::File::open(path)?;
    let file_len = file.metadata()?.len();
    if file_len <= (head_bytes + tail_bytes) as u64 {
        let mut buf = Vec::with_capacity(file_len as usize);
        file.read_to_end(&mut buf)?;
        return Ok(String::from_utf8_lossy(&buf).into_owned());
    }

    let mut head_buf = vec![0u8; head_bytes];
    let n_head = file.read(&mut head_buf)?;
    file.seek(SeekFrom::End(-(tail_bytes as i64)))?;
    let mut tail_buf = Vec::with_capacity(tail_bytes);
    file.read_to_end(&mut tail_buf)?;

    let mut out = String::with_capacity(n_head + tail_buf.len() + 1);
    out.push_str(&String::from_utf8_lossy(&head_buf[..n_head]));
    out.push('\n');
    out.push_str(&String::from_utf8_lossy(&tail_buf));
    Ok(out)
}

pub fn inspect_fortnite_state() -> FortniteDiagnostics {
    let mut diag = FortniteDiagnostics::default();
    let Some(saved) = fortnite_config_dir() else {
        return diag;
    };

    let cfg_path = saved
        .join("Config")
        .join("WindowsClient")
        .join("GameUserSettings.ini");
    let bak_path = saved
        .join("Config")
        .join("WindowsClient")
        .join("GameUserSettings.ini.wping.bak");
    diag.has_backup = bak_path.exists();

    if cfg_path.exists() {
        diag.installed = true;
        diag.config_path = cfg_path.to_string_lossy().to_string();
        if let Ok(content) = std::fs::read_to_string(&cfg_path) {
            let mut heavy_zero_count = 0u8;
            let mut grass_off = false;
            let mut blur_off = false;

            for line in content.lines() {
                let l = line.trim();
                if let Some(val) = l.strip_prefix("LatencyTweak2=") {
                    diag.reflex_mode = val.trim().parse().unwrap_or(0);
                } else if let Some(val) = l.strip_prefix("bLatencyTweak1=") {
                    diag.low_latency_tweak1 = val.trim().eq_ignore_ascii_case("True");
                } else if let Some(val) = l.strip_prefix("bDisableCosmeticStreaming=") {
                    if val.trim().eq_ignore_ascii_case("True") {
                        diag.cosmetic_streaming_disabled = true;
                    }
                } else if let Some(val) = l.strip_prefix("CosmeticStreamingEnabled=") {
                    if val.trim().contains("Disabled") {
                        diag.cosmetic_streaming_disabled = true;
                    }
                } else if let Some(val) = l.strip_prefix("PreferredFeatureLevel=") {
                    diag.feature_level = val.trim().to_lowercase();
                } else if let Some(val) = l.strip_prefix("MeshQuality=") {
                    diag.mesh_quality_low = val.trim() == "0";
                } else if let Some(val) = l.strip_prefix("sg.ResolutionQuality=") {
                    if let Ok(v) = val.trim().parse::<f32>() {
                        diag.resolution_quality = v;
                    }
                } else if let Some(val) = l.strip_prefix("bShowGrass=") {
                    grass_off = val.trim().eq_ignore_ascii_case("False");
                } else if let Some(val) = l.strip_prefix("bMotionBlur=") {
                    blur_off = val.trim().eq_ignore_ascii_case("False");
                } else if l.starts_with("sg.") {
                    for k in &[
                        "sg.ViewDistanceQuality=",
                        "sg.AntiAliasingQuality=",
                        "sg.ShadowQuality=",
                        "sg.GlobalIlluminationQuality=",
                        "sg.ReflectionQuality=",
                        "sg.PostProcessQuality=",
                        "sg.TextureQuality=",
                        "sg.EffectsQuality=",
                        "sg.FoliageQuality=",
                        "sg.ShadingQuality=",
                    ] {
                        if let Some(v) = l.strip_prefix(k) {
                            if v.trim() == "0" {
                                heavy_zero_count += 1;
                            }
                        }
                    }
                }
            }
            diag.all_heavy_gfx_zero = heavy_zero_count >= 9 && grass_off && blur_off;
        }
    }

    // Parse FortniteGame.log (bounded head + tail) for real QoS datacenter pings (DE / GB / FR) & last match server IP
    let log_path = saved.join("Logs").join("FortniteGame.log");
    if let Ok(log_str) = read_log_head_and_tail(&log_path, 256 * 1024, 512 * 1024) {
        let mut de_p = String::new();
        let mut gb_p = String::new();
        let mut fr_p = String::new();
        let mut last_srv = String::new();
        let mut last_sub = String::new();

        for line in log_str.lines() {
            if line.contains("DE (EU):") {
                if let Some(pos) = line.find("average ping:") {
                    de_p = line[pos + 13..].split_whitespace().next().unwrap_or("").trim_end_matches(';').to_string();
                }
            } else if line.contains("GB (EU):") {
                if let Some(pos) = line.find("average ping:") {
                    gb_p = line[pos + 13..].split_whitespace().next().unwrap_or("").trim_end_matches(';').to_string();
                }
            } else if line.contains("FR (EU):") {
                if let Some(pos) = line.find("average ping:") {
                    fr_p = line[pos + 13..].split_whitespace().next().unwrap_or("").trim_end_matches(';').to_string();
                }
            } else if line.contains("SubRegion:") {
                if let Some(pos) = line.find("SubRegion:") {
                    last_sub = line[pos + 10..].split(',').next().unwrap_or("").trim().to_string();
                }
            } else if line.contains("LogNet: Browse:") && line.contains("/Game/Maps/Frontend") && line.contains(':') {
                if let Some(pos) = line.find("Browse:") {
                    let rest = line[pos + 7..].trim();
                    if let Some(slash) = rest.find('/') {
                        let host_port = &rest[..slash];
                        if host_port.chars().next().map_or(false, |c| c.is_ascii_digit()) {
                            last_srv = host_port.to_string();
                        }
                    }
                }
            }
        }

        if !de_p.is_empty() || !gb_p.is_empty() || !fr_p.is_empty() {
            diag.eu_qos_summary = format!("DE (Frankfurt): {} | GB (London): {} | FR (Paris): {}", de_p, gb_p, fr_p);
        }
        if !last_srv.is_empty() {
            diag.last_match_server = if last_sub.is_empty() {
                last_srv
            } else {
                format!("{} (EU SubRegion: {})", last_srv, last_sub)
            };
        }
    }

    diag
}

fn upsert_ini_key(lines: &mut Vec<String>, section: &str, key: &str, value: &str) {
    let prefix = format!("{}=", key);
    let mut in_section = false;
    let mut section_end_idx = None;

    for (i, line) in lines.iter_mut().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if in_section {
                section_end_idx = Some(i);
                break;
            }
            in_section = trimmed.eq_ignore_ascii_case(section);
        } else if in_section && trimmed.starts_with(&prefix) {
            *line = format!("{}={}", key, value);
            return;
        }
    }

    let new_line = format!("{}={}", key, value);
    if let Some(idx) = section_end_idx {
        lines.insert(idx, new_line);
    } else if in_section {
        lines.push(new_line);
    } else {
        lines.push(section.to_string());
        lines.push(new_line);
    }
}

fn edit_fortnite_ini<F>(mut f: F) -> Result<(), String>
where
    F: FnMut(&mut Vec<String>),
{
    let Some(saved) = fortnite_config_dir() else {
        return Err("LOCALAPPDATA not found".into());
    };
    let cfg_path = saved
        .join("Config")
        .join("WindowsClient")
        .join("GameUserSettings.ini");
    if !cfg_path.exists() {
        return Err("Fortnite GameUserSettings.ini not found".into());
    }

    if let Ok(meta) = std::fs::metadata(&cfg_path) {
        if meta.permissions().readonly() {
            return Err("GameUserSettings.ini has Read-Only attribute — disable Read-Only in file properties first".into());
        }
    }

    let bak_path = saved
        .join("Config")
        .join("WindowsClient")
        .join("GameUserSettings.ini.wping.bak");
    if !bak_path.exists() {
        let _ = std::fs::copy(&cfg_path, &bak_path);
    }

    let raw = std::fs::read_to_string(&cfg_path).map_err(|e| format!("Read error: {}", e))?;
    let mut lines: Vec<String> = raw.lines().map(|l| l.to_string()).collect();
    f(&mut lines);

    let out = lines.join("\r\n") + "\r\n";
    std::fs::write(&cfg_path, out.as_bytes()).map_err(|e| format!("Write error: {}", e))
}

/// Applies competitive Reflex & Cosmetic Streaming latency settings to Fortnite GameUserSettings.ini (backing up first).
pub fn optimize_fortnite_config() -> Result<String, String> {
    edit_fortnite_ini(|lines| {
        let sec = "[/Script/FortniteGame.FortGameUserSettings]";
        upsert_ini_key(lines, sec, "LatencyTweak2", "2");
        upsert_ini_key(lines, sec, "bLatencyTweak1", "True");
        upsert_ini_key(lines, sec, "bDisableCosmeticStreaming", "True");
        upsert_ini_key(lines, sec, "CosmeticStreamingEnabled", "CodeSet_Disabled");
        upsert_ini_key(lines, sec, "bAllowDownloadHighResMips", "False");
        upsert_ini_key(lines, sec, "bUseVSync", "False");
        upsert_ini_key(lines, sec, "bUseDynamicResolution", "False");
        upsert_ini_key(lines, sec, "bUseGPUCrashDebugging", "False");
    })?;

    Ok("Reflex=On+Boost, LowLatency=True, CosmeticStreaming=Off, VSync/DynRes=Off".into())
}

/// Separate switch: sets Fortnite D3D feature level ("es31" = Performance Mode, "sm5" = DX11, "sm6" = DX12).
pub fn set_fortnite_render_mode(feature_level: &str) -> Result<String, String> {
    let lvl = match feature_level {
        "es31" | "sm5" | "sm6" => feature_level,
        _ => return Err("Invalid feature level".into()),
    };
    edit_fortnite_ini(|lines| {
        upsert_ini_key(lines, "[D3DRHIPreference]", "PreferredFeatureLevel", lvl);
    })?;
    Ok(format!("Fortnite PreferredFeatureLevel={}", lvl))
}

/// Separate switch: sets Performance Mode Mesh Quality (0 = Low Meshes, 1 = High Meshes).
pub fn set_fortnite_mesh_quality(low_meshes: bool) -> Result<String, String> {
    let v = if low_meshes { "0" } else { "1" };
    edit_fortnite_ini(|lines| {
        upsert_ini_key(lines, "[PerformanceMode]", "MeshQuality", v);
    })?;
    Ok(format!("Fortnite MeshQuality={}", v))
}

/// Separate switch: sets 3D Resolution % (sg.ResolutionQuality + FortGameUserSettings scale keys).
pub fn set_fortnite_resolution_quality(percent: u32) -> Result<String, String> {
    let pct = percent.clamp(50, 100);
    let pct_str = pct.to_string();
    let pct_float = format!("{}.000000", pct);
    edit_fortnite_ini(|lines| {
        upsert_ini_key(lines, "[ScalabilityGroups]", "sg.ResolutionQuality", &pct_str);
        let fg = "[/Script/FortniteGame.FortGameUserSettings]";
        upsert_ini_key(lines, fg, "PotentiallyUpscaledResolutionQuality", &pct_float);
        upsert_ini_key(lines, fg, "NeverUpscaledResolutionQuality", &pct_float);
    })?;
    Ok(format!("Fortnite 3D ResolutionQuality={}%", pct))
}

/// Separate switch: sets all heavy Fortnite scalability settings to 0 (Minimal) or 1 (Low/Medium).
pub fn set_fortnite_minimal_graphics(enable: bool) -> Result<String, String> {
    let val = if enable { "0" } else { "1" };
    let flag = if enable { "False" } else { "True" };
    edit_fortnite_ini(|lines| {
        let sg = "[ScalabilityGroups]";
        for k in &[
            "sg.ViewDistanceQuality",
            "sg.AntiAliasingQuality",
            "sg.ShadowQuality",
            "sg.GlobalIlluminationQuality",
            "sg.ReflectionQuality",
            "sg.PostProcessQuality",
            "sg.TextureQuality",
            "sg.EffectsQuality",
            "sg.FoliageQuality",
            "sg.ShadingQuality",
        ] {
            upsert_ini_key(lines, sg, k, val);
        }
        let fg = "[/Script/FortniteGame.FortGameUserSettings]";
        upsert_ini_key(lines, fg, "bMotionBlur", "False");
        upsert_ini_key(lines, fg, "bShowGrass", flag);
    })?;
    Ok(if enable {
        "Fortnite Scalability=0 (Shadows/GI/Effects/Textures/Foliage/Grass=Off)".into()
    } else {
        "Fortnite Scalability set to 1 (Low/Standard)".into()
    })
}

pub fn restore_fortnite_config() -> Result<String, String> {
    let Some(saved) = fortnite_config_dir() else {
        return Err("LOCALAPPDATA not found".into());
    };
    let cfg_path = saved
        .join("Config")
        .join("WindowsClient")
        .join("GameUserSettings.ini");
    let bak_path = saved
        .join("Config")
        .join("WindowsClient")
        .join("GameUserSettings.ini.wping.bak");
    if !bak_path.exists() {
        return Err("Backup not found".into());
    }
    std::fs::copy(&bak_path, &cfg_path).map_err(|e| format!("Restore error: {}", e))?;
    Ok("Restored original Fortnite GameUserSettings.ini".into())
}

// =========================================================================
// WINDOWS REGISTRY HELPERS & VISUAL FX (DWM / GPU OFFLOAD)
// =========================================================================

const HKEY_CURRENT_USER: isize = -2147483647i32 as isize;
const HKEY_LOCAL_MACHINE: isize = -2147483646i32 as isize;
const KEY_READ_FLAGS: u32 = 0x20019;
const REG_SZ_TYPE: u32 = 1;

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

fn reg_read_sz(root: isize, subkey: &str, value_name: &str) -> Option<String> {
    let sub_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    let mut hkey: isize = 0;

    unsafe {
        if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ_FLAGS, &mut hkey) != 0 {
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
        if rc_size != 0 || kind != REG_SZ_TYPE || bytes < 2 {
            RegCloseKey(hkey);
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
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

fn reg_read_hkcu_dword(subkey: &str, value_name: &str) -> Option<u32> {
    let sub_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    let mut hkey: isize = 0;

    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub_w.as_ptr(), 0, KEY_READ_FLAGS, &mut hkey) != 0 {
            return None;
        }
        let mut data: u32 = 0;
        let mut size: u32 = std::mem::size_of::<u32>() as u32;
        let mut kind: u32 = 0;
        let rc = RegQueryValueExW(
            hkey,
            val_w.as_ptr(),
            std::ptr::null_mut(),
            &mut kind,
            &mut data as *mut u32 as *mut u8,
            &mut size,
        );
        RegCloseKey(hkey);
        if rc == 0 {
            Some(data)
        } else {
            None
        }
    }
}

fn reg_write_hkcu_dword(subkey: &str, value_name: &str, data: u32) -> Result<(), String> {
    const KEY_WRITE: u32 = 0x20006;
    const REG_DWORD: u32 = 4;

    let sub_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    let mut hkey: isize = 0;

    unsafe {
        let rc_open = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub_w.as_ptr(),
            0,
            std::ptr::null_mut(),
            0,
            KEY_WRITE,
            std::ptr::null(),
            &mut hkey,
            std::ptr::null_mut(),
        );
        if rc_open != 0 {
            return Err(format!("RegCreateKeyExW({}) failed ({})", subkey, rc_open));
        }
        let rc_set = RegSetValueExW(
            hkey,
            val_w.as_ptr(),
            0,
            REG_DWORD,
            &data as *const u32 as *const u8,
            std::mem::size_of::<u32>() as u32,
        );
        RegCloseKey(hkey);
        if rc_set != 0 {
            return Err(format!("RegSetValueExW({}) failed ({})", value_name, rc_set));
        }
    }
    Ok(())
}

pub fn inspect_windows_visual_fx() -> WindowsVisualFxState {
    let transp = reg_read_hkcu_dword(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
    );
    let vfx = reg_read_hkcu_dword(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
        "VisualFXSetting",
    );
    WindowsVisualFxState {
        transparency_disabled: transp == Some(0),
        best_performance_fx: vfx == Some(2),
    }
}

/// Separate switch: disables or restores Windows transparency & desktop visual effects (DWM GPU offload).
pub fn set_windows_visual_fx(disable_fx: bool) -> Result<String, String> {
    reg_write_hkcu_dword(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "EnableTransparency",
        if disable_fx { 0 } else { 1 },
    )?;
    reg_write_hkcu_dword(
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\VisualEffects",
        "VisualFXSetting",
        if disable_fx { 2 } else { 0 },
    )?;

    unsafe {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE,
        };
        const SPI_SETDROPSHADOW: u32 = 0x1025;
        const SPI_SETCLIENTAREAANIMATION: u32 = 0x1043;
        let param = if disable_fx { 0usize } else { 1usize };
        let _ = SystemParametersInfoW(
            SPI_SETDROPSHADOW,
            0,
            param as *mut std::ffi::c_void,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        );
        let _ = SystemParametersInfoW(
            SPI_SETCLIENTAREAANIMATION,
            0,
            param as *mut std::ffi::c_void,
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        );
    }

    Ok(if disable_fx {
        "Windows VisualFXSetting=2 & EnableTransparency=0 applied".into()
    } else {
        "Windows Transparency & Visual Effects restored".into()
    })
}

// =========================================================================
// NATIVE NVIDIA DRS / PROFILE INSPECTOR ENGINE (nvapi64.dll) — POTATO MODE
// =========================================================================

const NV_ID_LOD_BIAS_DX: u32 = 0x00738E8F; // Texture Filtering - LOD Bias (DX) (1 step = +0.125)
const NV_ID_DRIVER_CTRL_LOD_BIAS: u32 = 0x00638E8F; // Driver Controlled LOD Bias (0 = Off, 1 = On)
const NV_ID_LOD_BIAS_OGL: u32 = 0x20403F79; // Texture Filtering - LOD Bias (OGL) (1 step = +0.0625)
const NV_ID_AA_TRANSP_SS: u32 = 0x10D48A85; // Antialiasing - Transparency Supersampling (8 = ReplayAll)
const NV_ID_TEX_FILTER_QUAL: u32 = 0x00CE2691; // Texture Filtering - Quality (0x14 = High Performance)
const NV_ID_POWER_MGMT: u32 = 0x1057EB71; // Power Management Mode (1 = Prefer Maximum Performance)
const NVAPI_SETTING_NOT_FOUND: i32 = -160;

#[derive(Clone, Debug, Default)]
pub struct NvidiaPotatoStatus {
    pub nvapi_available: bool,
    pub profile_found: bool,
    pub potato_active: bool,
    pub lod_bias_dx: i32,
    pub driver_ctrl_lod_off: bool,
    pub aa_replay_all: bool,
    pub tex_quality_high_perf: bool,
    pub max_power_perf: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NvDrsSetting {
    version: u32,
    setting_name: [u16; 2048],
    setting_id: u32,
    setting_type: u32,
    setting_location: u32,
    is_current_predefined: u32,
    is_predefined_valid: u32,
    predefined_value_buf: [u8; 4100],
    current_value_buf: [u8; 4100],
}

impl Default for NvDrsSetting {
    fn default() -> Self {
        let mut s: Self = unsafe { std::mem::zeroed() };
        s.version = (std::mem::size_of::<Self>() as u32) | (1 << 16);
        s
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NvDrsProfile {
    version: u32,
    profile_name: [u16; 2048],
    gpu_support: u32,
    is_predefined: u32,
    num_of_apps: u32,
    num_of_settings: u32,
}

impl Default for NvDrsProfile {
    fn default() -> Self {
        let mut p: Self = unsafe { std::mem::zeroed() };
        p.version = (std::mem::size_of::<Self>() as u32) | (1 << 16);
        p
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NvDrsApplicationV1 {
    version: u32,
    is_predefined: u32,
    app_name: [u16; 2048],
    user_friendly_name: [u16; 2048],
    launcher: [u16; 2048],
}

impl Default for NvDrsApplicationV1 {
    fn default() -> Self {
        let mut a: Self = unsafe { std::mem::zeroed() };
        a.version = (std::mem::size_of::<Self>() as u32) | (1 << 16);
        a
    }
}

fn nv_wide_buf(s: &str) -> [u16; 2048] {
    let mut b = [0u16; 2048];
    for (i, c) in s.encode_utf16().take(2047).enumerate() {
        b[i] = c;
    }
    b
}

struct NvDrsSession {
    hmod: *mut std::ffi::c_void,
    sess: isize,
    destroy_fn: unsafe extern "C" fn(isize) -> i32,
    unload_fn: Option<unsafe extern "C" fn() -> i32>,
    load_fn: unsafe extern "C" fn(isize) -> i32,
    save_fn: unsafe extern "C" fn(isize) -> i32,
    find_profile_fn: unsafe extern "C" fn(isize, *const u16, *mut isize) -> i32,
    create_profile_fn: unsafe extern "C" fn(isize, *const NvDrsProfile, *mut isize) -> i32,
    create_app_fn: unsafe extern "C" fn(isize, isize, *mut NvDrsApplicationV1) -> i32,
    get_setting_fn: unsafe extern "C" fn(isize, isize, u32, *mut NvDrsSetting) -> i32,
    set_setting_fn: unsafe extern "C" fn(isize, isize, *mut NvDrsSetting) -> i32,
    del_setting_fn: unsafe extern "C" fn(isize, isize, u32) -> i32,
}

impl Drop for NvDrsSession {
    fn drop(&mut self) {
        unsafe {
            #[link(name = "kernel32")]
            extern "system" {
                fn FreeLibrary(hLibModule: *mut std::ffi::c_void) -> i32;
            }
            if self.sess != 0 {
                let _ = (self.destroy_fn)(self.sess);
            }
            if let Some(unload) = self.unload_fn {
                let _ = unload();
            }
            if !self.hmod.is_null() {
                let _ = FreeLibrary(self.hmod);
            }
        }
    }
}

impl NvDrsSession {
    fn open() -> Result<Self, String> {
        #[link(name = "kernel32")]
        extern "system" {
            fn LoadLibraryA(lpLibFileName: *const u8) -> *mut std::ffi::c_void;
            fn GetProcAddress(
                hModule: *mut std::ffi::c_void,
                lpProcName: *const u8,
            ) -> *const std::ffi::c_void;
            fn FreeLibrary(hLibModule: *mut std::ffi::c_void) -> i32;
        }

        unsafe {
            let hmod = LoadLibraryA(b"nvapi64.dll\0".as_ptr());
            if hmod.is_null() {
                return Err("nvapi64.dll not found (NVIDIA driver required)".into());
            }

            let qi_raw = GetProcAddress(hmod, b"nvapi_QueryInterface\0".as_ptr());
            if qi_raw.is_null() {
                FreeLibrary(hmod);
                return Err("nvapi_QueryInterface export missing".into());
            }

            type QiFn = unsafe extern "C" fn(u32) -> *const std::ffi::c_void;
            let qi: QiFn = std::mem::transmute(qi_raw);

            let resolve = |id: u32| -> Result<*const std::ffi::c_void, String> {
                let p = qi(id);
                if p.is_null() {
                    Err(format!("NVAPI function 0x{:08X} unavailable", id))
                } else {
                    Ok(p)
                }
            };

            let init_fn: unsafe extern "C" fn() -> i32 = match resolve(0x0150E828) {
                Ok(p) => std::mem::transmute(p),
                Err(e) => {
                    FreeLibrary(hmod);
                    return Err(e);
                }
            };
            let create_sess_fn: unsafe extern "C" fn(*mut isize) -> i32 =
                match resolve(0x0694D52E) {
                    Ok(p) => std::mem::transmute(p),
                    Err(e) => {
                        FreeLibrary(hmod);
                        return Err(e);
                    }
                };
            let destroy_fn: unsafe extern "C" fn(isize) -> i32 = match resolve(0xDAD9CFF8) {
                Ok(p) => std::mem::transmute(p),
                Err(e) => {
                    FreeLibrary(hmod);
                    return Err(e);
                }
            };
            let load_fn: unsafe extern "C" fn(isize) -> i32 = match resolve(0x375DBD6B) {
                Ok(p) => std::mem::transmute(p),
                Err(e) => {
                    FreeLibrary(hmod);
                    return Err(e);
                }
            };
            let save_fn: unsafe extern "C" fn(isize) -> i32 = match resolve(0xFCBC7E14) {
                Ok(p) => std::mem::transmute(p),
                Err(e) => {
                    FreeLibrary(hmod);
                    return Err(e);
                }
            };
            let find_profile_fn: unsafe extern "C" fn(isize, *const u16, *mut isize) -> i32 =
                match resolve(0x7E4A9A0B) {
                    Ok(p) => std::mem::transmute(p),
                    Err(e) => {
                        FreeLibrary(hmod);
                        return Err(e);
                    }
                };
            let create_profile_fn: unsafe extern "C" fn(
                isize,
                *const NvDrsProfile,
                *mut isize,
            ) -> i32 = match resolve(0xCC176068) {
                Ok(p) => std::mem::transmute(p),
                Err(e) => {
                    FreeLibrary(hmod);
                    return Err(e);
                }
            };
            let create_app_fn: unsafe extern "C" fn(
                isize,
                isize,
                *mut NvDrsApplicationV1,
            ) -> i32 = match resolve(0x4347A9DE) {
                Ok(p) => std::mem::transmute(p),
                Err(e) => {
                    FreeLibrary(hmod);
                    return Err(e);
                }
            };
            let get_setting_fn: unsafe extern "C" fn(
                isize,
                isize,
                u32,
                *mut NvDrsSetting,
            ) -> i32 = match resolve(0x73BF8338) {
                Ok(p) => std::mem::transmute(p),
                Err(e) => {
                    FreeLibrary(hmod);
                    return Err(e);
                }
            };
            let set_setting_fn: unsafe extern "C" fn(isize, isize, *mut NvDrsSetting) -> i32 =
                match resolve(0x577DD202) {
                    Ok(p) => std::mem::transmute(p),
                    Err(e) => {
                        FreeLibrary(hmod);
                        return Err(e);
                    }
                };
            let del_setting_fn: unsafe extern "C" fn(isize, isize, u32) -> i32 =
                match resolve(0xE4A26362) {
                    Ok(p) => std::mem::transmute(p),
                    Err(e) => {
                        FreeLibrary(hmod);
                        return Err(e);
                    }
                };

            let unload_raw = qi(0xD22BDD7E);
            let unload_fn: Option<unsafe extern "C" fn() -> i32> = if unload_raw.is_null() {
                None
            } else {
                Some(std::mem::transmute(unload_raw))
            };

            let rc_init = init_fn();
            if rc_init != 0 {
                FreeLibrary(hmod);
                return Err(format!("NvAPI_Initialize failed ({})", rc_init));
            }

            let mut sess: isize = 0;
            let rc_sess = create_sess_fn(&mut sess);
            if rc_sess != 0 || sess == 0 {
                if let Some(unload) = unload_fn {
                    let _ = unload();
                }
                FreeLibrary(hmod);
                return Err(format!("NvAPI_DRS_CreateSession failed ({})", rc_sess));
            }

            let obj = Self {
                hmod,
                sess,
                destroy_fn,
                unload_fn,
                load_fn,
                save_fn,
                find_profile_fn,
                create_profile_fn,
                create_app_fn,
                get_setting_fn,
                set_setting_fn,
                del_setting_fn,
            };

            let rc_load = (obj.load_fn)(obj.sess);
            if rc_load != 0 {
                return Err(format!("NvAPI_DRS_LoadSettings failed ({})", rc_load));
            }

            Ok(obj)
        }
    }

    fn find_fortnite_profile(&self) -> Option<isize> {
        let name = nv_wide_buf("Fortnite");
        let mut prof: isize = 0;
        let rc = unsafe { (self.find_profile_fn)(self.sess, name.as_ptr(), &mut prof) };
        if rc == 0 && prof != 0 {
            Some(prof)
        } else {
            None
        }
    }

    fn get_or_create_fortnite_profile(&self) -> Result<isize, String> {
        if let Some(p) = self.find_fortnite_profile() {
            return Ok(p);
        }

        let mut desc = NvDrsProfile::default();
        desc.profile_name = nv_wide_buf("Fortnite");
        desc.gpu_support = 1; // GeForce
        let mut prof: isize = 0;
        let rc = unsafe { (self.create_profile_fn)(self.sess, &desc, &mut prof) };
        if rc != 0 || prof == 0 {
            return Err(format!("NvAPI_DRS_CreateProfile failed ({})", rc));
        }

        for exe in &[
            "fortnitelauncher.exe",
            "fortniteclient-win64-shipping.exe",
            "fortniteclient-win64-shipping_eac_eos.exe",
            "fortniteclient-win64-shipping_be.exe",
            "fortniteclient-win64-shipping_eac.exe",
            "fortniteclient.exe",
            "fortniteclient-win64-test.exe",
        ] {
            let mut app = NvDrsApplicationV1::default();
            app.app_name = nv_wide_buf(exe);
            let _ = unsafe { (self.create_app_fn)(self.sess, prof, &mut app) };
        }

        Ok(prof)
    }

    fn get_dword(&self, prof: isize, setting_id: u32) -> Option<u32> {
        let mut st = NvDrsSetting::default();
        let rc = unsafe { (self.get_setting_fn)(self.sess, prof, setting_id, &mut st) };
        if rc == 0 {
            Some(u32::from_le_bytes(
                st.current_value_buf[0..4].try_into().ok()?,
            ))
        } else {
            None
        }
    }

    fn set_dword(&self, prof: isize, setting_id: u32, val: u32) -> Result<(), String> {
        let mut st = NvDrsSetting::default();
        st.setting_id = setting_id;
        st.setting_type = 0; // NVDRS_DWORD_TYPE
        st.current_value_buf[0..4].copy_from_slice(&val.to_le_bytes());
        let rc = unsafe { (self.set_setting_fn)(self.sess, prof, &mut st) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("SetSetting(0x{:08X}) failed ({})", setting_id, rc))
        }
    }

    fn del_setting(&self, prof: isize, setting_id: u32) -> Result<(), String> {
        let rc = unsafe { (self.del_setting_fn)(self.sess, prof, setting_id) };
        if rc == 0 || rc == NVAPI_SETTING_NOT_FOUND {
            Ok(())
        } else {
            Err(format!("DeleteProfileSetting(0x{:08X}) failed ({})", setting_id, rc))
        }
    }

    fn save(&self) -> Result<(), String> {
        let rc = unsafe { (self.save_fn)(self.sess) };
        if rc == 0 {
            Ok(())
        } else {
            Err(format!("NvAPI_DRS_SaveSettings failed ({})", rc))
        }
    }
}

/// Inspects live NVIDIA Driver Settings ("Fortnite" DRS profile) via nvapi64.dll.
pub fn inspect_nvidia_potato_state() -> NvidiaPotatoStatus {
    let mut st = NvidiaPotatoStatus::default();
    let Ok(drs) = NvDrsSession::open() else {
        return st;
    };
    st.nvapi_available = true;

    let Some(prof) = drs.find_fortnite_profile() else {
        return st;
    };
    st.profile_found = true;

    if let Some(raw_lod) = drs.get_dword(prof, NV_ID_LOD_BIAS_DX) {
        st.lod_bias_dx = raw_lod as i32;
    }
    st.driver_ctrl_lod_off = drs.get_dword(prof, NV_ID_DRIVER_CTRL_LOD_BIAS) == Some(0);
    st.aa_replay_all = drs.get_dword(prof, NV_ID_AA_TRANSP_SS) == Some(8);
    st.tex_quality_high_perf = drs.get_dword(prof, NV_ID_TEX_FILTER_QUAL) == Some(0x14);
    st.max_power_perf = drs.get_dword(prof, NV_ID_POWER_MGMT) == Some(1);
    st.potato_active = st.aa_replay_all || st.lod_bias_dx > 0;
    st
}

/// Applies native NVIDIA Profile Inspector Potato Mode to the Fortnite DRS profile ONLY.
/// Does NOT modify Fortnite rendering mode or GameUserSettings.ini.
/// level: 0 = Fortnite.nip Pro (+0.125 LOD), 1 = Classic Potato (+3.0 LOD), 2 = Ultra Clay (+7.5 LOD).
pub fn apply_nvidia_potato_mode(level: u8) -> Result<String, String> {
    let drs = NvDrsSession::open()?;
    let prof = drs.get_or_create_fortnite_profile()?;

    let (lod_dx, lod_ogl, label) = match level {
        0 => (0x00000001u32, 0x00000002u32, "Pro Lite (+0.125 LOD / Fortnite.nip)"),
        1 => (0x00000018u32, 0x00000030u32, "Potato Classic (+3.000 LOD)"),
        _ => (0x0000003Cu32, 0x00000078u32, "Ultra Clay (+7.500 LOD)"),
    };

    drs.set_dword(prof, NV_ID_DRIVER_CTRL_LOD_BIAS, 0)?; // Off so DX LOD Bias applies cleanly
    drs.set_dword(prof, NV_ID_LOD_BIAS_DX, lod_dx)?;
    // OGL LOD Bias (0x20403F79) returns NVAPI_INVALID_USER_PRIVILEGE (-137) on modern drivers without Admin;
    // Fortnite uses DX11/DX12/es31 (never OpenGL), so treat OGL LOD Bias as best-effort optional.
    let _ = drs.set_dword(prof, NV_ID_LOD_BIAS_OGL, lod_ogl);
    drs.set_dword(prof, NV_ID_AA_TRANSP_SS, 8)?; // AA_MODE_REPLAY_MODE_ALL (Potato textures)
    drs.set_dword(prof, NV_ID_TEX_FILTER_QUAL, 0x14)?; // High Performance
    drs.set_dword(prof, NV_ID_POWER_MGMT, 1)?; // Prefer Maximum Performance
    drs.save()?;

    Ok(format!(
        "NVIDIA DRS Potato [{}] applied & saved (AA=0x08, DriverLOD=Off, Quality=HighPerf)",
        label
    ))
}

/// Removes Potato Mode overrides from the Fortnite NVIDIA DRS profile (restoring sharp standard textures).
pub fn disable_nvidia_potato_mode() -> Result<String, String> {
    let drs = NvDrsSession::open()?;
    let Some(prof) = drs.find_fortnite_profile() else {
        return Err("NVIDIA Fortnite profile not found".into());
    };

    drs.del_setting(prof, NV_ID_LOD_BIAS_DX)?;
    drs.del_setting(prof, NV_ID_DRIVER_CTRL_LOD_BIAS)?;
    let _ = drs.del_setting(prof, NV_ID_LOD_BIAS_OGL);
    drs.del_setting(prof, NV_ID_AA_TRANSP_SS)?;
    drs.save()?;

    Ok("Potato Mode overrides removed from NVIDIA Fortnite profile (Standard textures restored)".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nv_wide_buf_null_terminates() {
        let buf = nv_wide_buf("Fortnite");
        assert_eq!(buf[0], b'F' as u16);
        assert_eq!(buf[8], 0);
        assert_eq!(buf[2047], 0);
    }

    #[test]
    fn nv_drs_repeated_inspect_does_not_crash() {
        for _ in 0..3 {
            let st = inspect_nvidia_potato_state();
            if st.nvapi_available {
                assert_eq!(st.potato_active, st.aa_replay_all || st.lod_bias_dx > 0);
            }
        }
    }

    #[test]
    fn win_visual_fx_inspect_reads_cleanly() {
        let _ = inspect_windows_visual_fx();
    }

    #[test]
    fn nv_drs_potato_apply_and_disable_roundtrip() {
        let orig = inspect_nvidia_potato_state();
        if !orig.nvapi_available {
            return;
        }
        let res_on = apply_nvidia_potato_mode(0);
        assert!(res_on.is_ok(), "apply failed: {:?}", res_on);
        let st_on = inspect_nvidia_potato_state();
        assert!(st_on.potato_active);
        assert!(st_on.aa_replay_all);
        assert_eq!(st_on.lod_bias_dx, 1);

        if orig.potato_active {
            let lvl = if orig.lod_bias_dx >= 50 {
                2
            } else if orig.lod_bias_dx >= 12 {
                1
            } else {
                0
            };
            assert!(apply_nvidia_potato_mode(lvl).is_ok());
        } else {
            let res_off = disable_nvidia_potato_mode();
            assert!(res_off.is_ok(), "disable failed: {:?}", res_off);
            let st_off = inspect_nvidia_potato_state();
            assert!(!st_off.potato_active);
        }
    }

    #[test]
    fn cpu_topology_query_is_consistent() {
        let topo = query_cpu_topology();
        assert!(topo.physical_cores > 0);
        assert!(topo.logical_threads >= topo.physical_cores);
        assert_eq!(topo.physical_only_mask.count_ones(), topo.physical_cores);
        assert_eq!(topo.all_mask.count_ones(), topo.logical_threads);
    }

    #[test]
    fn read_log_head_and_tail_bounds_large_files() {
        let dir = std::env::temp_dir().join("wping_log_bound_test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let small_path = dir.join("small.log");
        std::fs::write(&small_path, b"HEAD_LINE\nTAIL_LINE\n").unwrap();
        let small = read_log_head_and_tail(&small_path, 64, 64).unwrap();
        assert!(small.contains("HEAD_LINE"));
        assert!(small.contains("TAIL_LINE"));

        let big_path = dir.join("big.log");
        let mut big_data = Vec::new();
        big_data.extend_from_slice(b"HEADER_MARKER_123\n");
        big_data.resize(2000, b'X');
        big_data.extend_from_slice(b"\nFOOTER_MARKER_987\n");
        std::fs::write(&big_path, &big_data).unwrap();

        let bounded = read_log_head_and_tail(&big_path, 128, 128).unwrap();
        assert!(bounded.contains("HEADER_MARKER_123"));
        assert!(bounded.contains("FOOTER_MARKER_987"));
        assert!(bounded.len() <= 270);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn query_active_power_plan_guid_reg_reads_cleanly() {
        let guid = query_active_power_plan_guid_reg();
        assert!(guid.as_deref().map_or(false, |g| g.len() >= 32));
    }
}





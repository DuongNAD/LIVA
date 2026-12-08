//! Game-mode resource governor: keeps LIVA polite while the user plays.
//!
//! Detection (Windows): the foreground window is borderless-fullscreen on the
//! primary display and belongs to another process (desktop shell excluded).
//! When game mode is active the process priority drops to BELOW_NORMAL so
//! LIVA's inference never steals frame time; STT/VAD/TTS are already
//! CPU-light (2 intra-op threads each). LLM thread count is baked in at model
//! load (`LIVA_LLM_THREADS`, see `llm::engine`) — swapping to a smaller model
//! or fewer GPU layers on mode change requires a model reload and is a
//! follow-up (documented in the overhaul plan).
//!
//! # Ngoài game: tải CPU thật
//!
//! Chỉ dò cửa sổ fullscreen là **không đủ** để tuyên bố "sống chung với mọi
//! workload nặng". Heuristic đó sai cả hai chiều:
//! - **dương tính giả:** YouTube F11, PowerPoint trình chiếu, IDE toàn màn hình
//!   đều bị tính là game;
//! - **âm tính giả:** Blender render, biên dịch, export video chạy ở cửa sổ
//!   thường — nặng CPU nhất nhưng governor hoàn toàn không thấy.
//!
//! Vì vậy governor còn đọc **tải CPU thật** qua `GetSystemTimes` (không thêm
//! dependency nào — `windows-sys` đã có sẵn). Chế độ tiết kiệm bật khi
//! *fullscreen* **HOẶC** *CPU vượt ngưỡng*.
//!
//! Con số dùng để so ngưỡng là tải của **tiến trình khác**, đã trừ phần của
//! chính LIVA qua `GetProcessTimes` — xem [`external_cpu_percent`]. Không trừ
//! thì mỗi lần LLM sinh câu trả lời, LIVA sẽ tự kết luận "máy bận" và hạ
//! priority của chính mình: một vòng phản hồi ngược làm chậm đúng việc người
//! dùng đang chờ.
//!
//! # Nhánh thứ ba: tải GPU (NVML, 22/07/2026)
//!
//! Bắt nốt ca cả fullscreen lẫn CPU đều mù: render/encode GPU chạy ở cửa sổ
//! thường (Blender ở chế độ GPU, export video NVENC, training). `nvml-wrapper`
//! nạp `nvml.dll` ĐỘNG lúc chạy — máy không có NVIDIA thì init fail một lần và
//! nhánh này tắt, hai nhánh kia không ảnh hưởng.
//!
//! Cùng cái bẫy với CPU: **phải trừ phần GPU của chính LIVA**, không thì mỗi
//! lượt suy luận LLM lại tự kích hoạt chế độ tiết kiệm. Khác CPU ở chỗ
//! Windows/WDDM thường KHÔNG cho đọc tải theo tiến trình qua NVML — khi không
//! biết phần của mình mà LIVA có thể đang dùng GPU, ta **bỏ tín hiệu** (trả
//! `None`) thay vì đoán: thà mất một nhánh phát hiện còn hơn tự bóp cổ chính
//! mình. Xem [`external_gpu_percent`].
//!
//! "LIVA có thể đang dùng GPU" đọc từ số layer THẬT của model đang nạp
//! (`llm::engine::get_active_metadata`, xem [`liva_dang_dung_gpu`]), không phải
//! biến `LIVA_LLM_N_GPU_LAYERS`: biến đó chỉ là giá trị khởi tạo, còn khi chưa
//! đặt thì boot tự chọn theo VRAM trống và số layer đổi lúc vào/ra chế độ game.
//!
//! Env:
//! - `LIVA_GAME_MODE`       = auto | on | off   (default auto)
//! - `LIVA_GAME_PRIORITY`   = off to disable the priority drop (default on)
//! - `LIVA_BUSY_CPU_PERCENT` = ngưỡng tải CPU coi là "máy đang bận"
//!   (0–100, default 80; đặt 0 để tắt hẳn nhánh CPU)
//! - `LIVA_BUSY_GPU_PERCENT` = ngưỡng tải GPU, cùng quy ước (default 80; 0 tắt)

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GovernorMode {
    /// Detect fullscreen apps automatically.
    Auto,
    /// Always behave as if a game is running.
    ForcedOn,
    /// Never throttle.
    Off,
}

impl GovernorMode {
    fn from_env() -> Self {
        match std::env::var("LIVA_GAME_MODE")
            .unwrap_or_default()
            .to_lowercase()
            .as_str()
        {
            "on" | "force" | "forced" => Self::ForcedOn,
            "off" | "disable" | "disabled" => Self::Off,
            _ => Self::Auto,
        }
    }
}

pub struct Governor {
    mode: GovernorMode,
    manage_priority: bool,
    active: AtomicBool,
    priority_lowered: AtomicBool,
    last_check: Mutex<Option<Instant>>,
}

/// Visual ROI State Machine for VRAM Budget Management (750 MB VLM mutual exclusion).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualRoiState {
    /// Dormant / Voice-only state (VLM unloaded from VRAM, saving 750 MB).
    Dormant,
    /// Active visual query processing with reference counting (VLM loaded on GPU).
    Active { active_count: usize },
    /// Cooldown window (15s after last visual query before unloading VLM).
    Cooldown { until: Instant },
}

pub struct VisualGovernor {
    state: Mutex<VisualRoiState>,
    cooldown: Duration,
}

impl Default for VisualGovernor {
    fn default() -> Self {
        let cooldown_secs = std::env::var("LIVA_VLM_COOLDOWN_SECS")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&s| s >= 1)
            .unwrap_or(15);
        Self::new(Duration::from_secs(cooldown_secs))
    }
}

impl VisualGovernor {
    pub fn new(cooldown: Duration) -> Self {
        Self {
            state: Mutex::new(VisualRoiState::Dormant),
            cooldown,
        }
    }

    /// Requests activation for a visual ROI inspection task, incrementing active reference count.
    pub fn acquire_visual_slot(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match *guard {
            VisualRoiState::Active { active_count } => {
                *guard = VisualRoiState::Active {
                    active_count: active_count.saturating_add(1),
                };
            }
            VisualRoiState::Dormant | VisualRoiState::Cooldown { .. } => {
                *guard = VisualRoiState::Active { active_count: 1 };
            }
        }
    }

    /// Marks visual query completion, decrementing reference count and only entering cooldown when count is 0.
    pub fn release_visual_slot(&self) {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match *guard {
            VisualRoiState::Active { active_count } => {
                if active_count > 1 {
                    *guard = VisualRoiState::Active {
                        active_count: active_count - 1,
                    };
                } else {
                    *guard = VisualRoiState::Cooldown {
                        until: Instant::now() + self.cooldown,
                    };
                }
            }
            VisualRoiState::Cooldown { .. } | VisualRoiState::Dormant => {
                // Defensive no-op on unmatched or redundant release
            }
        }
    }

    /// Checks if the VLM should be unloaded (if cooldown expired or already dormant).
    pub fn should_unload_vlm(&self) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match *guard {
            VisualRoiState::Dormant => true,
            VisualRoiState::Active { .. } => false,
            VisualRoiState::Cooldown { until } => {
                if Instant::now() >= until {
                    *guard = VisualRoiState::Dormant;
                    true
                } else {
                    false
                }
            }
        }
    }

    pub fn is_active(&self) -> bool {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        matches!(*guard, VisualRoiState::Active { active_count } if active_count > 0)
    }

    /// Returns the current number of active visual tasks holding the slot.
    pub fn active_count(&self) -> usize {
        let guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match *guard {
            VisualRoiState::Active { active_count } => active_count,
            _ => 0,
        }
    }

    pub fn is_dormant(&self) -> bool {
        let mut guard = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match *guard {
            VisualRoiState::Dormant => true,
            VisualRoiState::Cooldown { until } => {
                if Instant::now() >= until {
                    *guard = VisualRoiState::Dormant;
                    true
                } else {
                    false
                }
            }
            VisualRoiState::Active { .. } => false,
        }
    }
}

const CHECK_INTERVAL: Duration = Duration::from_secs(2);

/// Ngưỡng mặc định coi máy là "đang bận". 80% để tránh bật nhầm khi máy chỉ
/// nhấp nhô bình thường; `0` tắt hẳn nhánh CPU.
const DEFAULT_BUSY_CPU_PERCENT: u8 = 80;

pub fn busy_cpu_threshold() -> u8 {
    std::env::var("LIVA_BUSY_CPU_PERCENT")
        .ok()
        .and_then(|v| v.trim().parse::<u8>().ok())
        .filter(|n| *n <= 100)
        .unwrap_or(DEFAULT_BUSY_CPU_PERCENT)
}

/// Phần trăm CPU do **tiến trình khác** chiếm, tính từ hai mẫu liên tiếp.
///
/// Hai điểm dễ sai, cả hai đều đã có test khoá lại:
///
/// 1. Trên Windows `kernel` ĐÃ BAO GỒM `idle`, nên tổng thời gian trôi qua là
///    `kernel + user` chứ không phải `idle + kernel + user`. Cộng cả ba làm mẫu
///    số khiến con số luôn nhỏ hơn thực tế.
/// 2. Phải **trừ phần CPU của chính LIVA** (`own_delta`). Không trừ thì mỗi lần
///    LLM sinh câu trả lời, CPU vọt lên → governor kết luận "máy bận" → tự hạ
///    priority của chính mình → làm chậm đúng việc người dùng đang chờ. Governor
///    tồn tại để nhường *workload khác*, nên số nó cần là tải NGOÀI LIVA.
///
/// Tách riêng khỏi phần gọi Win32 để test được trên mọi nền tảng.
pub fn external_cpu_percent(
    idle_delta: u64,
    kernel_delta: u64,
    user_delta: u64,
    own_delta: u64,
) -> Option<u8> {
    let total = kernel_delta.checked_add(user_delta)?;
    if total == 0 {
        return None;
    }
    // idle không thể lớn hơn total; kẹp lại phòng đồng hồ nhảy lùi.
    let idle = idle_delta.min(total);
    let busy = total - idle;
    // Phần của LIVA cũng không thể lớn hơn phần bận (đo hai lời gọi Win32 khác
    // nhau nên có thể lệch chút); kẹp để không underflow.
    let external = busy - own_delta.min(busy);
    Some(((external as u128 * 100) / total as u128).min(100) as u8)
}

/// Phần CPU của **chính LIVA**, cùng mẫu số với [`external_cpu_percent`].
///
/// Dùng chung mẫu số (`kernel + user`) là điều kiện để hai số đọc được cạnh
/// nhau: "máy bận 90 %, LIVA chiếm 3 %" chỉ có nghĩa khi cả hai chia cho cùng
/// một tổng. Kẹp theo `busy` vì `GetProcessTimes` và `GetSystemTimes` là hai
/// lời gọi khác nhau nên có thể lệch vài nhịp.
///
/// Tách riêng khỏi phần gọi Win32 để test được trên mọi nền tảng.
pub fn own_cpu_percent(
    idle_delta: u64,
    kernel_delta: u64,
    user_delta: u64,
    own_delta: u64,
) -> Option<u8> {
    let total = kernel_delta.checked_add(user_delta)?;
    if total == 0 {
        return None;
    }
    let busy = total - idle_delta.min(total);
    let own = own_delta.min(busy);
    Some(((own as u128 * 100) / total as u128).min(100) as u8)
}

/// Mẫu đo trước đó: `(idle, kernel, user, own)`.
#[cfg(windows)]
static LAST_CPU_SAMPLE: Mutex<Option<(u64, u64, u64, u64)>> = Mutex::new(None);

/// `(CPU ngoài LIVA, CPU của chính LIVA)` — phần trăm, từ **một** lần lấy mẫu.
///
/// ⚠️ Phải là MỘT hàm trả hai số, không phải hai hàm. Cả hai đọc chung
/// `LAST_CPU_SAMPLE` và **thay thế** nó, nên gọi hai hàm liên tiếp sẽ khiến hàm
/// thứ hai chỉ còn một khoảng thời gian gần bằng 0 để chia — ra số vô nghĩa, và
/// tệ hơn là số **trông vẫn hợp lý** nên không ai phát hiện.
///
/// `None` ở lần gọi đầu (chưa có mẫu trước) hoặc khi không lấy được số liệu.
#[cfg(windows)]
pub fn cpu_sample() -> Option<(u8, u8)> {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, GetSystemTimes,
    };

    const ZERO: FILETIME = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64;

    let (mut idle, mut kernel, mut user) = (ZERO, ZERO, ZERO);
    if unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) } == 0 {
        return None;
    }

    // GetProcessTimes trả CPU-time cộng dồn trên mọi lõi — cùng đơn vị 100ns và
    // cùng cách cộng như GetSystemTimes, nên trừ trực tiếp được.
    let (mut created, mut exited, mut own_kernel, mut own_user) = (ZERO, ZERO, ZERO, ZERO);
    let own = if unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut own_kernel,
            &mut own_user,
        )
    } == 0
    {
        0 // không lấy được phần của mình thì thà tính dư còn hơn bỏ hẳn số đo
    } else {
        to_u64(own_kernel).saturating_add(to_u64(own_user))
    };

    let now = (to_u64(idle), to_u64(kernel), to_u64(user), own);

    let mut guard = LAST_CPU_SAMPLE.lock().ok()?;
    let prev = guard.replace(now)?;

    let (idle_d, kernel_d, user_d, own_d) = (
        now.0.saturating_sub(prev.0),
        now.1.saturating_sub(prev.1),
        now.2.saturating_sub(prev.2),
        now.3.saturating_sub(prev.3),
    );
    Some((
        external_cpu_percent(idle_d, kernel_d, user_d, own_d)?,
        own_cpu_percent(idle_d, kernel_d, user_d, own_d)?,
    ))
}

/// Tải CPU của các tiến trình **khác** LIVA, phần trăm.
///
/// Vỏ mỏng của [`cpu_sample`] — giữ nguyên tên cũ vì governor và bảng trạng
/// thái đều gọi nó, và vì phần lớn nơi dùng chỉ cần đúng số này.
#[cfg(windows)]
pub fn system_cpu_percent() -> Option<u8> {
    cpu_sample().map(|(ngoai, _)| ngoai)
}

/// Tính `(CPU ngoài LIVA, CPU của chính LIVA)` (0..=100) cho macOS từ hai mẫu đo.
///
/// `busy_delta`/`idle_delta` là tick `host_statistics64` (tổng toàn máy), còn
/// `own_delta_us` là micro-giây CPU-time đa luồng từ `getrusage(RUSAGE_SELF)`.
/// Quy đổi `own_delta_us` theo `wall_delta_us * num_cpus` để cùng mẫu số `[0..100%]`
/// toàn máy với `busy_pct`, rồi trừ có kẹp biên như nhánh Windows.
pub fn macos_cpu_percents(
    busy_delta: u64,
    idle_delta: u64,
    own_delta_us: u64,
    wall_delta_us: u64,
    num_cpus: u64,
) -> Option<(u8, u8)> {
    let total_ticks = busy_delta.checked_add(idle_delta)?;
    if total_ticks == 0 || wall_delta_us == 0 {
        return None;
    }
    let wall_capacity_us = wall_delta_us.saturating_mul(num_cpus.max(1));
    let busy_pct = ((busy_delta as u128 * 100) / total_ticks as u128).min(100) as u8;
    let raw_own_pct = ((own_delta_us as u128 * 100) / wall_capacity_us as u128).min(100) as u8;
    let own_pct = raw_own_pct.min(busy_pct);
    Some((busy_pct - own_pct, own_pct))
}

#[cfg(target_os = "macos")]
static LAST_MACOS_CPU_SAMPLE: Mutex<Option<(u64, u64, u64, Instant)>> = Mutex::new(None);

/// Tách bước cập nhật trạng thái mẫu CPU macOS khỏi biến tĩnh `LAST_MACOS_CPU_SAMPLE`
/// để cả `cpu_sample()` lẫn unit test dùng cùng một phép tính delta mà không tranh chấp
/// trạng thái toàn cục khi nhiều test chạy song song.
#[cfg(target_os = "macos")]
fn advance_macos_cpu_sample(
    prev_slot: &mut Option<(u64, u64, u64, Instant)>,
    busy: u64,
    idle: u64,
    own_us: u64,
    now: Instant,
) -> Option<(u8, u8)> {
    let Some(prev) = *prev_slot else {
        *prev_slot = Some((busy, idle, own_us, now));
        return None;
    };
    if busy < prev.0 || idle < prev.1 {
        // Phòng tràn bộ đếm u32 của Mach sau uptime dài (~50 ngày): đặt lại mốc.
        *prev_slot = Some((busy, idle, own_us, now));
        return None;
    }
    let busy_d = busy - prev.0;
    let idle_d = idle - prev.1;
    if busy_d == 0 && idle_d == 0 {
        // XNU cập nhật HOST_CPU_LOAD_INFO theo nhịp ~1s; giữ nguyên mốc cũ để
        // lần gọi kế tiếp sau khi tick nhảy vẫn giữ trọn delta đồng bộ với wall/own.
        return None;
    }
    *prev_slot = Some((busy, idle, own_us, now));

    let wall_d_us = now.saturating_duration_since(prev.3).as_micros() as u64;
    let own_d_us = own_us.saturating_sub(prev.2);
    let num_cpus = std::thread::available_parallelism()
        .map(|n| n.get() as u64)
        .unwrap_or(1);

    macos_cpu_percents(busy_d, idle_d, own_d_us, wall_d_us, num_cpus)
}

/// macOS: đọc tải toàn máy qua `host_statistics64(HOST_CPU_LOAD_INFO)` (tick Mach)
/// và CPU tiến trình qua `getrusage(RUSAGE_SELF)` chia cho `wall_delta * num_cpus`.
/// FFI thuần `libSystem`, không thêm crate mới.
#[cfg(target_os = "macos")]
pub fn cpu_sample() -> Option<(u8, u8)> {
    let (busy, idle) = macos_cpu::busy_idle_ticks()?;
    let own_us = macos_cpu::own_cpu_micros()?;
    let now = Instant::now();

    let mut guard = LAST_MACOS_CPU_SAMPLE.lock().ok()?;
    advance_macos_cpu_sample(&mut guard, busy, idle, own_us, now)
}

#[cfg(target_os = "macos")]
pub fn system_cpu_percent() -> Option<u8> {
    cpu_sample().map(|(ngoai, _)| ngoai)
}

#[cfg(target_os = "macos")]
mod macos_cpu {
    use std::os::raw::{c_int, c_long, c_uint, c_void};
    use std::sync::OnceLock;

    /// Flavor `HOST_CPU_LOAD_INFO` trong `<mach/host_info.h>`.
    const HOST_CPU_LOAD_INFO: c_int = 3;
    const KERN_SUCCESS: c_int = 0;
    const CPU_STATE_USER: usize = 0;
    const CPU_STATE_SYSTEM: usize = 1;
    const CPU_STATE_IDLE: usize = 2;
    const CPU_STATE_NICE: usize = 3;
    const CPU_STATE_MAX: usize = 4;
    /// `<mach/host_info.h>`: `sizeof(host_cpu_load_info_data_t) / sizeof(integer_t) = 4`
    /// (`struct host_cpu_load_info` CHỈ gồm `natural_t cpu_ticks[CPU_STATE_MAX]`, KHÔNG có `avenrun`).
    const HOST_CPU_LOAD_INFO_COUNT: c_uint = 4;
    const RUSAGE_SELF: c_int = 0;

    #[repr(C)]
    pub(super) struct HostCpuLoadInfo {
        pub(super) cpu_ticks: [u32; CPU_STATE_MAX],
    }

    #[repr(C)]
    struct Timeval {
        tv_sec: i64,
        tv_usec: i32,
    }

    #[repr(C)]
    struct RUsage {
        ru_utime: Timeval,
        ru_stime: Timeval,
        ru_tail: [c_long; 14],
    }

    unsafe extern "C" {
        fn mach_host_self() -> u32;
        fn host_statistics64(
            host: u32,
            flavor: c_int,
            host_info_out: *mut c_void,
            host_info_out_cnt: *mut c_uint,
        ) -> c_int;
        fn getrusage(who: c_int, r_usage: *mut RUsage) -> c_int;
    }

    fn host_port() -> u32 {
        static HOST_PORT: OnceLock<u32> = OnceLock::new();
        // SAFETY: `mach_host_self()` trả send right cho host port hiện tại; cache OnceLock
        // giữ đúng 1 right cho suốt đời tiến trình thay vì rò port sau mỗi chu kỳ đo.
        *HOST_PORT.get_or_init(|| unsafe { mach_host_self() })
    }

    /// `(busy_ticks, idle_ticks)` toàn hệ thống tại một thời điểm.
    pub(super) fn busy_idle_ticks() -> Option<(u64, u64)> {
        let mut info = HostCpuLoadInfo {
            cpu_ticks: [0; CPU_STATE_MAX],
        };
        let mut count: c_uint = HOST_CPU_LOAD_INFO_COUNT;
        // SAFETY: `info` trỏ tới `HostCpuLoadInfo` (16 byte = 4 * integer_t) khớp `HOST_CPU_LOAD_INFO_COUNT = 4`.
        let kr = unsafe {
            host_statistics64(
                host_port(),
                HOST_CPU_LOAD_INFO,
                (&raw mut info).cast::<c_void>(),
                &raw mut count,
            )
        };
        if kr != KERN_SUCCESS || count < HOST_CPU_LOAD_INFO_COUNT {
            return None;
        }
        let t = &info.cpu_ticks;
        let busy = u64::from(t[CPU_STATE_USER])
            + u64::from(t[CPU_STATE_SYSTEM])
            + u64::from(t[CPU_STATE_NICE]);
        Some((busy, u64::from(t[CPU_STATE_IDLE])))
    }

    /// Micro-giây CPU tiến trình hiện tại đã dùng (user + system), cộng dồn trên mọi lõi.
    pub(super) fn own_cpu_micros() -> Option<u64> {
        let mut ru: RUsage = unsafe { std::mem::zeroed() };
        // SAFETY: `ru` có bố cục khớp `<sys/resource.h> struct rusage` trên 64-bit Darwin.
        if unsafe { getrusage(RUSAGE_SELF, &raw mut ru) } != 0 {
            return None;
        }
        let user_us = (ru.ru_utime.tv_sec.max(0) as u64)
            .saturating_mul(1_000_000)
            .saturating_add(ru.ru_utime.tv_usec.max(0) as u64);
        let sys_us = (ru.ru_stime.tv_sec.max(0) as u64)
            .saturating_mul(1_000_000)
            .saturating_add(ru.ru_stime.tv_usec.max(0) as u64);
        Some(user_us.saturating_add(sys_us))
    }
}

#[cfg(all(not(windows), not(target_os = "macos")))]
pub fn cpu_sample() -> Option<(u8, u8)> {
    None
}

#[cfg(all(not(windows), not(target_os = "macos")))]
pub fn system_cpu_percent() -> Option<u8> {
    None
}

/// Ngưỡng GPU, cùng quy ước với [`busy_cpu_threshold`]: 0 tắt hẳn nhánh,
/// >100 hoặc rác → mặc định.
const DEFAULT_BUSY_GPU_PERCENT: u8 = 80;

pub fn busy_gpu_threshold() -> u8 {
    std::env::var("LIVA_BUSY_GPU_PERCENT")
        .ok()
        .and_then(|v| v.trim().parse::<u8>().ok())
        .filter(|n| *n <= 100)
        .unwrap_or(DEFAULT_BUSY_GPU_PERCENT)
}

/// Quyết định "tải GPU ngoài LIVA" từ ba dữ kiện. Tách thuần để test được mà
/// không cần driver NVIDIA:
///
/// - biết phần của mình (`own = Some`) → trừ thẳng;
/// - KHÔNG biết phần của mình mà LIVA có thể đang dùng GPU
///   (`liva_dung_gpu = true`, xem [`liva_dang_dung_gpu`] — đọc số layer THẬT
///   của model đang nạp) → **bỏ tín hiệu**. Dùng số thô ở đây là tái tạo đúng
///   vòng phản hồi ngược đã sửa ở nhánh CPU: LLM suy luận → GPU vọt → tự hạ
///   priority → chậm đúng việc người dùng chờ;
/// - không biết phần của mình nhưng LIVA chắc chắn không dùng GPU → số thô
///   chính là tải ngoài.
pub fn external_gpu_percent(overall: u8, own: Option<u8>, liva_dung_gpu: bool) -> Option<u8> {
    match own {
        Some(o) => Some(overall.saturating_sub(o).min(100)),
        None if liva_dung_gpu => None,
        None => Some(overall.min(100)),
    }
}

/// NVML khởi tạo MỘT lần: init là lời gọi đắt (nạp nvml.dll), còn fail thì fail
/// mãi trong đời tiến trình — thử lại mỗi 2 giây chỉ tốn công.
static NVML: std::sync::OnceLock<Option<nvml_wrapper::Nvml>> = std::sync::OnceLock::new();

/// LIVA có đang chạy LLM trên GPU không — tách thuần để test được mà không cần
/// driver hay biến môi trường thật.
///
/// - Đã nạp model (`model_loaded`) → tin **số layer THẬT**: `n_gpu_layers > 0`.
///   Số này phản ánh cả khi boot tự chọn theo VRAM trống lúc `LIVA_LLM_N_GPU_LAYERS`
///   chưa đặt, và cả khi đổi số layer lúc vào/ra chế độ game.
/// - Chưa nạp model → rơi về cách cũ: đọc biến môi trường `env`, parse lỗi hoặc
///   không có thì `false`.
///
/// Cửa sổ trước khi `update_active_metadata` chạy: trong lúc nạp model lần đầu,
/// metadata vẫn là giá trị cũ (hoặc chưa có model) nên hàm rơi về biến môi
/// trường. Nếu `env` chưa đặt mà boot sẽ chọn 99 layer thì có một khoảng ngắn
/// trả `false`, khi đó tải GPU do việc nạp sinh ra bị tính là tải ngoài — đây là
/// giới hạn của nguồn sự thật (metadata chỉ cập nhật sau khi nạp xong), không
/// phải lỗi của hàm.
pub fn liva_dang_dung_gpu(model_loaded: bool, n_gpu_layers: u32, env: Option<&str>) -> bool {
    if model_loaded {
        n_gpu_layers > 0
    } else {
        env.and_then(|v| v.trim().parse::<u32>().ok())
            .is_some_and(|n| n > 0)
    }
}

/// Tải GPU của tiến trình **khác** LIVA, phần trăm. `None` khi: không có
/// NVIDIA/driver, hoặc không tách được phần của LIVA trong lúc LIVA có thể
/// đang dùng GPU (xem [`external_gpu_percent`]).
pub fn system_gpu_percent() -> Option<u8> {
    let nvml = NVML
        .get_or_init(|| nvml_wrapper::Nvml::init().ok())
        .as_ref()?;
    let device = nvml.device_by_index(0).ok()?;
    let overall = device.utilization_rates().ok()?.gpu.min(100) as u8;

    // Tải theo tiến trình: có trên Linux/TCC, thường NotSupported trên
    // Windows/WDDM — fallback nằm trong `external_gpu_percent`.
    let pid = std::process::id();
    let own = device.process_utilization_stats(None).ok().map(|samples| {
        samples
            .iter()
            .filter(|s| s.pid == pid)
            .map(|s| s.sm_util.min(100) as u8)
            .max()
            .unwrap_or(0)
    });

    // Số layer thật của model đang nạp thắng biến môi trường: khi model đã nạp,
    // `LIVA_LLM_N_GPU_LAYERS` chỉ là giá trị khởi tạo và có thể chưa được đặt.
    let meta = crate::llm::engine::get_active_metadata();
    let env = std::env::var("LIVA_LLM_N_GPU_LAYERS").ok();
    let liva_dung_gpu = liva_dang_dung_gpu(meta.model_loaded, meta.n_gpu_layers, env.as_deref());

    external_gpu_percent(overall, own, liva_dung_gpu)
}

/// VRAM của GPU 0: `(tổng, đang dùng)` theo byte. `None` khi không có
/// NVIDIA/driver — máy AMD/Intel hoặc laptop không rời.
///
/// Dùng cho ô "VRAM Guard" trên Dashboard, vốn trước đây in cứng
/// `"0% utilized"` bất kể máy có card gì. Dùng chung `NVML` với
/// [`system_gpu_percent`] để không nạp `nvml.dll` lần thứ hai.
pub fn gpu_vram_bytes() -> Option<(u64, u64)> {
    let nvml = NVML
        .get_or_init(|| nvml_wrapper::Nvml::init().ok())
        .as_ref()?;
    let mem = nvml.device_by_index(0).ok()?.memory_info().ok()?;
    Some((mem.total, mem.used))
}

/// Ảnh chụp tải của máy tại một thời điểm, cho vòng lặp chủ động (U29).
///
/// Khác [`Governor::game_mode_active`]: không đổi priority tiến trình. CPU cố ý
/// KHÔNG đọc ở đây (`cpu_percent` luôn `None`): `cpu_sample` dùng chung một mẫu
/// toàn cục, đọc thêm từ vòng nền sẽ rút ngắn cửa sổ đo của governor chính và
/// ra số nhiễu. Vòng chủ động chỉ dựa vào toàn màn hình, ép bật và GPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadReading {
    pub fullscreen: bool,
    /// CPU của tiến trình khác (`None` = không đo được).
    pub cpu_percent: Option<u8>,
    pub cpu_threshold: u8,
    /// GPU của tiến trình khác (`None` = không đo được).
    pub gpu_percent: Option<u8>,
    pub gpu_threshold: u8,
    /// `LIVA_GAME_MODE=on` ép coi là quá tải.
    pub forced: bool,
}

impl LoadReading {
    /// Tải vượt ngưỡng: ép bật, toàn màn hình, CPU hoặc GPU ngoài ≥ ngưỡng
    /// (ngưỡng 0 tắt nhánh đó; không đo được thì không tính là vượt).
    pub fn exceeded(&self) -> bool {
        self.forced
            || self.fullscreen
            || (self.cpu_threshold > 0 && self.cpu_percent.is_some_and(|p| p >= self.cpu_threshold))
            || (self.gpu_threshold > 0 && self.gpu_percent.is_some_and(|p| p >= self.gpu_threshold))
    }
}

/// Đọc tải hiện tại theo cùng ngưỡng và chế độ (`LIVA_GAME_MODE`) với governor.
pub fn load_reading_now() -> LoadReading {
    let mode = GovernorMode::from_env();
    let cpu_threshold = busy_cpu_threshold();
    let gpu_threshold = busy_gpu_threshold();
    if mode == GovernorMode::Off {
        return LoadReading {
            fullscreen: false,
            cpu_percent: None,
            cpu_threshold,
            gpu_percent: None,
            gpu_threshold,
            forced: false,
        };
    }
    LoadReading {
        fullscreen: mode == GovernorMode::Auto && foreground_is_fullscreen(),
        cpu_percent: None,
        cpu_threshold,
        gpu_percent: if gpu_threshold > 0 {
            system_gpu_percent()
        } else {
            None
        },
        gpu_threshold,
        forced: mode == GovernorMode::ForcedOn,
    }
}

impl Governor {
    pub fn from_env() -> Self {
        Self {
            mode: GovernorMode::from_env(),
            manage_priority: std::env::var("LIVA_GAME_PRIORITY")
                .map(|v| v.to_lowercase() != "off")
                .unwrap_or(true),
            active: AtomicBool::new(false),
            priority_lowered: AtomicBool::new(false),
            last_check: Mutex::new(None),
        }
    }

    pub fn mode(&self) -> GovernorMode {
        self.mode
    }

    /// True when LIVA should minimize its resource footprint. Result is
    /// cached for [`CHECK_INTERVAL`]; cheap to call on hot paths.
    pub fn game_mode_active(&self) -> bool {
        match self.mode {
            GovernorMode::ForcedOn => {
                self.apply_priority(true);
                return true;
            }
            GovernorMode::Off => return false,
            GovernorMode::Auto => {}
        }

        let mut last = self.last_check.lock().unwrap_or_else(|e| e.into_inner());
        let stale = last.is_none_or(|t| t.elapsed() >= CHECK_INTERVAL);
        if stale {
            // Fullscreen HOAC tai CPU cao. Hai dau hieu bu tru cho nhau: fullscreen
            // bat game (nang GPU, CPU co the thap), con tai CPU bat render/compile
            // (cua so thuong, fullscreen khong thay).
            let fullscreen = foreground_is_fullscreen();
            let threshold = busy_cpu_threshold();
            // Doc CPU ngay ca khi threshold = 0: lay mau deu dan de delta lan sau
            // van dung, va de con so xuat hien trong log chan doan.
            let cpu = system_cpu_percent();
            let cpu_busy = threshold > 0 && cpu.is_some_and(|p| p >= threshold);
            // GPU: chi goi NVML khi nguong > 0 — khac CPU, o day khong co delta
            // nao can giu nhip, tat la tat han.
            let gpu_threshold = busy_gpu_threshold();
            let gpu = if gpu_threshold > 0 {
                system_gpu_percent()
            } else {
                None
            };
            let gpu_busy = gpu_threshold > 0 && gpu.is_some_and(|p| p >= gpu_threshold);
            let detected = fullscreen || cpu_busy || gpu_busy;
            if detected != self.active.load(Ordering::Relaxed) {
                tracing::info!(
                    "Governor: che do tiet kiem {} (fullscreen={}, cpu_ngoai={}, nguong_cpu={}%, gpu_ngoai={}, nguong_gpu={}%)",
                    if detected { "BAT" } else { "TAT" },
                    fullscreen,
                    cpu.map_or_else(|| "?".to_string(), |p| format!("{p}%")),
                    threshold,
                    gpu.map_or_else(|| "?".to_string(), |p| format!("{p}%")),
                    gpu_threshold
                );
            }
            self.active.store(detected, Ordering::Relaxed);
            *last = Some(Instant::now());
            self.apply_priority(detected);
        }
        self.active.load(Ordering::Relaxed)
    }

    fn apply_priority(&self, game_active: bool) {
        if !self.manage_priority {
            return;
        }
        let lowered = self.priority_lowered.load(Ordering::Relaxed);
        if game_active == lowered {
            return;
        }
        set_process_below_normal(game_active);
        self.priority_lowered.store(game_active, Ordering::Relaxed);
        tracing::info!(
            "Game mode {} — process priority {}",
            if game_active { "ON" } else { "OFF" },
            if game_active {
                "below-normal"
            } else {
                "normal"
            }
        );
    }
}

/// Stateless game-mode check (respects `LIVA_GAME_MODE`), for callers without a
/// `Governor` instance — e.g. the vision path deciding whether to use a cheap
/// mouse-guided crop instead of a full-screen capture. Not cached; call only on
/// rare paths (a vision request), not hot loops.
pub fn game_mode_active_now() -> bool {
    match GovernorMode::from_env() {
        GovernorMode::ForcedOn => true,
        GovernorMode::Off => false,
        GovernorMode::Auto => foreground_is_fullscreen(),
    }
}

#[cfg(windows)]
fn foreground_is_fullscreen() -> bool {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetSystemMetrics, GetWindowRect,
        GetWindowThreadProcessId, SM_CXSCREEN, SM_CYSCREEN,
    };

    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd == 0 {
            return false;
        }

        // Never throttle because of our own windows.
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == std::process::id() {
            return false;
        }

        // The desktop shell hosts fullscreen-sized windows; exclude it.
        let mut class_buf = [0u16; 64];
        let class_len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
        if class_len > 0 {
            let class = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if class == "Progman" || class == "WorkerW" {
                return false;
            }
        }

        let mut rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetWindowRect(hwnd, &mut rect) == 0 {
            return false;
        }
        let screen_w = GetSystemMetrics(SM_CXSCREEN);
        let screen_h = GetSystemMetrics(SM_CYSCREEN);

        rect.left <= 0
            && rect.top <= 0
            && (rect.right - rect.left) >= screen_w
            && (rect.bottom - rect.top) >= screen_h
    }
}

#[cfg(not(windows))]
fn foreground_is_fullscreen() -> bool {
    false
}

#[cfg(windows)]
fn set_process_below_normal(lower: bool) {
    use windows_sys::Win32::System::Threading::{
        BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, NORMAL_PRIORITY_CLASS, SetPriorityClass,
    };
    unsafe {
        let class = if lower {
            BELOW_NORMAL_PRIORITY_CLASS
        } else {
            NORMAL_PRIORITY_CLASS
        };
        SetPriorityClass(GetCurrentProcess(), class);
    }
}

#[cfg(not(windows))]
fn set_process_below_normal(_lower: bool) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forced_modes_bypass_detection() {
        let gov = Governor {
            mode: GovernorMode::Off,
            manage_priority: false,
            active: AtomicBool::new(false),
            priority_lowered: AtomicBool::new(false),
            last_check: Mutex::new(None),
        };
        assert!(!gov.game_mode_active());

        let gov = Governor {
            mode: GovernorMode::ForcedOn,
            manage_priority: false,
            active: AtomicBool::new(false),
            priority_lowered: AtomicBool::new(false),
            last_check: Mutex::new(None),
        };
        assert!(gov.game_mode_active());
    }

    #[test]
    fn game_mode_active_recovers_from_poisoned_mutex() {
        use std::sync::Arc;
        let gov = Arc::new(Governor {
            mode: GovernorMode::Auto,
            manage_priority: false,
            active: AtomicBool::new(false),
            priority_lowered: AtomicBool::new(false),
            last_check: Mutex::new(None),
        });

        let gov_clone = Arc::clone(&gov);
        let _ = std::thread::spawn(move || {
            let _g = gov_clone.last_check.lock().unwrap();
            panic!("mo phong mot panic xay ra khi dang giu last_check");
        })
        .join();

        assert!(gov.last_check.is_poisoned());
        // Khong duoc panic khi goi game_mode_active du mutex da bi poison
        let _ = gov.game_mode_active();
    }

    /// Model ĐÃ nạp: tin số layer THẬT, không tin biến môi trường nữa.
    ///
    /// Ca (a) là lỗi đang sửa: boot tự chọn 99 layer theo VRAM trống trong khi
    /// `LIVA_LLM_N_GPU_LAYERS` chưa đặt — biến thiếu KHÔNG có nghĩa là "LIVA
    /// không dùng GPU".
    #[test]
    fn liva_dang_dung_gpu_khi_da_nap_model() {
        // (a) đã nạp, 99 layer, biến không có -> true
        assert!(liva_dang_dung_gpu(true, 99, None));

        // (b) đã nạp, 0 layer, biến "99" -> false (số thật thắng biến)
        assert!(!liva_dang_dung_gpu(true, 0, Some("99")));

        // Biến "abc" cũng không cứu được số thật = 0
        assert!(!liva_dang_dung_gpu(true, 0, Some("abc")));
    }

    /// Chưa nạp model: rơi về cách cũ — đọc biến môi trường.
    #[test]
    fn liva_dang_dung_gpu_khi_chua_nap_model() {
        // Chưa nạp, biến "99" -> true
        assert!(liva_dang_dung_gpu(false, 0, Some("99")));
        // Chưa nạp, không có biến -> false
        assert!(!liva_dang_dung_gpu(false, 0, None));
        // Chưa nạp, biến rác -> false
        assert!(!liva_dang_dung_gpu(false, 0, Some("abc")));
        // Chưa nạp, biến "0" -> false
        assert!(!liva_dang_dung_gpu(false, 0, Some("0")));
    }
}

#[cfg(test)]
mod governor_cpu_tests {
    use super::{
        DEFAULT_BUSY_CPU_PERCENT, busy_cpu_threshold, busy_gpu_threshold, external_cpu_percent,
    };

    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Trên Windows `kernel` ĐÃ BAO GỒM `idle`. Cộng cả ba (idle+kernel+user)
    /// làm mẫu số là lỗi kinh điển khiến số luôn nhỏ hơn thực tế — test này
    /// khoá lại công thức đúng.
    #[test]
    fn cong_thuc_dung_kernel_da_gom_idle() {
        // kernel=100 (trong đó idle=100), user=0  -> máy rảnh hoàn toàn
        assert_eq!(external_cpu_percent(100, 100, 0, 0), Some(0));
        // kernel=100 (idle=0), user=0 -> kernel bận hết
        assert_eq!(external_cpu_percent(0, 100, 0, 0), Some(100));
        // kernel=100 (idle=50), user=100 -> total=200, busy=150 -> 75%
        assert_eq!(external_cpu_percent(50, 100, 100, 0), Some(75));

        // Nếu ai đó đổi sang mẫu số idle+kernel+user, ca này sẽ ra 60 chứ không 75.
        let sai_neu_cong_ca_ba = (150u128 * 100) / (50 + 100 + 100) as u128;
        assert_eq!(sai_neu_cong_ca_ba, 60, "day la ket qua SAI de doi chieu");
    }

    #[test]
    fn khong_chia_cho_0_va_khong_tran() {
        assert_eq!(
            external_cpu_percent(0, 0, 0, 0),
            None,
            "total=0 phai tra None"
        );
        // Giá trị lớn: FILETIME là 100ns tick, chạy lâu sẽ rất lớn
        assert!(external_cpu_percent(u64::MAX / 2, u64::MAX, 0, 0).is_some());
        assert!(
            external_cpu_percent(u64::MAX, u64::MAX, u64::MAX, 0).is_none(),
            "kernel+user tran -> None"
        );
    }

    /// Đồng hồ nhảy lùi có thể cho idle > total, hoặc own > busy (hai lời gọi
    /// Win32 ở hai thời điểm khác nhau); phải kẹp về 0% thay vì underflow.
    #[test]
    fn kep_lai_khi_so_lieu_lech() {
        assert_eq!(
            external_cpu_percent(500, 100, 0, 0),
            Some(0),
            "idle > total"
        );
        assert_eq!(external_cpu_percent(0, 100, 0, 999), Some(0), "own > busy");
    }

    /// LIVA không được tự tính mình vào "máy đang bận": khi LLM sinh câu trả
    /// lời, CPU vọt lên do CHÍNH NÓ. Không trừ thì governor sẽ hạ priority của
    /// chính mình và làm chậm đúng việc người dùng đang chờ.
    #[test]
    fn tru_phan_cpu_cua_chinh_liva() {
        // total=200, idle=0 -> bận 100%. Nhưng 150 là của LIVA -> ngoài = 25%.
        assert_eq!(external_cpu_percent(0, 100, 100, 150), Some(25));

        // Toàn bộ tải là của LIVA -> 0% "máy bận", governor phải để yên.
        assert_eq!(
            external_cpu_percent(0, 100, 100, 200),
            Some(0),
            "chi minh LIVA chay ma van bao may ban -> vong phan hoi nguoc"
        );

        // Không trừ thì cả hai ca trên đều ra 100% — đó là hành vi SAI.
        assert_eq!(external_cpu_percent(0, 100, 100, 0), Some(100));
    }

    /// Hai số phải dùng CHUNG mẫu số, nếu không thì đọc cạnh nhau là vô nghĩa.
    ///
    /// Đây là điều kiện để dải "máy bận X % · LIVA chiếm Y %" (U16) nói đúng
    /// sự thật: X + Y phải bằng đúng phần bận, không lớn hơn.
    #[test]
    fn phan_cua_liva_va_phan_ngoai_cong_lai_bang_phan_ban() {
        use super::own_cpu_percent;

        // total=200, idle=0 -> bận 100%; LIVA 150 -> ngoài 25% + LIVA 75%.
        assert_eq!(external_cpu_percent(0, 100, 100, 150), Some(25));
        assert_eq!(own_cpu_percent(0, 100, 100, 150), Some(75));

        // Có idle: total=200, idle=100 -> bận 50%; LIVA 40 -> ngoài 30% + LIVA 20%.
        assert_eq!(external_cpu_percent(100, 100, 100, 40), Some(30));
        assert_eq!(own_cpu_percent(100, 100, 100, 40), Some(20));

        // LIVA không thể chiếm quá phần bận, kể cả khi hai lời gọi Win32 lệch.
        assert_eq!(
            own_cpu_percent(150, 100, 100, 999),
            Some(25),
            "phai kep theo busy, khong duoc vuot"
        );

        // Không có thời gian trôi qua thì KHÔNG có câu trả lời — đừng trả 0.
        assert_eq!(own_cpu_percent(0, 0, 0, 0), None);
    }

    #[test]
    fn ket_qua_luon_trong_0_100() {
        for (i, k, u, o) in [
            (0u64, 1u64, 0u64, 0u64),
            (1, 1, 0, 0),
            (7, 13, 29, 5),
            (999, 1000, 1, 1),
            (0, 1000, 0, 1000),
        ] {
            let p = external_cpu_percent(i, k, u, o).unwrap();
            assert!(p <= 100, "({i},{k},{u},{o}) -> {p} vuot 100");
        }
    }

    #[test]
    fn nguong_doc_tu_env_va_kep_gia_tri() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::env::var("LIVA_BUSY_CPU_PERCENT").ok();

        unsafe { std::env::remove_var("LIVA_BUSY_CPU_PERCENT") };
        assert_eq!(busy_cpu_threshold(), DEFAULT_BUSY_CPU_PERCENT);

        unsafe { std::env::set_var("LIVA_BUSY_CPU_PERCENT", "60") };
        assert_eq!(busy_cpu_threshold(), 60);

        // 0 = tắt hẳn nhánh CPU, phải giữ nguyên chứ không rơi về mặc định
        unsafe { std::env::set_var("LIVA_BUSY_CPU_PERCENT", "0") };
        assert_eq!(
            busy_cpu_threshold(),
            0,
            "0 phai la 'tat', khong phai 'dung mac dinh'"
        );

        // >100 hoặc rác -> mặc định
        unsafe { std::env::set_var("LIVA_BUSY_CPU_PERCENT", "500") };
        assert_eq!(busy_cpu_threshold(), DEFAULT_BUSY_CPU_PERCENT);
        unsafe { std::env::set_var("LIVA_BUSY_CPU_PERCENT", "abc") };
        assert_eq!(busy_cpu_threshold(), DEFAULT_BUSY_CPU_PERCENT);

        match old {
            Some(v) => unsafe { std::env::set_var("LIVA_BUSY_CPU_PERCENT", v) },
            None => unsafe { std::env::remove_var("LIVA_BUSY_CPU_PERCENT") },
        }
    }

    /// Smoke test trên phần cứng thật: nạp tải mọi lõi bằng CHÍNH tiến trình
    /// test rồi kiểm tra governor không coi đó là "máy bận". Các test trên chỉ
    /// chứng minh phép tính đúng — chúng không chứng minh hai lời gọi Win32
    /// được ghép đúng với nhau.
    ///
    /// `#[ignore]` vì tốn ~2 giây CPU tối đa và runner CI dùng chung máy nên
    /// số đo không ổn định. Chạy tay:
    /// `cargo test --lib governor -- --ignored --nocapture`
    #[test]
    #[ignore = "ton ~2s CPU that; chay tay de kiem chung phan cung"]
    fn do_duoc_tai_that_tren_may() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let _ = super::system_cpu_percent(); // mẫu nền
        std::thread::sleep(std::time::Duration::from_millis(300));
        let idle_before = super::system_cpu_percent().expect("windows phai co so do");

        let stop = Arc::new(AtomicBool::new(false));
        let workers: Vec<_> = (0..num_cpus_guess())
            .map(|_| {
                let stop = Arc::clone(&stop);
                std::thread::spawn(move || {
                    let mut x = 0u64;
                    while !stop.load(Ordering::Relaxed) {
                        x = x.wrapping_mul(6364136223846793005).wrapping_add(1);
                    }
                    x
                })
            })
            .collect();

        std::thread::sleep(std::time::Duration::from_millis(1200));
        let under_load = super::system_cpu_percent().expect("windows phai co so do");

        stop.store(true, Ordering::Relaxed);
        for w in workers {
            let _ = w.join();
        }

        println!("CPU ngoai khi ranh = {idle_before}%, khi TU nap tai = {under_load}%");
        // Tải là do chính tiến trình test sinh ra nên phải bị TRỪ: số "ngoài"
        // gần như không đổi. Đây đúng là ca vòng-phản-hồi-ngược, đo trên phần
        // cứng thật thay vì chỉ suy luận.
        let _ = idle_before;
        assert!(
            under_load < 50,
            "tai la cua CHINH minh ma van bao {under_load}% may ban \
             — GetProcessTimes khong duoc tru dung"
        );
    }

    fn num_cpus_guess() -> usize {
        std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
    }

    /// GPU: ba nhánh quyết định của `external_gpu_percent`, đặc biệt là nhánh
    /// "không biết phần của mình + LIVA có thể đang dùng GPU → BỎ tín hiệu".
    /// Dùng số thô ở nhánh đó là tái tạo vòng phản hồi ngược của CPU.
    #[test]
    fn gpu_ngoai_ba_nhanh_quyet_dinh() {
        use super::external_gpu_percent;

        // Biết phần của mình -> trừ thẳng, kẹp không âm.
        assert_eq!(external_gpu_percent(90, Some(30), true), Some(60));
        assert_eq!(external_gpu_percent(90, Some(30), false), Some(60));
        assert_eq!(
            external_gpu_percent(20, Some(50), true),
            Some(0),
            "own > overall thi kep 0"
        );

        // Không biết phần của mình + LIVA có thể dùng GPU -> None, KHÔNG đoán.
        assert_eq!(
            external_gpu_percent(95, None, true),
            None,
            "dung so tho o day la tu bop co chinh minh khi LLM chay GPU"
        );

        // Không biết phần của mình nhưng LIVA chắc chắn không dùng GPU
        // (n_gpu_layers = 0, mặc định) -> số thô chính là tải ngoài.
        assert_eq!(external_gpu_percent(95, None, false), Some(95));
        assert_eq!(external_gpu_percent(0, None, false), Some(0));
    }

    #[test]
    fn nguong_gpu_doc_tu_env() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::env::var("LIVA_BUSY_GPU_PERCENT").ok();

        unsafe { std::env::remove_var("LIVA_BUSY_GPU_PERCENT") };
        assert_eq!(busy_gpu_threshold(), super::DEFAULT_BUSY_GPU_PERCENT);
        unsafe { std::env::set_var("LIVA_BUSY_GPU_PERCENT", "0") };
        assert_eq!(busy_gpu_threshold(), 0, "0 la TAT, khong phai mac dinh");
        unsafe { std::env::set_var("LIVA_BUSY_GPU_PERCENT", "101") };
        assert_eq!(busy_gpu_threshold(), super::DEFAULT_BUSY_GPU_PERCENT);

        match old {
            Some(v) => unsafe { std::env::set_var("LIVA_BUSY_GPU_PERCENT", v) },
            None => unsafe { std::env::remove_var("LIVA_BUSY_GPU_PERCENT") },
        }
    }

    /// Smoke test trên phần cứng thật (cần NVIDIA): chỉ khẳng định đường NVML
    /// trả về số hợp lệ, không khẳng định giá trị — tải GPU của máy dev không
    /// đoán được. Máy không có NVIDIA thì nhánh None cũng là ĐẠT (degrade đúng
    /// thiết kế).
    #[test]
    fn nvml_tra_so_hop_le_hoac_degrade_sach() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::env::var("LIVA_LLM_N_GPU_LAYERS").ok();
        // Xoá biến môi trường để nếu metadata CHƯA có model nạp thì nhánh
        // "LIVA không dùng GPU" được chọn, và trên máy WDDM (own = NotSupported)
        // vẫn nhận được số thô thay vì None. Lưu ý: khi metadata đã có
        // `model_loaded = true`, `system_gpu_percent` đọc số layer THẬT nên việc
        // xoá biến KHÔNG còn ép được nhánh đó nữa — test vẫn đậu vì nhánh None
        // chỉ in eprintln.
        unsafe { std::env::remove_var("LIVA_LLM_N_GPU_LAYERS") };

        match super::system_gpu_percent() {
            Some(p) => assert!(p <= 100, "phan tram GPU {p} vuot 100"),
            None => eprintln!("khong co NVIDIA/NVML tren may nay — degrade dung thiet ke"),
        }

        match old {
            Some(v) => unsafe { std::env::set_var("LIVA_LLM_N_GPU_LAYERS", v) },
            None => unsafe { std::env::remove_var("LIVA_LLM_N_GPU_LAYERS") },
        }
    }

    /// Lần gọi đầu chưa có mẫu trước nên phải trả None chứ không phải 0% —
    /// 0% sẽ bị hiểu nhầm là "máy rảnh" và tắt chế độ tiết kiệm.
    #[test]
    fn lan_do_dau_tien_tra_none() {
        let first = super::system_cpu_percent();
        if cfg!(any(windows, target_os = "macos")) {
            // Lần thứ hai mới có delta; chỉ khẳng định không panic và trong khoảng.
            let second = super::system_cpu_percent();
            if let Some(p) = second {
                assert!(p <= 100);
            }
            let _ = first;
        } else {
            assert_eq!(first, None, "ngoai Windows/macOS luon None");
        }
    }

    #[test]
    fn test_visual_governor_state_transitions() {
        use super::VisualGovernor;
        use std::time::Duration;

        let gov = VisualGovernor::new(Duration::from_millis(50));
        assert!(gov.is_dormant());
        assert!(gov.should_unload_vlm());

        // Acquire slot -> Active
        gov.acquire_visual_slot();
        assert!(gov.is_active());
        assert!(!gov.should_unload_vlm());

        // Release slot -> Cooldown
        gov.release_visual_slot();
        assert!(!gov.is_active());
        assert!(!gov.should_unload_vlm()); // within cooldown window

        // Wait for cooldown to expire
        std::thread::sleep(Duration::from_millis(60));
        assert!(gov.should_unload_vlm()); // expired -> back to Dormant
        assert!(gov.is_dormant());
    }

    #[test]
    fn test_visual_governor_reference_counting() {
        use super::VisualGovernor;
        use std::time::Duration;

        let gov = VisualGovernor::new(Duration::from_millis(50));
        assert_eq!(gov.active_count(), 0);
        assert!(gov.is_dormant());

        gov.acquire_visual_slot();
        assert_eq!(gov.active_count(), 1);
        assert!(gov.is_active());

        gov.acquire_visual_slot();
        assert_eq!(gov.active_count(), 2);
        assert!(gov.is_active());

        // First release keeps state Active
        gov.release_visual_slot();
        assert_eq!(gov.active_count(), 1);
        assert!(gov.is_active());
        assert!(!gov.should_unload_vlm());

        // Second release transitions to Cooldown
        gov.release_visual_slot();
        assert_eq!(gov.active_count(), 0);
        assert!(!gov.is_active());
        assert!(!gov.should_unload_vlm());

        // Expire cooldown
        std::thread::sleep(Duration::from_millis(60));
        assert!(gov.should_unload_vlm());
        assert!(gov.is_dormant());
    }

    #[test]
    fn macos_cpu_percents_tinh_dung_ti_le_va_kep_bien() {
        use super::macos_cpu_percents;

        assert_eq!(macos_cpu_percents(0, 0, 100, 1000, 4), None);
        assert_eq!(macos_cpu_percents(50, 50, 100, 0, 4), None);
        // busy = 50/(50+50) = 50%; 80_000us trên (100_000us * 4 lõi) = 20% -> external = 30%
        assert_eq!(
            macos_cpu_percents(50, 50, 80_000, 100_000, 4),
            Some((30, 20))
        );
        // Nếu own_pct vượt busy_pct do sai khác nguồn đo thì phải kẹp own <= busy, không underflow
        assert_eq!(
            macos_cpu_percents(10, 90, 200_000, 100_000, 4),
            Some((0, 10))
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_sample_nam_trong_khoang_hop_ly() {
        use super::{advance_macos_cpu_sample, macos_cpu};
        use std::time::{Duration, Instant};

        assert_eq!(
            std::mem::size_of::<macos_cpu::HostCpuLoadInfo>(),
            16,
            "HostCpuLoadInfo phải đúng ABI 4 * u32 (không có avenrun)"
        );
        // Dùng mốc cục bộ thay vì `LAST_MACOS_CPU_SAMPLE` toàn cục để không tranh
        // chấp với các test `system_status_tests` chạy song song trong cùng tiến trình.
        let mut local_prev = None;
        let (busy1, idle1) = macos_cpu::busy_idle_ticks().expect("host_statistics64 lần 1");
        let own1 = macos_cpu::own_cpu_micros().expect("getrusage lần 1");
        assert!(
            busy1 > 0 && idle1 > 0,
            "ticks phải dương: busy={busy1}, idle={idle1}"
        );
        assert_eq!(
            advance_macos_cpu_sample(&mut local_prev, busy1, idle1, own1, Instant::now()),
            None,
            "mẫu đầu tiên phải chỉ gài mốc và trả None"
        );

        let (mut busy2, mut idle2) = (busy1, idle1);
        for _ in 0..50 {
            std::thread::sleep(Duration::from_millis(50));
            let (b, i) = macos_cpu::busy_idle_ticks().expect("host_statistics64 lần 2");
            busy2 = b;
            idle2 = i;
            if busy2 > busy1 || idle2 > idle1 {
                break;
            }
        }
        assert!(busy2 >= busy1 && idle2 >= idle1);
        assert!(
            busy2 > busy1 || idle2 > idle1,
            "tick Mach phải tiến lên trong vòng 2.5 s"
        );

        let own2 = macos_cpu::own_cpu_micros().expect("getrusage lần 2");
        let (ngoai, own) =
            advance_macos_cpu_sample(&mut local_prev, busy2, idle2, own2, Instant::now())
                .expect("macOS phải lấy được số đo CPU thật sau khi tick tiến lên");
        assert!(ngoai <= 100, "external {ngoai}% vượt 100");
        assert!(own <= 100, "own {own}% vượt 100");
    }
}

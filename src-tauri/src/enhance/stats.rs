//! 系统监控（替代 Stats）：菜单栏显示 CPU / 内存 / 磁盘占用、网速、风扇转速
//!
//! 后台线程按间隔采样；渲染和更新菜单栏在主线程，显示内容不变时跳过。
//! 菜单栏图像为模板图（只用透明度），浅色 / 深色菜单栏由系统自动着色。
//! 图像直接生成 NSImage 设到状态栏按钮上：不经 PNG 编解码，且固定使用 sRGB 色彩空间，
//! 避免系统为每张新图各建一份颜色转换缓存（每份约 350KB）。

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{
    image::Image,
    menu::{MenuBuilder, MenuItem, MenuItemBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Wry,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatsConfig {
    pub enabled: bool,
    pub cpu: bool,
    pub memory: bool,
    pub disk: bool,
    /// 上行 / 下行网速
    pub net: bool,
    /// 风扇转速（没有风扇的机型不显示）
    pub fan: bool,
    /// 电量（没有电池的机型不显示）
    pub battery: bool,
    /// 风扇和电量只在异常时显示（风扇转起来、电量见底），平时省出一格
    pub hide_idle: bool,
    /// 刷新间隔（秒）
    pub interval: u32,
}

impl Default for StatsConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            cpu: true,
            memory: true,
            disk: true,
            net: true,
            fan: true,
            battery: true,
            hide_idle: false,
            interval: 2,
        }
    }
}

const TRAY_ID: &str = "stats";

/// 每次 apply 递增；采样线程发现代数变化即退出
static GENERATION: AtomicU64 = AtomicU64::new(0);

struct MenuItems {
    cpu: MenuItem<Wry>,
    memory: MenuItem<Wry>,
    disk: MenuItem<Wry>,
    net: MenuItem<Wry>,
    fan: MenuItem<Wry>,
    battery: MenuItem<Wry>,
    /// 上次显示的内容：菜单栏数值、各行菜单文字
    last_image: String,
    last_text: [String; 6],
}

static MENU: Mutex<Option<MenuItems>> = Mutex::new(None);

pub fn apply(app: &AppHandle, cfg: &StatsConfig) {
    let generation = GENERATION.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = app.remove_tray_by_id(TRAY_ID);
    *MENU.lock().unwrap() = None;
    if !cfg.enabled || !(cfg.cpu || cfg.memory || cfg.disk || cfg.net || cfg.fan || cfg.battery) {
        return;
    }
    if let Err(e) = create_tray(app) {
        eprintln!("[stats] 创建菜单栏图标失败: {e}");
        return;
    }
    let app = app.clone();
    let cfg = cfg.clone();
    std::thread::Builder::new()
        .name("wtools-stats".into())
        .spawn(move || run(app, cfg, generation))
        .ok();
}

fn create_tray(app: &AppHandle) -> tauri::Result<()> {
    let cpu = MenuItemBuilder::with_id("stats.cpu", "CPU").enabled(false).build(app)?;
    let memory = MenuItemBuilder::with_id("stats.memory", "内存").enabled(false).build(app)?;
    let disk = MenuItemBuilder::with_id("stats.disk", "磁盘").enabled(false).build(app)?;
    let net = MenuItemBuilder::with_id("stats.net", "网络").enabled(false).build(app)?;
    let fan = MenuItemBuilder::with_id("stats.fan", "风扇").enabled(false).build(app)?;
    let battery = MenuItemBuilder::with_id("stats.battery", "电量").enabled(false).build(app)?;
    let monitor = MenuItemBuilder::with_id("stats.monitor", "打开活动监视器").build(app)?;
    let settings = MenuItemBuilder::with_id("stats.settings", "系统增强设置…").build(app)?;
    // 这个图标常年占着菜单栏，退出入口放在手边，省得再去翻 wtools 自己那个图标
    let quit = MenuItemBuilder::with_id("stats.quit", "退出 wtools").accelerator("Cmd+Q").build(app)?;
    let menu = MenuBuilder::new(app)
        .items(&[&cpu, &memory, &disk, &net, &fan, &battery])
        .separator()
        .items(&[&monitor, &settings])
        .separator()
        .item(&quit)
        .build()?;
    TrayIconBuilder::with_id(TRAY_ID)
        .icon(Image::new_owned(vec![0; 4], 1, 1))
        .icon_as_template(true)
        .menu(&menu)
        // 左键直接打开 wtools 主页面（菜单栏上这块是最顺手的入口）；
        // 右键才弹菜单，里面有各项的详细读数和「打开活动监视器」
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                let _ = crate::window::open_settings(tray.app_handle());
            }
        })
        .on_menu_event(|app, e| match e.id().as_ref() {
            "stats.monitor" => {
                let _ = std::process::Command::new("open").args(["-b", "com.apple.ActivityMonitor"]).spawn();
            }
            "stats.settings" => {
                let _ = crate::window::open_settings(app);
            }
            "stats.quit" => app.exit(0),
            _ => {}
        })
        .build(app)?;
    *MENU.lock().unwrap() =
        Some(MenuItems { cpu, memory, disk, net, fan, battery, last_image: String::new(), last_text: Default::default() });
    Ok(())
}

#[derive(Debug, Clone, Default)]
struct Sample {
    cpu: Option<CpuUsage>,
    memory: Option<(u64, u64)>,
    disk: Option<(u64, u64)>,
    /// （下行, 上行）字节 / 秒
    net: Option<(f64, f64)>,
    /// 各风扇转速（RPM）；空表示本机没有风扇
    fans: Option<Vec<u32>>,
    /// 电池；None 表示这台机器没有电池
    battery: Option<sys::Battery>,
}

#[derive(Debug, Clone, Copy, Default)]
struct CpuUsage {
    user: f64,
    system: f64,
}

impl CpuUsage {
    fn total(&self) -> f64 {
        self.user + self.system
    }
}

/// 采样线程。
///
/// **每一项都采**，不看「显示项目」勾了什么：那个勾选管的是菜单栏上占不占一格，
/// 而右键菜单里的详细读数不受它影响——没勾磁盘就在菜单里看到「磁盘：–」是说不过去的。
/// 这些都是微秒级的系统调用（磁盘更是每分钟才读一次），按秒采不值一提。
fn run(app: AppHandle, cfg: StatsConfig, generation: u64) {
    let interval = Duration::from_secs(cfg.interval.clamp(1, 60) as u64);
    let mut prev_ticks = sys::cpu_ticks();
    let mut disk = None;
    let mut tick: u64 = 0;
    // 网卡累计字节 + 采样时刻：两次采样之间的实际间隔才是算速率的分母
    let mut prev_net: Option<(HashMap<String, (u32, u32)>, Instant)> = None;
    // SMC 连接只开一次，线程退出时自动关闭
    let smc = sys::smc::Smc::open();
    // 先显示一次（CPU 需要两次采样才有差值，首帧短暂等待）
    std::thread::sleep(Duration::from_millis(400));
    loop {
        if GENERATION.load(Ordering::SeqCst) != generation {
            return;
        }
        let mut s = Sample::default();
        {
            let now = sys::cpu_ticks();
            if let (Some(a), Some(b)) = (prev_ticks, now) {
                s.cpu = Some(sys::cpu_usage(a, b));
            }
            prev_ticks = now;
        }
        s.memory = sys::memory();
        // 磁盘占用变化很慢，每分钟读一次
        if tick % (60 / interval.as_secs()).max(1) == 0 {
            disk = sys::disk();
        }
        s.disk = disk;
        {
            let now = sys::net_counters();
            let at = Instant::now();
            if let (Some((prev, t0)), Some(cur)) = (&prev_net, &now) {
                let secs = at.duration_since(*t0).as_secs_f64().max(0.001);
                let (rx, tx) = sys::net_delta(prev, cur);
                s.net = Some((rx as f64 / secs, tx as f64 / secs));
            }
            prev_net = now.map(|n| (n, at));
        }
        s.fans = smc.as_ref().and_then(|c| c.fan_rpms());
        s.battery = sys::battery();
        tick += 1;
        let handle = app.clone();
        let c = cfg.clone();
        let _ = app.run_on_main_thread(move || update(&handle, &c, &s, generation));
        std::thread::sleep(interval);
    }
}

fn pct(used: u64, total: u64) -> f64 {
    if total == 0 { 0.0 } else { used as f64 * 100.0 / total as f64 }
}

/// 速率按 1024 进制折算成 (数值, 单位序号)。
/// **从 K 起步**：菜单栏上蹦出个「936B」既占地方又没信息量，不如统一看成 0.9K。
///
/// 进位门槛是 999.5 而不是 1024：菜单栏上不该出现四位数。真按 1024 进位的话，
/// 1000～1023K 会被 `{:.0}` 印成「1000K」，白占一个字符的宽度；
/// 这点精度换不来什么，不如直接写成 1.0M
fn scale_rate(bytes_per_sec: f64) -> (f64, usize) {
    let mut v = bytes_per_sec.max(0.0) / 1024.0;
    let mut i = 0;
    while v >= 999.5 && i < 2 {
        v /= 1024.0;
        i += 1;
    }
    (v, i)
}

/// 菜单栏用的紧凑速率：0.0K / 0.9K / 12K / 999K / 1.0M / 120M（最多三位数）
fn rate_compact(bytes_per_sec: f64) -> String {
    const U: [&str; 3] = ["K", "M", "G"];
    let (v, i) = scale_rate(bytes_per_sec);
    if v >= 10.0 { format!("{v:.0}{}", U[i]) } else { format!("{v:.1}{}", U[i]) }
}

/// 菜单里的完整速率：0.0 KB/s / 12 KB/s / 1.2 MB/s
fn rate_full(bytes_per_sec: f64) -> String {
    const U: [&str; 3] = ["KB/s", "MB/s", "GB/s"];
    let (v, i) = scale_rate(bytes_per_sec);
    if v >= 10.0 { format!("{v:.0} {}", U[i]) } else { format!("{v:.1} {}", U[i]) }
}

fn gb(bytes: u64) -> String {
    let g = bytes as f64 / 1_073_741_824.0;
    if g >= 100.0 { format!("{g:.0} GB") } else { format!("{g:.1} GB") }
}

/// 风扇转到这个转速以上才算「在干活」，值得占菜单栏一格
const FAN_BUSY_RPM: u32 = 3000;
/// 电量低于这个百分比才值得占菜单栏一格
const BATTERY_LOW_PCT: u8 = 20;

/// 把开着的指标排成菜单栏上的几格。
///
/// 两两叠成一格，上下都是数据——原来「标签在上、数值在下」等于一半面积在写死的字，
/// 五项全开要 185pt（约 7.7 个图标格子），配对之后同样的内容只要三格。
/// 光看数值分不出来的那一对（CPU / 内存都是百分比）才加行首字母。
fn columns(cfg: &StatsConfig, s: &Sample) -> Vec<render::Col> {
    use render::Col;
    let pct_of = |v: Option<(u64, u64)>| v.map(|(u, t)| format!("{:.0}%", pct(u, t)));
    let cpu = cfg.cpu.then(|| s.cpu.map(|c| format!("{:.0}%", c.total())).unwrap_or_else(|| "–".into()));
    let ram = cfg.memory.then(|| pct_of(s.memory).unwrap_or_else(|| "–".into()));

    let fan_rpm = s.fans.as_ref().and_then(|f| f.iter().max().copied());
    // 「只在异常时显示」：平时省出一格，风扇转起来 / 电量见底才冒出来
    let fan = fan_rpm.filter(|r| cfg.fan && (!cfg.hide_idle || *r >= FAN_BUSY_RPM)).map(|r| r.to_string());
    let battery = s
        .battery
        .filter(|b| cfg.battery && (!cfg.hide_idle || b.percent <= BATTERY_LOW_PCT));

    let mut cols = Vec::new();
    // 第一格：CPU / 内存。都是百分比，分不出谁是谁，所以带 C / R
    push_cell(&mut cols, [("CPU", Some(render::Mark::Tag("C")), cpu), ("RAM", Some(render::Mark::Tag("R")), ram)], "100%", None);
    // 磁盘没有天然搭档，单独一格（变化很慢，默认也可以在设置里关掉）
    if cfg.disk {
        cols.push(Col::Metric { label: "SSD", value: pct_of(s.disk).unwrap_or_else(|| "–".into()), width_ref: "100%" });
    }
    if cfg.net {
        let (down, up) = match s.net {
            Some((d, u)) => (rate_compact(d), rate_compact(u)),
            None => ("–".into(), "–".into()),
        };
        cols.push(Col::Rate { up, down });
    }
    // 第三格：电量 / 风扇。这一格不走 push_cell——叠在一起和单独占一格，
    // 电量的写法不一样（见下），分支写明白比塞进通用函数清楚
    match (battery, fan) {
        // 两行都是纯数字，右对齐之后个位严格对齐（菜单栏用的是数字等宽字体）。
        // 充不充电交给行首画出来的闪电；列宽按「四位转速 + 闪电槽」留，
        // 插拔电源时槽位照样占着，整条菜单栏不会横着抖一下
        (Some(b), Some(f)) => cols.push(Col::Pair {
            top: render::Half::new(
                b.bolt().map(|filled| render::Mark::Bolt { filled }),
                b.percent_text(),
            ),
            bottom: render::Half::plain(f),
            width_ref: "9999",
            slot: Some(render::Mark::Bolt { filled: true }),
        }),
        // 没开风扇（或这台机器没风扇）：电量独占一格，就一行，整行居中。
        // 没有邻行要对齐，百分号可以留着；状态照样是行首那个画出来的闪电——
        // 这里原来用的是 `87⚡` 这种写法，而 ⚡ 在 macOS 上会落到彩色表情字体，
        // 菜单栏里冒出一个黄色大闪电，基线也对不上
        (Some(b), None) => cols.push(Col::Single {
            mark: b.bolt().map(|filled| render::Mark::Bolt { filled }),
            slot: Some(render::Mark::Bolt { filled: true }),
            value: format!("{}%", b.percent),
            width_ref: "100%",
        }),
        (None, Some(f)) => cols.push(Col::Metric { label: "FAN", value: f, width_ref: "9999" }),
        (None, None) => {}
    }
    cols
}

/// 两个半格合成一格；只有一个时退回「标签在上、数值在下」，不留空洞
fn push_cell(
    cols: &mut Vec<render::Col>,
    halves: [(&'static str, Option<render::Mark>, Option<String>); 2],
    width_ref: &'static str,
    slot: Option<render::Mark>,
) {
    use render::{Col, Half};
    let [(top_label, top_mark, top), (bottom_label, bottom_mark, bottom)] = halves;
    match (top, bottom) {
        (Some(t), Some(b)) => cols.push(Col::Pair {
            top: Half::new(top_mark, t),
            bottom: Half::new(bottom_mark, b),
            width_ref,
            slot,
        }),
        (Some(v), None) => cols.push(Col::Metric { label: top_label, value: v, width_ref }),
        (None, Some(v)) => cols.push(Col::Metric { label: bottom_label, value: v, width_ref }),
        (None, None) => {}
    }
}

/// 右键菜单里那几行详细读数。
///
/// 菜单里有什么**和「显示项目」勾了什么无关**：那个勾选管的是菜单栏上占不占一格
/// （那儿寸土寸金），菜单里没有地方可省，能给的就都给全。所以采样是无条件做的，见 [`run`]。
fn menu_texts(s: &Sample) -> [String; 6] {
    [
    match s.cpu {
        Some(c) => format!("CPU：{:.0}%（用户 {:.0}% · 系统 {:.0}%）", c.total(), c.user, c.system),
        None => "CPU：–".into(),
    },
    match s.memory {
        Some((u, t)) => format!("内存：{} / {}（{:.0}%）", gb(u), gb(t), pct(u, t)),
        None => "内存：–".into(),
    },
    match s.disk {
        // 「还剩多少」才是想知道的那个数，放最前面；用了多少、一共多大放括号里
        Some((u, t)) => format!("磁盘：剩余 {}（已用 {} / {}）", gb(t.saturating_sub(u)), gb(u), gb(t)),
        None => "磁盘：–".into(),
    },
    match s.net {
        Some((d, u)) => format!("网络：↓ {} · ↑ {}", rate_full(d), rate_full(u)),
        None => "网络：–".into(),
    },
    match s.fans.as_deref() {
        Some([]) => "风扇：本机没有风扇".into(),
        Some(f) => format!(
            "风扇：{}",
            f.iter()
                .enumerate()
                .map(|(i, r)| if *r == 0 {
                    format!("风扇 {} 已停转", i + 1)
                } else {
                    format!("风扇 {} {r} RPM", i + 1)
                })
                .collect::<Vec<_>>()
                .join(" · ")
        ),
        None => "风扇：–".into(),
    },
    match s.battery {
        Some(b) => format!("电量：{}", b.full()),
        None => "电量：本机没有电池".into(),
    },
    ]
}

/// 主线程：重绘菜单栏图像、更新菜单里的详细信息（只更新变化的部分）
fn update(app: &AppHandle, cfg: &StatsConfig, s: &Sample, generation: u64) {
    if GENERATION.load(Ordering::SeqCst) != generation {
        return;
    }
    let Some(tray) = app.tray_by_id(TRAY_ID) else { return };
    let cols = columns(cfg, s);
    let texts = menu_texts(s);
    let mut guard = MENU.lock().unwrap();
    let Some(m) = guard.as_mut() else { return };
    let key = cols.iter().map(render::Col::key).collect::<Vec<_>>().join("|");
    if m.last_image != key {
        m.last_image = key;
        let _ = tray.with_inner_tray_icon(move |t| {
            let (Some(item), Some(mtm)) = (t.ns_status_item(), objc2::MainThreadMarker::new()) else { return };
            if let (Some(button), Some(img)) = (item.button(mtm), render::mini_widgets(&cols)) {
                button.setImage(Some(&img));
                sync_click_area(&button);
            }
        });
    }
    let items = [&m.cpu, &m.memory, &m.disk, &m.net, &m.fan, &m.battery];
    for (i, text) in texts.into_iter().enumerate() {
        if m.last_text[i] != text {
            let _ = items[i].set_text(&text);
            m.last_text[i] = text;
        }
    }
}

/// 让点击区域跟上图像宽度。
///
/// tray-icon 把接收鼠标事件的视图加成了状态栏按钮的子视图，并且只在**它自己**换图标时
/// 才同步这个子视图的尺寸。我们是直接 `setImage` 的（避开 PNG 编解码和色彩空间缓存），
/// 于是点击区域一直停留在初始 1×1 占位图标那么大——表现就是只有最左边一小条能点，
/// 点 RAM / 网速 / 风扇毫无反应。
#[cfg(target_os = "macos")]
fn sync_click_area(button: &objc2_app_kit::NSStatusBarButton) {
    let frame = button.frame();
    for sub in button.subviews() {
        sub.setFrame(frame);
    }
}

/// 系统指标采样（mach / sysctl / getifaddrs / SMC / Foundation）
mod sys {
    use super::CpuUsage;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL};
    use std::collections::HashMap;

    #[allow(non_camel_case_types)]
    type mach_port_t = u32;

    const HOST_CPU_LOAD_INFO: i32 = 3;
    const HOST_VM_INFO64: i32 = 4;

    #[repr(C)]
    #[derive(Default)]
    struct VmStatistics64 {
        free_count: u32,
        active_count: u32,
        inactive_count: u32,
        wire_count: u32,
        zero_fill_count: u64,
        reactivations: u64,
        pageins: u64,
        pageouts: u64,
        faults: u64,
        cow_faults: u64,
        lookups: u64,
        hits: u64,
        purges: u64,
        purgeable_count: u32,
        speculative_count: u32,
        decompressions: u64,
        compressions: u64,
        swapins: u64,
        swapouts: u64,
        compressor_page_count: u32,
        throttled_count: u32,
        external_page_count: u32,
        internal_page_count: u32,
        total_uncompressed_pages_in_compressor: u64,
    }

    unsafe extern "C" {
        fn mach_host_self() -> mach_port_t;
        fn mach_port_deallocate(task: mach_port_t, name: mach_port_t) -> i32;
        static mach_task_self_: mach_port_t;
        fn host_statistics(host: mach_port_t, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
        fn host_statistics64(host: mach_port_t, flavor: i32, info: *mut i32, count: *mut u32) -> i32;
    }

    fn with_host<T>(f: impl FnOnce(mach_port_t) -> T) -> T {
        unsafe {
            let host = mach_host_self();
            let r = f(host);
            mach_port_deallocate(mach_task_self_, host);
            r
        }
    }

    /// 累计 CPU 时钟数：用户、系统、空闲、nice
    pub fn cpu_ticks() -> Option<[u32; 4]> {
        with_host(|host| {
            let mut info = [0u32; 4];
            let mut count = 4u32;
            let r = unsafe { host_statistics(host, HOST_CPU_LOAD_INFO, info.as_mut_ptr() as *mut i32, &mut count) };
            (r == 0).then_some(info)
        })
    }

    pub fn cpu_usage(a: [u32; 4], b: [u32; 4]) -> CpuUsage {
        let d = |i: usize| b[i].wrapping_sub(a[i]) as f64;
        let (user, system, idle, nice) = (d(0), d(1), d(2), d(3));
        let total = user + system + idle + nice;
        if total <= 0.0 {
            return CpuUsage::default();
        }
        CpuUsage { user: (user + nice) * 100.0 / total, system: system * 100.0 / total }
    }

    fn total_memory() -> u64 {
        let mut v: u64 = 0;
        let mut len = std::mem::size_of::<u64>();
        unsafe {
            libc::sysctlbyname(c"hw.memsize".as_ptr(), &mut v as *mut u64 as *mut _, &mut len, std::ptr::null_mut(), 0);
        }
        v
    }

    /// （已用, 总量）字节。「已用」与 Stats / 活动监视器口径一致：活跃 + 非活跃 + 推测 + 联动 + 压缩 − 可清除 − 文件缓存
    pub fn memory() -> Option<(u64, u64)> {
        let total = total_memory();
        let vm = with_host(|host| {
            let mut vm = VmStatistics64::default();
            let mut count = (std::mem::size_of::<VmStatistics64>() / 4) as u32;
            let r = unsafe { host_statistics64(host, HOST_VM_INFO64, &mut vm as *mut _ as *mut i32, &mut count) };
            (r == 0).then_some(vm)
        })?;
        let page = unsafe { libc::sysconf(libc::_SC_PAGESIZE) } as u64;
        let pages = vm.active_count as i64 + vm.inactive_count as i64 + vm.speculative_count as i64
            + vm.wire_count as i64
            + vm.compressor_page_count as i64
            - vm.purgeable_count as i64
            - vm.external_page_count as i64;
        Some(((pages.max(0) as u64 * page).min(total), total))
    }

    /// 启动卷（已用, 总量）字节；「可用」含可清除空间，与访达一致
    /// 启动盘的（已用, 总量）。
    ///
    /// 可用空间取 `AvailableCapacityForImportantUsage`——这是 Apple 给「用户数据」推荐的口径，
    /// **含可清除空间**（缓存、本地快照），和访达、「关于本机 → 储存空间」显示的一致。
    /// 所以这里的剩余会比 `df` 报的大一截：`df` 给的是不含可清除空间的裸剩余，不是用户看到的那个数。
    pub fn disk() -> Option<(u64, u64)> {
        objc2::rc::autoreleasepool(|_| unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str("/"));
            let keys = NSArray::from_slice(&[
                objc2_foundation::NSURLVolumeTotalCapacityKey,
                objc2_foundation::NSURLVolumeAvailableCapacityForImportantUsageKey,
            ]);
            let values = url.resourceValuesForKeys_error(&keys).ok()?;
            let num = |k: &NSString| {
                values.objectForKey(k).and_then(|o| o.downcast::<NSNumber>().ok()).map(|n| n.longLongValue().max(0) as u64)
            };
            let total = num(objc2_foundation::NSURLVolumeTotalCapacityKey)?;
            let avail = num(objc2_foundation::NSURLVolumeAvailableCapacityForImportantUsageKey)?;
            Some((total.saturating_sub(avail), total))
        })
    }
    /// `getifaddrs` 返回的 `struct if_data` 前半段（只用到累计字节数，后面的字段不读）
    #[repr(C)]
    struct IfData {
        ifi_type: u8,
        ifi_typelen: u8,
        ifi_physical: u8,
        ifi_addrlen: u8,
        ifi_hdrlen: u8,
        ifi_recvquota: u8,
        ifi_xmitquota: u8,
        ifi_unused1: u8,
        ifi_mtu: u32,
        ifi_metric: u32,
        ifi_baudrate: u32,
        ifi_ipackets: u32,
        ifi_ierrors: u32,
        ifi_opackets: u32,
        ifi_oerrors: u32,
        ifi_collisions: u32,
        ifi_ibytes: u32,
        ifi_obytes: u32,
    }

    /// 各网卡的累计收发字节（排除回环），key 为网卡名。
    /// 计数器是 32 位的，会在 4GB 处回绕，所以按网卡分别保存、分别做差。
    pub fn net_counters() -> Option<HashMap<String, (u32, u32)>> {
        let mut head: *mut libc::ifaddrs = std::ptr::null_mut();
        // SAFETY: 成功时 head 指向系统分配的链表，下面遍历完立刻 freeifaddrs
        if unsafe { libc::getifaddrs(&mut head) } != 0 || head.is_null() {
            return None;
        }
        let mut map = HashMap::new();
        let mut cur = head;
        while !cur.is_null() {
            // SAFETY: cur 来自系统链表，字段在 freeifaddrs 之前都有效
            unsafe {
                let ifa = &*cur;
                cur = ifa.ifa_next;
                if ifa.ifa_addr.is_null() || ifa.ifa_data.is_null() {
                    continue;
                }
                if (*ifa.ifa_addr).sa_family as i32 != libc::AF_LINK {
                    continue;
                }
                if ifa.ifa_flags & libc::IFF_LOOPBACK as u32 != 0 {
                    continue;
                }
                let data = &*(ifa.ifa_data as *const IfData);
                let name = std::ffi::CStr::from_ptr(ifa.ifa_name).to_string_lossy().into_owned();
                map.insert(name, (data.ifi_ibytes, data.ifi_obytes));
            }
        }
        // SAFETY: head 由 getifaddrs 分配且还没释放
        unsafe { libc::freeifaddrs(head) };
        Some(map)
    }

    /// 两次采样之间的（收, 发）字节数；按网卡分别处理 32 位回绕，新出现的网卡不计入
    pub fn net_delta(prev: &HashMap<String, (u32, u32)>, now: &HashMap<String, (u32, u32)>) -> (u64, u64) {
        let mut rx = 0u64;
        let mut tx = 0u64;
        for (name, (i, o)) in now {
            let Some((pi, po)) = prev.get(name) else { continue };
            rx += i.wrapping_sub(*pi) as u64;
            tx += o.wrapping_sub(*po) as u64;
        }
        (rx, tx)
    }

    /// 风扇转速：通过 IOKit 的 AppleSMC 服务读 SMC 键
    // ---------------- 电量 ----------------

    /// 电池当前在干什么。
    ///
    /// **插着电 ≠ 在充电**：macOS 的「优化电池充电」和电池健康管理会把电量停在 80% 不动，
    /// 这时 `Is Charging` 是假的，但电源确实插着。只看一个布尔就会显示成「放电中」，
    /// 所以这里先看插没插（`Power Source State`），再看充不充。
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Power {
        /// 电池供电；minutes = 预计还能撑多久，None 表示系统还在估算
        Discharging { minutes: Option<u32> },
        /// 正在充；minutes = 预计充满还要多久
        Charging { minutes: Option<u32> },
        /// 插着电、已充满
        Full,
        /// 插着电但没在充（优化充电 / 电池健康管理）
        PluggedNotCharging,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct Battery {
        pub percent: u8,
        pub state: Power,
    }

    impl Battery {
        /// 和风扇叠成一格时：这一行**只放数字**。
        ///
        /// 带上 `%` 或 `⚡` 的话就对不齐了——菜单栏用的是「数字等宽」字体，
        /// 只有数字是等宽的，`%` 和 `⚡` 各有各的宽度，右对齐之后
        /// 电量的个位和转速的个位会错开。充不充电改由行首画出来的闪电表示。
        pub fn percent_text(&self) -> String {
            self.percent.to_string()
        }

        /// 行首闪电：`Some(true)` 正在充、`Some(false)` 接着电源但没在充、`None` 用电池。
        ///
        /// 三种状态三个样子，比原来「插上就是⚡」多分出一层：
        /// 已充满和「优化电池充电」停在 80% 不动的那种，画空心，一眼知道没在进电。
        pub fn bolt(&self) -> Option<bool> {
            match self.state {
                Power::Discharging { .. } => None,
                Power::Charging { .. } => Some(true),
                Power::Full | Power::PluggedNotCharging => Some(false),
            }
        }

        /// 菜单里的完整说法
        pub fn full(&self) -> String {
            // 刚插拔的头几十秒系统给不出估算，这时就别硬凑时间了
            let hm = |m: u32| format!("{}:{:02}", m / 60, m % 60);
            let note = match self.state {
                Power::Discharging { minutes: Some(m) } => format!("放电中，剩 {}", hm(m)),
                Power::Discharging { minutes: None } => "放电中，剩余时间计算中".into(),
                Power::Charging { minutes: Some(m) } => format!("充电中，还需 {}", hm(m)),
                Power::Charging { minutes: None } => "充电中，剩余时间计算中".into(),
                Power::Full => "已充满".into(),
                Power::PluggedNotCharging => "已接电源，暂不充电".into(),
            };
            format!("{}%（{note}）", self.percent)
        }
    }

    /// IOPS 返回的原始字段 → 四种状态。单独拆出来是为了能在没有电池的机器上测
    pub(super) fn power_state(external: bool, charging: bool, charged: bool, to_empty: i32, to_full: i32) -> Power {
        let minutes = |m: i32| (m >= 0).then_some(m as u32);
        match (external, charging) {
            (false, _) => Power::Discharging { minutes: minutes(to_empty) },
            (true, true) => Power::Charging { minutes: minutes(to_full) },
            (true, false) if charged => Power::Full,
            (true, false) => Power::PluggedNotCharging,
        }
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPSCopyPowerSourcesInfo() -> *mut std::ffi::c_void;
        fn IOPSCopyPowerSourcesList(blob: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
        fn IOPSGetPowerSourceDescription(
            blob: *mut std::ffi::c_void,
            source: *const std::ffi::c_void,
        ) -> *mut std::ffi::c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        // 签名与 enhance/ax.rs 里那份保持一致（*const），否则编译器会报重复声明
        fn CFRelease(obj: *const std::ffi::c_void);
    }

    /// 本机电池。没有电池（台式机）返回 None——那一格就不占菜单栏位置。
    ///
    /// 走公开的 IOPowerSources API：键名跨机型稳定、不要 root。
    /// `AppleSmartBattery` 那套 IORegistry 私有属性只有要循环次数 / 健康度时才值得读。
    pub fn battery() -> Option<Battery> {
        // SAFETY: Copy 开头的两个返回 +1 引用，用完各自释放；Get 开头的是借来的，不释放
        unsafe {
            let blob = IOPSCopyPowerSourcesInfo();
            if blob.is_null() {
                return None;
            }
            let list: Option<Retained<NSArray<AnyObject>>> =
                Retained::from_raw(IOPSCopyPowerSourcesList(blob) as *mut NSArray<AnyObject>);
            let result = list.and_then(|list| {
                list.iter().find_map(|source| {
                    let desc = IOPSGetPowerSourceDescription(blob, Retained::as_ptr(&source) as *const _);
                    describe(desc.cast_const().cast::<NSDictionary<NSString, AnyObject>>().as_ref()?)
                })
            });
            CFRelease(blob.cast_const());
            result
        }
    }

    /// 一个电源描述字典 → Battery；不是内置电池就返回 None
    fn describe(d: &NSDictionary<NSString, AnyObject>) -> Option<Battery> {
        let num = |k: &str| {
            d.objectForKey(&NSString::from_str(k))
                .and_then(|v| v.downcast::<NSNumber>().ok())
                .map(|n| n.as_i32())
        };
        let flag = |k: &str| {
            d.objectForKey(&NSString::from_str(k))
                .and_then(|v| v.downcast::<NSNumber>().ok())
                .is_some_and(|n| n.as_bool())
        };
        let text = |k: &str| {
            d.objectForKey(&NSString::from_str(k))
                .and_then(|v| v.downcast::<NSString>().ok())
                .map(|s| s.to_string())
        };
        if !flag("Is Present") {
            return None;
        }
        let current = num("Current Capacity")?;
        // IOPS 这边 Max Capacity 就是 100，百分比直接是 Current Capacity；
        // 别拿 AppleSmartBattery 的同名键，那边是 mAh
        let max = num("Max Capacity").filter(|m| *m > 0).unwrap_or(100);
        let percent = (current * 100 / max).clamp(0, 100) as u8;
        let external = text("Power Source State").as_deref() == Some("AC Power");
        Some(Battery {
            percent,
            state: power_state(
                external,
                flag("Is Charging"),
                flag("Is Charged"),
                num("Time to Empty").unwrap_or(-1),
                num("Time to Full").unwrap_or(-1),
            ),
        })
    }

    pub mod smc {
        use std::ffi::{c_char, c_void};

        /// AppleSMC 用户客户端的方法号
        const KERNEL_INDEX_SMC: u32 = 2;
        const SMC_CMD_READ_BYTES: u8 = 5;
        const SMC_CMD_READ_KEYINFO: u8 = 9;

        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct Vers {
            major: u8,
            minor: u8,
            build: u8,
            reserved: u8,
            release: u16,
        }

        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct PLimit {
            version: u16,
            length: u16,
            cpu: u32,
            gpu: u32,
            mem: u32,
        }

        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct KeyInfo {
            data_size: u32,
            data_type: u32,
            data_attributes: u8,
        }

        /// 与 AppleSMC 通信的结构体，字段顺序必须与系统一致
        #[repr(C)]
        #[derive(Default, Clone, Copy)]
        struct KeyData {
            key: u32,
            vers: Vers,
            p_limit: PLimit,
            key_info: KeyInfo,
            result: u8,
            status: u8,
            data8: u8,
            data32: u32,
            bytes: [u8; 32],
        }

        #[link(name = "IOKit", kind = "framework")]
        unsafe extern "C" {
            fn IOServiceMatching(name: *const c_char) -> *mut c_void;
            fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> u32;
            fn IOServiceOpen(service: u32, owning_task: u32, typ: u32, conn: *mut u32) -> i32;
            fn IOServiceClose(conn: u32) -> i32;
            fn IOObjectRelease(obj: u32) -> i32;
            fn IOConnectCallStructMethod(
                conn: u32,
                selector: u32,
                input: *const c_void,
                input_size: usize,
                output: *mut c_void,
                output_size: *mut usize,
            ) -> i32;
        }

        unsafe extern "C" {
            static mach_task_self_: u32;
        }

        /// SMC 连接；drop 时关闭
        pub struct Smc {
            conn: u32,
        }

        impl Smc {
            pub fn open() -> Option<Self> {
                // SAFETY: IOServiceGetMatchingService 会消费 matching 字典的引用；
                // service 用完立刻 release，连接由 Drop 关闭
                unsafe {
                    let matching = IOServiceMatching(c"AppleSMC".as_ptr());
                    if matching.is_null() {
                        return None;
                    }
                    let service = IOServiceGetMatchingService(0, matching);
                    if service == 0 {
                        return None;
                    }
                    let mut conn = 0u32;
                    let r = IOServiceOpen(service, mach_task_self_, 0, &mut conn);
                    IOObjectRelease(service);
                    (r == 0 && conn != 0).then_some(Self { conn })
                }
            }

            fn call(&self, input: &KeyData) -> Option<KeyData> {
                let mut out = KeyData::default();
                let mut out_size = std::mem::size_of::<KeyData>();
                // SAFETY: 两个结构体大小固定，指针都指向本地变量
                let r = unsafe {
                    IOConnectCallStructMethod(
                        self.conn,
                        KERNEL_INDEX_SMC,
                        input as *const KeyData as *const c_void,
                        std::mem::size_of::<KeyData>(),
                        &mut out as *mut KeyData as *mut c_void,
                        &mut out_size,
                    )
                };
                (r == 0 && out.result == 0).then_some(out)
            }

            /// 读一个 SMC 键，返回（类型, 原始字节）
            fn read_key(&self, key: &str) -> Option<(u32, Vec<u8>)> {
                let code = key_code(key)?;
                let info = self.call(&KeyData { key: code, data8: SMC_CMD_READ_KEYINFO, ..Default::default() })?;
                let size = info.key_info.data_size as usize;
                if size == 0 || size > 32 {
                    return None;
                }
                let out = self.call(&KeyData {
                    key: code,
                    data8: SMC_CMD_READ_BYTES,
                    key_info: KeyInfo { data_size: info.key_info.data_size, ..Default::default() },
                    ..Default::default()
                })?;
                Some((info.key_info.data_type, out.bytes[..size].to_vec()))
            }

            /// 各风扇的实际转速（RPM）；返回空表示本机没有风扇
            pub fn fan_rpms(&self) -> Option<Vec<u32>> {
                let (t, b) = self.read_key("FNum")?;
                let count = decode(t, &b)? as usize;
                let mut v = Vec::new();
                for i in 0..count.min(8) {
                    if let Some((t, b)) = self.read_key(&format!("F{i}Ac")) {
                        if let Some(rpm) = decode(t, &b) {
                            v.push(rpm.round().clamp(0.0, 100_000.0) as u32);
                        }
                    }
                }
                Some(v)
            }
        }

        impl Drop for Smc {
            fn drop(&mut self) {
                // SAFETY: conn 由 IOServiceOpen 得到且只关闭一次
                unsafe { IOServiceClose(self.conn) };
            }
        }

        /// 四个 ASCII 字符的键名编码成大端 u32
        fn key_code(key: &str) -> Option<u32> {
            let b = key.as_bytes();
            (b.len() == 4).then(|| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
        }

        /// 按 SMC 的类型标记解码数值
        fn decode(data_type: u32, bytes: &[u8]) -> Option<f64> {
            let unsigned = |b: &[u8]| b.iter().fold(0u64, |acc, x| (acc << 8) | *x as u64) as f64;
            match &data_type.to_be_bytes() {
                b"ui8 " | b"ui16" | b"ui32" => Some(unsigned(bytes)),
                b"flt " if bytes.len() >= 4 => {
                    Some(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as f64)
                }
                // 定点：高 14 位整数、低 2 位小数
                b"fpe2" if bytes.len() >= 2 => Some(u16::from_be_bytes([bytes[0], bytes[1]]) as f64 / 4.0),
                b"sp78" if bytes.len() >= 2 => Some(i16::from_be_bytes([bytes[0], bytes[1]]) as f64 / 256.0),
                _ => None,
            }
        }
    }
}

/// 菜单栏图像：每项上方小字标签、下方数值（与 Stats 的 mini 样式一致）
mod render {
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::AnyThread;
    use objc2_app_kit::{
        NSColor, NSFont, NSFontAttributeName, NSFontWeightRegular, NSFontWeightSemibold,
        NSForegroundColorAttributeName, NSGraphicsContext, NSImage, NSRectFill, NSStringDrawing,
    };
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};
    use std::ffi::c_void;

    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGColorSpaceCreateWithName(name: *const c_void) -> *mut c_void;
        fn CGColorSpaceRelease(cs: *mut c_void);
        static kCGColorSpaceSRGB: *const c_void;
        fn CGBitmapContextCreateImage(ctx: *mut c_void) -> *mut c_void;
        fn CGImageRelease(img: *mut c_void);
        fn CGBitmapContextCreate(
            data: *mut c_void,
            width: usize,
            height: usize,
            bits_per_component: usize,
            bytes_per_row: usize,
            space: *mut c_void,
            bitmap_info: u32,
        ) -> *mut c_void;
        fn CGContextRelease(ctx: *mut c_void);
        fn CGContextScaleCTM(ctx: *mut c_void, sx: f64, sy: f64);
    }

    /// 一列的内容：常规指标是「上标签 + 下数值」，网速是上下两行速率
    pub enum Col {
        /// `width_ref` 是用来固定列宽的参考文字，数值变化时宽度不抖动
        Metric { label: &'static str, value: String, width_ref: &'static str },
        /// 上行 / 下行
        Rate { up: String, down: String },
        /// 独占一格、只有一行：整行垂直居中，行首可以带个画出来的标记。
        /// 电量在没开风扇时走这个——没有邻行要对齐，就不必再分出半格去写标签。
        /// `slot` 同 [`Col::Pair`]：按它留标记的位置，画不画都留着
        Single { mark: Option<Mark>, slot: Option<Mark>, value: String, width_ref: &'static str },
        /// 两个指标叠成一格：上下都是数据，不再浪费半格去写死标签。
        ///
        /// `slot` 是行首那个小标记要占多宽的参考——**按它留位，不按当前画的那个留**，
        /// 否则标记一出现一消失（电池插拔）整条菜单栏就会横着抖一下。
        Pair { top: Half, bottom: Half, width_ref: &'static str, slot: Option<Mark> },
    }

    /// 行首的小标记：要么是个区分用的字母，要么是画出来的闪电
    #[derive(Clone, Copy)]
    pub enum Mark {
        /// CPU / 内存这种光看数值分不出谁是谁的，标个首字母
        Tag(&'static str),
        /// 电池：实心 = 正在充电，空心 = 接着电源但没在充（已充满 / 优化充电）
        Bolt { filled: bool },
    }

    /// 一格里的一行
    pub struct Half {
        pub mark: Option<Mark>,
        pub value: String,
    }

    impl Half {
        pub fn new(mark: Option<Mark>, value: String) -> Self {
            Self { mark, value }
        }

        #[cfg(test)]
        pub fn tag(tag: &'static str, value: String) -> Self {
            Self { mark: Some(Mark::Tag(tag)), value }
        }

        pub fn plain(value: String) -> Self {
            Self { mark: None, value }
        }
    }

    impl Col {
        /// 用于判断显示内容有没有变化
        pub fn key(&self) -> String {
            match self {
                Col::Metric { value, .. } => value.clone(),
                Col::Single { value, .. } => value.clone(),
                Col::Rate { up, down } => format!("{up}/{down}"),
                Col::Pair { top, bottom, .. } => format!("{}/{}", top.value, bottom.value),
            }
        }
    }

    /// 菜单栏图像高度（点），与 Tauri 托盘图标的显示高度一致
    const HEIGHT: f64 = 18.0;
    const SCALE: f64 = 2.0;
    /// 列与分隔线之间的间距（左右各一份）
    const GAP: f64 = 3.0;
    /// 列之间的竖线宽度
    const SEP_W: f64 = 1.0;
    /// 竖线的上下留白
    const SEP_INSET: f64 = 3.5;
    /// 行首标记与数值之间的空隙
    const TAG_GAP: f64 = 1.5;
    /// 画出来的闪电占多大（点）。宽度固定，数字才能和上下行对齐；
    /// 高度取得和 8pt 数字的字高接近，不然闪电会显得比数字大一号
    const BOLT_W: f64 = 3.6;
    const BOLT_H: f64 = 6.2;

    /// 单独占一格、只有一行时字更大（11 号），闪电也按那个字高画
    const SINGLE_BOLT_W: f64 = 5.0;
    const SINGLE_BOLT_H: f64 = 8.5;

    /// 闪电的轮廓，坐标在 0..1 的方框里（y 向上）
    const BOLT_PATH: [(f64, f64); 6] =
        [(0.62, 1.0), (0.0, 0.52), (0.34, 0.52), (0.38, 0.0), (1.0, 0.48), (0.66, 0.48)];

    /// 画一个闪电（左下角在 `x, baseline`）。
    ///
    /// 实心 = 正在充电，空心 = 接着电源但没在充（已充满、或「优化电池充电」停在 80%）。
    /// 用路径而不是 `⚡` 字符：那个码位在 macOS 上会落到彩色表情字体，
    /// 模板图里只剩一团黑影，而且宽度由字体决定，没法和下一行的转速数字对齐。
    fn draw_bolt(x: f64, baseline: f64, filled: bool) {
        draw_bolt_sized(x, baseline, filled, BOLT_W, BOLT_H)
    }

    fn draw_bolt_sized(x: f64, baseline: f64, filled: bool, w: f64, h: f64) {
        use objc2_app_kit::NSBezierPath;
        // **必须先定色**：画布里的当前颜色是上一次绘制留下的，而每画完一列
        // 都会用 35% 透明度的黑去画分隔线——不设色的话闪电就按那个淡色填充，
        // 比旁边的数字浅一大截。和文字一样用纯黑：模板图只看透明度，
        // 系统会按菜单栏的明暗自动着色，于是和数字同色
        NSColor::blackColor().set();
        let path = NSBezierPath::bezierPath();
        let pt = |(px, py): (f64, f64)| NSPoint::new(x + px * w, baseline + py * h);
        path.moveToPoint(pt(BOLT_PATH[0]));
        for p in &BOLT_PATH[1..] {
            path.lineToPoint(pt(*p));
        }
        path.closePath();
        if filled {
            path.fill();
        } else {
            // 空心：描边比填充细一圈，和实心一眼能分开
            path.setLineWidth(0.7);
            path.stroke();
        }
    }

    fn attrs(font: &NSFont) -> Retained<NSDictionary<NSString, AnyObject>> {
        let color = NSColor::blackColor();
        unsafe {
            NSDictionary::from_slices::<NSString>(
                &[NSFontAttributeName, NSForegroundColorAttributeName],
                &[font as &AnyObject, &*color as &AnyObject],
            )
        }
    }

    /// 生成菜单栏模板图（2 倍分辨率位图，显示尺寸按点计）
    pub fn mini_widgets(cols: &[Col]) -> Option<Retained<NSImage>> {
        if cols.is_empty() {
            return None;
        }
        objc2::rc::autoreleasepool(|_| unsafe {
            let label_font = NSFont::systemFontOfSize_weight(7.0, NSFontWeightSemibold);
            let value_font = NSFont::monospacedDigitSystemFontOfSize_weight(11.0, NSFontWeightRegular);
            // 网速一列两行，18pt 高度里放两行，字号要比单行数值小
            let rate_font = NSFont::monospacedDigitSystemFontOfSize_weight(8.0, NSFontWeightRegular);
            let la = attrs(&label_font);
            let va = attrs(&value_font);
            let ra = attrs(&rate_font);
            let text_w = |s: &str, a: &_| NSString::from_str(s).sizeWithAttributes(Some(a)).width;
            // 行首标记要占的宽度（含与数值之间的空隙）；没有标记就是 0
            let mark_w = |m: Option<Mark>| match m {
                Some(Mark::Tag(t)) => text_w(t, &la) + TAG_GAP,
                Some(Mark::Bolt { .. }) => BOLT_W + TAG_GAP,
                None => 0.0,
            };
            // 单行那种字更大，闪电也跟着大一号
            let big_mark_w = |m: Option<Mark>| match m {
                Some(Mark::Tag(t)) => text_w(t, &la) + TAG_GAP,
                Some(Mark::Bolt { .. }) => SINGLE_BOLT_W + TAG_GAP,
                None => 0.0,
            };
            let widths: Vec<f64> = cols
                .iter()
                .map(|c| match c {
                    // 列宽取「标签」与「参考数值」里更宽的那个
                    Col::Metric { label, width_ref, .. } => {
                        text_w(label, &la).max(text_w(width_ref, &va)).ceil()
                    }
                    // 紧凑速率最长是「999K」这样的 4 个字符，加上箭头
                    Col::Rate { .. } => text_w("↑999K", &ra).ceil(),
                    // 单行：标记槽 + 参考数值（标记画不画都留着位置，状态变化时不抖）
                    Col::Single { mark, slot, width_ref, .. } => {
                        (big_mark_w(slot.or(*mark)) + text_w(width_ref, &va)).ceil()
                    }
                    // 两行都是数据：宽度 = 行首标记槽 + 参考数值
                    Col::Pair { top, bottom, width_ref, slot } => {
                        let slot = slot.or(top.mark).or(bottom.mark);
                        (mark_w(slot) + text_w(width_ref, &ra)).ceil()
                    }
                })
                .collect();
            let width_pt = widths.iter().sum::<f64>() + (GAP * 2.0 + SEP_W) * (cols.len() - 1) as f64;
            let (w, h) = ((width_pt * SCALE).ceil() as usize, (HEIGHT * SCALE) as usize);
            // sRGB 色彩空间是系统缓存的单例，每次取到的是同一个对象
            let cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            // 由 CG 管理像素内存；kCGImageAlphaPremultipliedLast
            let ctx = CGBitmapContextCreate(std::ptr::null_mut(), w, h, 8, 0, cs, 1);
            CGColorSpaceRelease(cs);
            if ctx.is_null() {
                return None;
            }
            CGContextScaleCTM(ctx, SCALE, SCALE);
            let gc = NSGraphicsContext::graphicsContextWithCGContext_flipped(&*(ctx as *const _), false);
            let prev = NSGraphicsContext::currentContext();
            NSGraphicsContext::setCurrentContext(Some(&gc));
            // 坐标原点在左下角；drawAtPoint 的点是文字行框的左下角，基线 = y − descender
            let label_baseline = 11.8;
            let value_baseline = 1.6;
            // 网速两行：上行略低于标签行，下行与数值行对齐
            let up_baseline = 9.8;
            let down_baseline = 1.2;
            // 只有一行时居中：11 号字的字高约 8pt，18pt 高度里上下各留 5
            let single_baseline = 5.0;
            // 分隔线比文字淡（模板图只看透明度）
            let sep_color = NSColor::colorWithWhite_alpha(0.0, 0.35);
            let last = cols.len() - 1;
            let mut x = 0.0;
            for (i, (col, cw)) in cols.iter().zip(&widths).enumerate() {
                match col {
                    Col::Metric { label, value, .. } => {
                        let ls = NSString::from_str(label);
                        let lw = ls.sizeWithAttributes(Some(&la)).width;
                        ls.drawAtPoint_withAttributes(
                            NSPoint::new(x + (cw - lw) / 2.0, label_baseline + label_font.descender()),
                            Some(&la),
                        );
                        let vs = NSString::from_str(value);
                        let vw = vs.sizeWithAttributes(Some(&va)).width;
                        vs.drawAtPoint_withAttributes(
                            NSPoint::new(x + (cw - vw) / 2.0, value_baseline + value_font.descender()),
                            Some(&va),
                        );
                    }
                    // 两行都是数据：数值右对齐（位数变化时个位不晃），行首字母**贴着**
                    // 两行里更宽的那个数值放——按列宽预留的位置放会离出一大截空白，
                    // 因为列宽是按「100%」留的，而平时是两位数
                    Col::Pair { top, bottom, width_ref, slot } => {
                        let slot_w = mark_w(slot.or(top.mark).or(bottom.mark));
                        let reserved = text_w(width_ref, &ra);
                        let right = x + (cw + slot_w + reserved) / 2.0;
                        let widest = text_w(&top.value, &ra).max(text_w(&bottom.value, &ra)).min(reserved);
                        let mark_x = right - widest - slot_w;
                        for (half, baseline) in [(top, up_baseline), (bottom, down_baseline)] {
                            let vs = NSString::from_str(&half.value);
                            let vw = vs.sizeWithAttributes(Some(&ra)).width;
                            match half.mark {
                                // 字母是这一列的标签，固定在列首，两行对齐
                                Some(Mark::Tag(tag)) => NSString::from_str(tag).drawAtPoint_withAttributes(
                                    NSPoint::new(mark_x, baseline + label_font.descender()),
                                    Some(&la),
                                ),
                                // 闪电是修饰这个数值的，贴着它自己的数字——贴列首的话，
                                // 电量两位、转速四位，中间会空出两个数字的距离，不像一个整体。
                                // 闪电是画出来的，不走字体：⚡ 那个码位会落到彩色表情字体上，
                                // 模板图里只剩一团黑影，宽度也由字体说了算、没法和数字对齐
                                Some(Mark::Bolt { filled }) => {
                                    draw_bolt(right - vw - BOLT_W - TAG_GAP, baseline, filled)
                                }
                                None => {}
                            }
                            vs.drawAtPoint_withAttributes(
                                NSPoint::new(right - vw, baseline + rate_font.descender()),
                                Some(&ra),
                            );
                        }
                    }
                    // 独占一格、一行：整行在格子里居中
                    Col::Single { mark, slot, value, .. } => {
                        let slot_w = big_mark_w(slot.or(*mark));
                        let vs = NSString::from_str(value);
                        let vw = vs.sizeWithAttributes(Some(&va)).width;
                        let left = x + (cw - slot_w - vw) / 2.0;
                        if let Some(Mark::Bolt { filled }) = mark {
                            draw_bolt_sized(left, single_baseline, *filled, SINGLE_BOLT_W, SINGLE_BOLT_H);
                        }
                        vs.drawAtPoint_withAttributes(
                            NSPoint::new(left + slot_w, single_baseline + value_font.descender()),
                            Some(&va),
                        );
                    }
                    // 两行左对齐（箭头竖直对齐），整块在列里居中
                    Col::Rate { up, down } => {
                        let (us, ds) = (format!("↑{up}"), format!("↓{down}"));
                        let block = text_w(&us, &ra).max(text_w(&ds, &ra));
                        let left = x + (cw - block) / 2.0;
                        NSString::from_str(&us).drawAtPoint_withAttributes(
                            NSPoint::new(left, up_baseline + rate_font.descender()),
                            Some(&ra),
                        );
                        NSString::from_str(&ds).drawAtPoint_withAttributes(
                            NSPoint::new(left, down_baseline + rate_font.descender()),
                            Some(&ra),
                        );
                    }
                }
                x += cw;
                if i != last {
                    sep_color.set();
                    NSRectFill(NSRect::new(
                        NSPoint::new(x + GAP, SEP_INSET),
                        NSSize::new(SEP_W, HEIGHT - SEP_INSET * 2.0),
                    ));
                    x += GAP * 2.0 + SEP_W;
                }
            }
            gc.flushGraphics();
            NSGraphicsContext::setCurrentContext(prev.as_deref());
            drop(gc);
            let cg = CGBitmapContextCreateImage(ctx);
            CGContextRelease(ctx);
            if cg.is_null() {
                return None;
            }
            let img = NSImage::initWithCGImage_size(
                NSImage::alloc(),
                &*(cg as *const objc2_core_graphics::CGImage),
                NSSize::new(w as f64 / SCALE, HEIGHT),
            );
            CGImageRelease(cg);
            img.setTemplate(true);
            Some(img)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_formats() {
        // 不足 1K 的也按 K 显示，不出现 B
        assert_eq!(rate_compact(0.0), "0.0K");
        assert_eq!(rate_compact(512.0), "0.5K");
        assert_eq!(rate_compact(936.0), "0.9K");
        assert_eq!(rate_compact(1024.0), "1.0K");
        assert_eq!(rate_compact(12_800.0), "12K");
        assert_eq!(rate_compact(1_258_291.0), "1.2M");
        assert_eq!(rate_compact(125_829_120.0), "120M");
        assert_eq!(rate_compact(2_147_483_648.0), "2.0G");
        // 菜单栏上不出现四位数：1000～1023K 直接进位成 M
        assert_eq!(rate_compact(999.0 * 1024.0), "999K");
        assert_eq!(rate_compact(1000.0 * 1024.0), "1.0M");
        assert_eq!(rate_compact(1023.0 * 1024.0), "1.0M");
        // 卡在 999.5 这个舍入边界上的也不能印成 1000K
        assert_eq!(rate_compact(999.6 * 1024.0), "1.0M");
        assert!(rate_compact(1_048_576_000.0).len() <= 4, "再快也不该超过四个字符");
        assert_eq!(rate_full(0.0), "0.0 KB/s");
        assert_eq!(rate_full(512.0), "0.5 KB/s");
        assert_eq!(rate_full(12_800.0), "12 KB/s");
        assert_eq!(rate_full(1_258_291.0), "1.2 MB/s");
        // 菜单栏列宽按这个参考文字固定，最长的结果不能超出它
        for bps in [0.0, 999.0, 1023.0 * 1024.0, 9.9 * 1024.0 * 1024.0] {
            assert!(rate_compact(bps).chars().count() <= 5, "{}", rate_compact(bps));
        }
    }

    #[test]
    fn net_delta_handles_wrap_and_new_interface() {
        let prev = HashMap::from([
            ("en0".to_string(), (u32::MAX - 10, 100u32)),
            ("en1".to_string(), (50u32, 50u32)),
        ]);
        let now = HashMap::from([
            // en0 的收字节回绕：MAX-10 → 5，实际走了 16 字节
            ("en0".to_string(), (5u32, 300u32)),
            ("en1".to_string(), (150u32, 60u32)),
            // 新插上的网卡这一轮不计入，否则会把累计值当成瞬时流量
            ("en2".to_string(), (999_999u32, 999_999u32)),
        ]);
        assert_eq!(sys::net_delta(&prev, &now), (16 + 100, 200 + 10));
    }

    #[test]
    #[ignore = "读取真实系统指标"]
    fn real_sample() {
        let a = sys::cpu_ticks().unwrap();
        let net_a = sys::net_counters().unwrap();
        std::thread::sleep(Duration::from_millis(500));
        let b = sys::cpu_ticks().unwrap();
        let net_b = sys::net_counters().unwrap();
        println!("cpu {:?}", sys::cpu_usage(a, b));
        let (u, t) = sys::memory().unwrap();
        println!("mem {} / {} = {:.1}%", gb(u), gb(t), pct(u, t));
        let (u, t) = sys::disk().unwrap();
        println!("disk {} / {} = {:.1}%", gb(u), gb(t), pct(u, t));
        let (rx, tx) = sys::net_delta(&net_a, &net_b);
        println!(
            "net ↓ {} ↑ {}（网卡 {} 个）",
            rate_full(rx as f64 * 2.0),
            rate_full(tx as f64 * 2.0),
            net_b.len()
        );
        match sys::battery() {
            Some(b) => println!(
                "battery 菜单栏「{}」闪电 {:?} 菜单「{}」",
                b.percent_text(),
                b.bolt(),
                b.full()
            ),
            None => println!("battery: 本机没有电池"),
        }
        match sys::smc::Smc::open() {
            Some(smc) => println!("fan {:?}", smc.fan_rpms()),
            None => println!("fan: 打不开 SMC"),
        }
        let img = render::mini_widgets(&[
            render::Col::Metric { label: "CPU", value: "12%".into(), width_ref: "100%" },
            render::Col::Metric { label: "RAM", value: "64%".into(), width_ref: "100%" },
            render::Col::Metric { label: "SSD", value: "100%".into(), width_ref: "100%" },
            render::Col::Rate { up: rate_compact(512.0), down: rate_compact(1_258_291.0) },
            render::Col::Metric { label: "FAN", value: "2412".into(), width_ref: "9999" },
        ])
        .unwrap();
        println!("img {:?} template={}", img.size(), img.isTemplate());
    }


    fn cfg_all() -> StatsConfig {
        StatsConfig { enabled: true, disk: false, ..Default::default() }
    }

    fn sample() -> Sample {
        Sample {
            cpu: Some(CpuUsage { user: 8.0, system: 4.0 }),
            memory: Some((8 << 30, 16 << 30)),
            disk: Some((400 << 30, 500 << 30)),
            net: Some((1_258_291.0, 512.0)),
            fans: Some(vec![1200]),
            battery: Some(sys::Battery { percent: 87, state: sys::Power::Charging { minutes: Some(37) } }),
        }
    }

    /// 右键菜单里磁盘那行的口径：先说还剩多少，再把用量和总量放括号里
    #[test]
    fn disk_menu_line_leads_with_whats_left() {
        let texts = menu_texts(&sample());
        assert_eq!(texts[2], "磁盘：剩余 100 GB（已用 400 GB / 500 GB）");

        // 读不到就直说，不要编
        let mut none = sample();
        none.disk = None;
        assert_eq!(menu_texts(&none)[2], "磁盘：–");
    }

    /// 菜单里的读数和「显示项目」勾了什么无关——那个勾选只管菜单栏上占不占格。
    /// 踩过：没勾磁盘就连采样都不做了，右键菜单里只能看到「磁盘：–」
    #[test]
    fn menu_shows_everything_even_when_the_bar_does_not() {
        // cfg_all() 里 disk 是关的：菜单栏上没有磁盘那一格
        let cfg = cfg_all();
        assert!(!cfg.disk);
        let cols = columns(&cfg, &sample());
        assert!(
            !cols.iter().any(|c| matches!(c, render::Col::Metric { label: "SSD", .. })),
            "菜单栏上不该出现磁盘"
        );
        // 但菜单里照样有真数据
        assert!(menu_texts(&sample())[2].contains("剩余"), "菜单里要给出磁盘读数");
    }

    /// 两两叠成一格：CPU/内存一格、网速一格、电量/风扇一格
    #[test]
    fn metrics_are_stacked_two_per_cell() {
        let cols = columns(&cfg_all(), &sample());
        assert_eq!(cols.len(), 3, "应该是三格，实际 {:?}", cols.iter().map(|c| c.key()).collect::<Vec<_>>());
        assert_eq!(cols[0].key(), "12%/50%");
        assert_eq!(cols[1].key(), "0.5K/1.2M");
        // 电量那一行只剩数字，充不充电由行首画出来的闪电表示（见 battery_bolt_*）
        assert_eq!(cols[2].key(), "87/1200");
    }

    /// 只开了一半时不留空洞，退回「标签在上、数值在下」
    #[test]
    fn a_lone_metric_falls_back_to_a_labelled_cell() {
        let cfg = StatsConfig { memory: false, fan: false, net: false, ..cfg_all() };
        let cols = columns(&cfg, &sample());
        assert_eq!(cols.len(), 2);
        // 丢了搭档的百分比指标：退回「标签在上、数值在下」，不然不知道这数是谁的
        assert!(matches!(cols[0], render::Col::Metric { label: "CPU", .. }));
        // 电量不一样：它自带 % 和闪电，看得出是谁，所以独占一格就铺成一行
        assert!(matches!(cols[1], render::Col::Single { .. }));
    }

    /// 「只在异常时显示」：风扇没转起来、电量也不低，那一格整个不出现
    /// 和风扇叠一格时：数值只有数字（要和四位转速对齐），状态走行首的闪电。
    /// 三态三个样子：用电池没有、充电中实心、接着电源但没在充是空心
    #[test]
    fn battery_row_is_digits_only_and_bolt_tells_the_three_states() {
        use sys::{Battery, Power};
        let b = |percent, state| Battery { percent, state };
        let charging = b(87, Power::Charging { minutes: Some(37) });
        let on_battery = b(87, Power::Discharging { minutes: Some(252) });

        assert_eq!(charging.percent_text(), "87", "带上 % 或 ⚡ 就和转速对不齐了");
        assert_eq!(b(100, Power::Full).percent_text(), "100");

        assert_eq!(on_battery.bolt(), None, "用电池：不画闪电");
        assert_eq!(charging.bolt(), Some(true), "充电中：实心闪电");
        assert_eq!(b(100, Power::Full).bolt(), Some(false), "已充满：空心，没在进电");
        assert_eq!(
            b(80, Power::PluggedNotCharging).bolt(),
            Some(false),
            "优化充电停在 80%：也是空心"
        );
    }

    /// 把一张菜单栏图里所有像素的不透明度加起来。
    /// 模板图只看透明度，所以这个数就是「画了多少墨」
    fn ink(cols: &[render::Col]) -> u64 {
        use objc2_app_kit::NSBitmapImageRep;
        let img = render::mini_widgets(cols).unwrap();
        unsafe {
            let tiff = img.TIFFRepresentation().unwrap();
            let rep = NSBitmapImageRep::imageRepWithData(&tiff).unwrap();
            let (w, h) = (rep.pixelsWide() as usize, rep.pixelsHigh() as usize);
            let row = rep.bytesPerRow() as usize;
            let spp = rep.samplesPerPixel() as usize;
            let data = rep.bitmapData();
            let mut sum = 0u64;
            for y in 0..h {
                for x in 0..w {
                    // RGBA，取 A
                    sum += *data.add(y * row + x * spp + spp - 1) as u64;
                }
            }
            sum
        }
    }

    /// 闪电必须和数字一样实。
    ///
    /// 踩过：`draw_bolt` 填充前没定色，用的是画布里残留的颜色——而每画完一列都会用
    /// 35% 透明度的黑去画分隔线，于是**前面有列的时候**闪电就被画成了淡灰色，
    /// 单独一格时反而是黑的。这里比的是「有没有分隔线在前面」两种情况下闪电的墨量。
    #[test]
    fn bolt_is_as_solid_as_the_digits() {
        use render::{Col, Half, Mark};
        let cell = |bolt: Option<Mark>| Col::Pair {
            top: Half::new(bolt, "87".into()),
            bottom: Half::plain("2412".into()),
            width_ref: "9999",
            slot: Some(Mark::Bolt { filled: true }),
        };
        let cpu = || Col::Pair {
            top: Half::tag("C", "12%".into()),
            bottom: Half::tag("R", "64%".into()),
            width_ref: "100%",
            slot: None,
        };
        let bolt = Some(Mark::Bolt { filled: true });
        // 闪电自己的墨量 = 有闪电 − 没闪电，分别在「独占一张图」和「前面还有一列」下量
        let alone = ink(&[cell(bolt)]) - ink(&[cell(None)]);
        let after_sep = ink(&[cpu(), cell(bolt)]) - ink(&[cpu(), cell(None)]);
        assert!(alone > 0, "闪电得真画出来");
        let diff = alone.abs_diff(after_sep) as f64 / alone as f64;
        assert!(
            diff < 0.05,
            "前面有分隔线时闪电变淡了：独占 {alone} 墨、跟在别的列后面只有 {after_sep}"
        );
    }

    /// 闪电的位置是**一直留着**的，插拔电源不会让菜单栏横着抖一下。
    /// 和风扇叠一格、以及电量独占一格，两种布局都要满足
    #[test]
    fn plugging_in_does_not_change_the_cell_width() {
        use sys::{Battery, Power};
        let width = |cfg: &StatsConfig, state| {
            let mut s = sample();
            s.battery = Some(Battery { percent: 87, state });
            render::mini_widgets(&columns(cfg, &s)).unwrap().size().width
        };
        for cfg in [cfg_all(), StatsConfig { fan: false, ..cfg_all() }] {
            let on_battery = width(&cfg, Power::Discharging { minutes: Some(252) });
            assert_eq!(on_battery, width(&cfg, Power::Charging { minutes: Some(37) }));
            assert_eq!(on_battery, width(&cfg, Power::Full));
            assert_eq!(on_battery, width(&cfg, Power::PluggedNotCharging));
        }
    }

    /// 没选风扇时电量独占一格，而且就一行（不再分半格去写「BAT」标签）
    #[test]
    fn battery_takes_the_whole_cell_when_fan_is_off() {
        use sys::{Battery, Power};
        let mut s = sample();
        s.battery = Some(Battery { percent: 87, state: Power::Charging { minutes: Some(37) } });
        let cfg = StatsConfig { fan: false, ..cfg_all() };
        let cols = columns(&cfg, &s);
        let last = cols.last().unwrap();
        assert!(
            matches!(last, render::Col::Single { value, .. } if value == "87%"),
            "应该是单行的一格，实际 {:?}",
            cols.iter().map(|c| c.key()).collect::<Vec<_>>()
        );
        // 独占时没有要对齐的邻行，百分号留着更直白
        assert_eq!(last.key(), "87%");
    }

    #[test]
    fn idle_fan_and_healthy_battery_give_up_their_cell() {
        let cfg = StatsConfig { hide_idle: true, ..cfg_all() };
        let cols = columns(&cfg, &sample());
        assert_eq!(cols.len(), 2, "平时只剩 CPU/内存 和 网速两格");

        // 风扇转起来了就回来
        let mut busy = sample();
        busy.fans = Some(vec![3200]);
        assert_eq!(columns(&cfg, &busy).len(), 3);

        // 电量见底也回来
        let mut low = sample();
        low.battery = Some(sys::Battery { percent: 12, state: sys::Power::Discharging { minutes: Some(30) } });
        assert_eq!(columns(&cfg, &low).len(), 3);
    }

    /// 插着电 ≠ 在充电。这四种状态必须分得开，不然「优化电池充电」把电量
    /// 停在 80% 时会显示成「放电中」——明明插着电
    #[test]
    fn plugged_in_is_not_the_same_as_charging() {
        use sys::{power_state, Power};
        // 拔了电源：放电，时间取 to_empty
        assert_eq!(power_state(false, false, false, 252, -1), Power::Discharging { minutes: Some(252) });
        // 插着电并且在充：时间取 to_full
        assert_eq!(power_state(true, true, false, -1, 37), Power::Charging { minutes: Some(37) });
        // 插着电、充满了
        assert_eq!(power_state(true, false, true, -1, -1), Power::Full);
        // 插着电、没满、也没在充 —— 优化充电卡在 80% 就是这个
        assert_eq!(power_state(true, false, false, -1, -1), Power::PluggedNotCharging);
        // 刚插拔的头几十秒给不出估算（-1），不能显示成「剩 -1 分钟」
        assert_eq!(power_state(false, false, false, -1, -1), Power::Discharging { minutes: None });
    }

    /// 菜单栏上「接着电源」一律用闪电替掉百分号——满没满、充不充都一样，
    /// 要回答的是「现在吃不吃电池」；只有真在用电池才显示百分号
    #[test]
    fn running_on_wall_power_swaps_the_percent_sign_for_a_bolt() {
        use sys::{Battery, Power};
        let b = |percent, state| Battery { percent, state };
        // 菜单里是完整说法
        assert_eq!(b(95, Power::Charging { minutes: Some(37) }).full(), "95%（充电中，还需 0:37）");
        assert_eq!(b(64, Power::Discharging { minutes: Some(252) }).full(), "64%（放电中，剩 4:12）");
        assert_eq!(b(80, Power::PluggedNotCharging).full(), "80%（已接电源，暂不充电）");
        assert_eq!(b(42, Power::Charging { minutes: None }).full(), "42%（充电中，剩余时间计算中）");
    }

    /// 把菜单栏图像导出成 PNG，肉眼看排版（图是黑色模板图，用浅色背景看）
    #[test]
    #[ignore = "导出 PNG：WTOOLS_PNG_DIR=/tmp/x cargo test -- --ignored dump_png"]
    fn dump_png() {
        use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep};
        use objc2_foundation::{NSDictionary, NSString};
        use render::Col::*;
        let Ok(dir) = std::env::var("WTOOLS_PNG_DIR") else { return };
        use render::Mark;
        let tagged = |t, v: &str| render::Half::tag(t, v.into());
        let plain = |v: &str| render::Half::plain(v.into());
        // 电量那一行：行首闪电（实心=充电中、空心=接电未充），数值只有数字
        let bat = |bolt: Option<bool>, v: &str| {
            render::Half::new(bolt.map(|filled| Mark::Bolt { filled }), v.into())
        };
        let bolt_slot = Some(Mark::Bolt { filled: true });
        let cpu_ram = |c: &str, r: &str| Pair {
            top: tagged("C", c),
            bottom: tagged("R", r),
            width_ref: "100%",
            slot: None,
        };
        let bat_fan = |bolt, pct: &str, rpm: &str| Pair {
            top: bat(bolt, pct),
            bottom: plain(rpm),
            width_ref: "9999",
            slot: bolt_slot,
        };
        let cases: Vec<(&str, Vec<render::Col>)> = vec![
            ("pair-2digit", vec![cpu_ram("12%", "64%")]),
            ("pair-1digit", vec![cpu_ram("9%", "64%")]),
            ("pair-full", vec![cpu_ram("100%", "100%")]),
            // 电量三态：用电池 / 充电中 / 接着电源但没在充。三张图的列宽必须一模一样
            ("bat-on-battery", vec![bat_fan(None, "87", "2412")]),
            ("bat-charging", vec![bat_fan(Some(true), "87", "2412")]),
            ("bat-plugged-idle", vec![bat_fan(Some(false), "100", "2412")]),
            // 电量 100 + 转速四位：最宽的情况
            ("bat-widest", vec![bat_fan(Some(true), "100", "6000")]),
            ("whole-bar", vec![
                cpu_ram("12%", "64%"),
                Rate { up: "0.5K".into(), down: "1.2M".into() },
                bat_fan(Some(true), "87", "2412"),
            ]),
            // 没选风扇：电量独占一格、就一行
            ("alone-charging", vec![Single {
                mark: Some(Mark::Bolt { filled: true }),
                slot: bolt_slot,
                value: "87%".into(),
                width_ref: "100%",
            }]),
            ("alone-battery", vec![Single {
                mark: None,
                slot: bolt_slot,
                value: "87%".into(),
                width_ref: "100%",
            }]),
            ("alone-plugged-idle", vec![Single {
                mark: Some(Mark::Bolt { filled: false }),
                slot: bolt_slot,
                value: "100%".into(),
                width_ref: "100%",
            }]),
            ("alone-bar", vec![
                cpu_ram("12%", "64%"),
                Rate { up: "0.5K".into(), down: "1.2M".into() },
                Single {
                    mark: Some(Mark::Bolt { filled: true }),
                    slot: bolt_slot,
                    value: "87%".into(),
                    width_ref: "100%",
                },
            ]),
        ];
        for (name, cols) in cases {
            let img = render::mini_widgets(&cols).unwrap();
            unsafe {
                let tiff = img.TIFFRepresentation().unwrap();
                let rep = NSBitmapImageRep::imageRepWithData(&tiff).unwrap();
                let png = rep
                    .representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
                    .unwrap();
                let path = NSString::from_str(&format!("{dir}/{name}.png"));
                println!("{} → {:?}", path, png.writeToFile_atomically(&path, true));
            }
        }
    }

    /// 量一下各种组合在菜单栏里占多宽（点），用来讨论布局
    #[test]
    #[ignore = "量布局宽度：cargo test -- --ignored measure_widths --nocapture"]
    fn measure_widths() {
        use render::{Col::*, Mark};
        let m = |l: &'static str, v: &str, r: &'static str| Metric { label: l, value: v.into(), width_ref: r };
        let cpu_ram = || Pair {
            top: render::Half::tag("C", "12%".into()),
            bottom: render::Half::tag("R", "64%".into()),
            width_ref: "100%",
            slot: None,
        };
        // 电量 / 风扇：行首留一个闪电槽，数值是四位转速
        let bat_fan = || Pair {
            top: render::Half::new(Some(Mark::Bolt { filled: true }), "87".into()),
            bottom: render::Half::plain("2412".into()),
            width_ref: "9999",
            slot: Some(Mark::Bolt { filled: true }),
        };
        let cases: Vec<(&str, Vec<render::Col>)> = vec![
            ("CPU/RAM 一格", vec![cpu_ram()]),
            ("网速一格", vec![Rate { up: "0.5K".into(), down: "1.2M".into() }]),
            ("网速最宽（999K）", vec![Rate { up: "999K".into(), down: "999K".into() }]),
            ("电量/风扇一格", vec![bat_fan()]),
            ("改版后·平时（只在异常时显示）", vec![
                cpu_ram(),
                Rate { up: "0.5K".into(), down: "1.2M".into() },
            ]),
            ("改版后·全开（含电量，不含磁盘）", vec![
                cpu_ram(),
                Rate { up: "0.5K".into(), down: "1.2M".into() },
                bat_fan(),
            ]),
            ("改版后·全开（再加磁盘）", vec![
                cpu_ram(),
                m("SSD", "80%", "100%"),
                Rate { up: "0.5K".into(), down: "1.2M".into() },
                bat_fan(),
            ]),
            ("改版前·五项", vec![
                m("CPU", "12%", "100%"), m("RAM", "64%", "100%"), m("SSD", "80%", "100%"),
                Rate { up: "0.5K".into(), down: "1.2M".into() }, m("FAN", "2412", "9999"),
            ]),
            ("改版前·全开（含电量）", vec![
                m("CPU", "12%", "100%"), m("RAM", "64%", "100%"), m("SSD", "80%", "100%"),
                Rate { up: "0.5K".into(), down: "1.2M".into() },
                m("BAT", "87⚡", "100%"), m("FAN", "2412", "9999"),
            ]),
        ];
        for (name, cols) in cases {
            let img = render::mini_widgets(&cols).unwrap();
            println!("{:>34}  {:>6.1} pt", name, img.size().width);
        }
    }
}

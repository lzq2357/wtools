//! 系统监控（替代 Stats）：菜单栏显示 CPU / 内存 / 磁盘占用、网速、风扇转速
//!
//! 后台线程按间隔采样；渲染和更新菜单栏在主线程，显示内容不变时跳过。
//! 菜单栏图像为模板图（只用透明度），浅色 / 深色菜单栏由系统自动着色。
//! 图像直接生成 NSImage 设到状态栏按钮上：不经 PNG 编解码，且固定使用 sRGB 色彩空间，
//! 避免系统为每张新图各建一份颜色转换缓存（每份约 350KB）。

mod render;
mod sys;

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
        crate::log!("[stats] 创建菜单栏图标失败: {e}");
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

#[cfg(test)]
mod tests;

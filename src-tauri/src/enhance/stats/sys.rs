//! 系统指标采样（mach / sysctl / getifaddrs / SMC / Foundation）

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

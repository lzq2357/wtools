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

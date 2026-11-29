//! 菜单栏图像：每项上方小字标签、下方数值（与 Stats 的 mini 样式一致）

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

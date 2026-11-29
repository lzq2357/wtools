//! 截图这一轮走到哪了。
//!
//! 以前是三个各管各的全局量：`BUSY`（进行中）、`SESSION`（截到的图）、`SEQ`（第几次）。
//! 三者得靠每条收尾路径手工保持一致，漏一处就是「BUSY 挂着但没有会话」——
//! 之后快捷键按多少次都没反应。现在只有一个量，状态之间怎么走写死在这里，
//! 不存在「改了一个忘了另一个」。
//!
//! ```text
//! Idle ──begin──▶ Capturing ──captured──▶ Live ──end──▶ Idle
//!                     └────────────end（截屏失败）────────▶ Idle
//! ```

use std::time::{Duration, Instant};

/// 一轮已经截到图的会话。`T` 是截到的东西（线上是 `Capture`，测试里用 `()`）
pub struct Session<T> {
    pub seq: u64,
    pub capture: T,
    /// 前端已经把图画出来了。看门狗靠它判断这一轮是不是卡住了
    pub ready: bool,
    /// 遮罩上有过鼠标或键盘动静。一直没有，多半是遮罩根本没上屏
    pub touched: bool,
    /// 从按下快捷键算起
    pub started: Instant,
}

enum Phase<T> {
    Idle,
    /// 已经受理、正在后台截屏，还没有图
    Capturing { started: Instant },
    Live(Session<T>),
}

/// 为什么这次触发被挡掉——日志要用，「按了没反应」得能看出是被谁挡的
#[derive(Debug, PartialEq, Eq)]
pub enum Busy {
    Capturing { age: Duration },
    Live { seq: u64, ready: bool, age: Duration },
}

pub struct Machine<T> {
    seq: u64,
    phase: Phase<T>,
}

impl<T> Machine<T> {
    pub const fn new() -> Self {
        Self { seq: 0, phase: Phase::Idle }
    }

    /// 受理一次触发。正忙就原样返回在忙什么，状态不动
    pub fn begin(&mut self) -> Result<(), Busy> {
        match &self.phase {
            Phase::Idle => {
                self.phase = Phase::Capturing { started: Instant::now() };
                Ok(())
            }
            Phase::Capturing { started } => Err(Busy::Capturing { age: started.elapsed() }),
            Phase::Live(s) => Err(Busy::Live { seq: s.seq, ready: s.ready, age: s.started.elapsed() }),
        }
    }

    /// 图截到了，进入会话。返回这一轮的序号；没在截屏中（已被收尾）就不收
    pub fn captured(&mut self, capture: T) -> Option<u64> {
        let Phase::Capturing { started } = self.phase else { return None };
        self.seq += 1;
        self.phase = Phase::Live(Session { seq: self.seq, capture, ready: false, touched: false, started });
        Some(self.seq)
    }

    /// 序号对得上的那一轮；过期的序号拿不到东西
    pub fn session(&self, seq: u64) -> Option<&Session<T>> {
        match &self.phase {
            Phase::Live(s) if s.seq == seq => Some(s),
            _ => None,
        }
    }

    /// 前端画好了。返回这一轮的序号和耗时
    pub fn mark_ready(&mut self) -> Option<(u64, Duration)> {
        let Phase::Live(s) = &mut self.phase else { return None };
        s.ready = true;
        Some((s.seq, s.started.elapsed()))
    }

    /// 遮罩上有动静了。第一次才返回 true（只为日志记一笔）
    pub fn touch(&mut self) -> bool {
        match &mut self.phase {
            Phase::Live(s) if !s.touched => {
                s.touched = true;
                true
            }
            _ => false,
        }
    }

    /// 这一轮盖上之后是不是一直没人碰过（序号不对不算）
    pub fn untouched(&self, seq: u64) -> bool {
        self.session(seq).is_some_and(|s| !s.touched)
    }

    /// 这一轮是不是到现在还没画出来（看门狗用；序号不对说明早换了一轮，不算）
    pub fn stuck(&self, seq: u64) -> bool {
        self.session(seq).is_some_and(|s| !s.ready)
    }

    /// 收尾，回到空闲。不管从哪个状态来都成立——收尾路径再多也漏不了。
    /// 返回被结束的那一轮（序号、全程耗时），本来就空闲则为 None
    pub fn end(&mut self) -> Option<(u64, Duration)> {
        match std::mem::replace(&mut self.phase, Phase::Idle) {
            Phase::Idle => None,
            Phase::Capturing { started } => Some((0, started.elapsed())),
            Phase::Live(s) => Some((s.seq, s.started.elapsed())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 正常一轮：受理 → 截到图 → 画好 → 收尾，之后还能再来
    #[test]
    fn a_round_goes_idle_to_live_and_back() {
        let mut m = Machine::<()>::new();
        assert!(m.begin().is_ok());
        let seq = m.captured(()).unwrap();
        assert_eq!(seq, 1);
        assert!(m.stuck(seq), "还没画出来");
        assert_eq!(m.mark_ready().map(|r| r.0), Some(1));
        assert!(!m.stuck(seq));
        assert_eq!(m.end().map(|r| r.0), Some(1));
        // 收完能立刻再来，序号往上走
        assert!(m.begin().is_ok());
        assert_eq!(m.captured(()), Some(2));
    }

    /// 进行中的再次触发要被挡掉，而且说得出是被谁挡的
    #[test]
    fn a_second_trigger_is_refused_and_explained() {
        let mut m = Machine::<()>::new();
        m.begin().unwrap();
        assert!(matches!(m.begin(), Err(Busy::Capturing { .. })));
        m.captured(());
        assert!(matches!(m.begin(), Err(Busy::Live { seq: 1, ready: false, .. })));
    }

    /// 以前的病根：某条路只清了一半，快捷键从此失灵。
    /// 现在不管停在哪个状态，end 一次就一定回到能再触发的状态
    #[test]
    fn end_always_leaves_it_triggerable() {
        let mut m = Machine::<()>::new();
        m.begin().unwrap(); // 截屏失败：还没有图就收尾
        assert!(m.end().is_some());
        assert!(m.begin().is_ok());
        m.captured(());
        m.end();
        assert_eq!(m.end(), None, "空闲时再收尾是空操作");
        assert!(m.begin().is_ok());
    }

    /// 盖上之后没人碰过才算「没动静」；碰过一次就不再是
    #[test]
    fn touching_clears_the_untouched_flag_once() {
        let mut m = Machine::<()>::new();
        assert!(!m.touch(), "空闲时没有可碰的");
        m.begin().unwrap();
        let seq = m.captured(()).unwrap();
        assert!(m.untouched(seq));
        assert!(m.touch());
        assert!(!m.touch(), "只有第一次算数");
        assert!(!m.untouched(seq));
    }

    /// 看门狗 / 前端拿着旧序号回来，不能动到新的一轮
    #[test]
    fn a_stale_seq_cannot_touch_the_next_round() {
        let mut m = Machine::<()>::new();
        m.begin().unwrap();
        let old = m.captured(()).unwrap();
        m.end();
        m.begin().unwrap();
        let new = m.captured(()).unwrap();
        assert!(m.session(old).is_none());
        assert!(!m.stuck(old), "旧的一轮早结束了，不该被当成卡住");
        assert!(m.stuck(new));
        // 已经收尾之后才截完的图不收
        m.end();
        assert_eq!(m.captured(()), None);
    }
}

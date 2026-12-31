//! 从本次运行起点开始计时，不依赖系统日期。
use std::time::{Duration, Instant};
pub trait Clock {
    fn now(&self) -> Duration;
}
pub struct SystemClock(Instant);
impl Default for SystemClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}
impl Clock for SystemClock {
    fn now(&self) -> Duration {
        self.0.elapsed()
    }
}
#[derive(Default)]
pub struct ManualClock(Duration);
impl ManualClock {
    /// 仅向前推进，溢出时保持原值。
    pub fn advance(&mut self, delta: Duration) -> Option<Duration> {
        self.0 = self.0.checked_add(delta)?;
        Some(self.0)
    }
}
impl Clock for ManualClock {
    fn now(&self) -> Duration {
        self.0
    }
}

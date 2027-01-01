//! 单任务固定频率点击，调用者负责确认前台目标及光标位置。
use crate::{
    domain::Key,
    input::{Event, InputBackend, SendError},
};
use std::time::Duration;
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub button: Key,
    pub interval_ms: u32,
    pub count: Option<u32>,
    #[serde(default)]
    pub hold_ms: u32,
    #[serde(default)]
    pub duration_ms: Option<u32>,
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            button: Key::Left,
            interval_ms: 100,
            count: Some(10),
            hold_ms: 0,
            duration_ms: None,
        }
    }
}
pub struct Clicks {
    start: Duration,
    plan: Plan,
    next: Duration,
    done: u32,
    held: bool,
    stopped: bool,
    up_at: Duration,
    deadline: Option<Duration>,
    paused_at: Option<Duration>,
}
impl Clicks {
    pub fn new(plan: Plan, now: Duration) -> Option<Self> {
        if !matches!(plan.button, Key::Left | Key::Right | Key::Middle | Key::Side1 | Key::Side2 | Key::Keyboard(32|48..=57|65..=90|96..=105|112..=122))
            || !(10..=60000).contains(&plan.interval_ms)
            || plan.count == Some(0)
            || plan.hold_ms >= plan.interval_ms
            || plan
                .duration_ms
                .is_some_and(|d| !(1..=86_400_000).contains(&d) || plan.count.is_some())
        {
            return None;
        }
        Some(Self {
            start: now,
            plan,
            next: now,
            done: 0,
            held: false,
            stopped: false,
            up_at: now,
            paused_at: None,
            deadline: plan
                .duration_ms
                .map(|d| now + Duration::from_millis(d.into())),
        })
    }
    pub fn count(&self) -> u32 {
        self.done
    }
    /// 宏按完整序列计数，在一轮结束后等待任务设定的间隔。
    pub fn finish_sequence(&mut self, now: Duration) {
        self.complete();
        self.next = now + Duration::from_millis(self.plan.interval_ms.into());
    }
    /// 暂停时保留启动倒计时，不与后续点击间隔混用。
    pub fn startup_left(&self, now: Duration) -> Duration {
        self.start.saturating_sub(self.paused_at.unwrap_or(now))
    }
    pub fn finished(&self) -> bool {
        self.stopped
    }
    pub fn remaining(&self, now: Duration) -> Duration {
        let next = if self.held { self.up_at } else { self.next };
        self.deadline
            .map_or(next, |d| d.min(next))
            .saturating_sub(now)
    }
    pub fn resume(&mut self, now: Duration) {
        if let Some(since) = self.paused_at.take() {
            let shift = now.saturating_sub(since);
            self.start += shift;
            if let Some(d) = &mut self.deadline {
                *d += shift;
            }
            self.next = (self.next + shift).max(now);
        } else {
            self.next = now;
        }
    }
    /// 系统发送或调度过慢时，仍为状态采样保留可见时间。停止、暂停和超时优先。
    pub fn keep_state_until(&mut self, until: Duration) {
        if self.held {
            self.up_at = self.up_at.max(until);
        } else {
            self.next = self.next.max(until);
        }
    }
    pub fn held(&self) -> bool {
        self.held
    }
    pub fn expired(&self, now: Duration) -> bool {
        self.deadline
            .is_some_and(|d| self.paused_at.unwrap_or(now) >= d)
    }
    pub fn time_left(&self, now: Duration) -> Option<Duration> {
        self.deadline
            .map(|d| d.saturating_sub(self.paused_at.unwrap_or(now)))
    }
    pub fn pause(
        &mut self,
        now: Duration,
        backend: &mut impl InputBackend,
    ) -> Result<(), SendError> {
        self.paused_at.get_or_insert(now);
        self.release(now, backend)
    }
    /// 仅在已知本任务的按下发送成功且抬起失败时补发抬起。
    pub fn release(
        &mut self,
        now: Duration,
        backend: &mut impl InputBackend,
    ) -> Result<(), SendError> {
        if self.held {
            backend.send(now, &[Event::Up(self.plan.button)])?;
            self.held = false;
        }
        Ok(())
    }
    /// 每次最多发送一对事件。错过的周期不补发。
    pub fn tick(
        &mut self,
        now: Duration,
        backend: &mut impl InputBackend,
    ) -> Result<(), SendError> {
        if self.stopped || self.paused_at.is_some() {
            return Ok(());
        }
        if self.expired(now) {
            self.release(now, backend)?;
            self.stopped = true;
            return Ok(());
        }
        if self.held {
            if now >= self.up_at {
                self.release(now, backend)?;
                self.complete();
                if self.next <= now {
                    self.next = now + Duration::from_millis(1);
                }
            }
            return Ok(());
        }
        if now < self.next {
            return Ok(());
        }
        let key = self.plan.button;
        let pair = [Event::Down(key), Event::Up(key)];
        let n = if self.plan.hold_ms > 0 { 1 } else { 2 };
        if let Err(err) = backend.send(now, &pair[..n]) {
            self.stopped = true;
            self.held = err.sent == 1;
            self.release(now, backend)?;
            return Err(err);
        }
        if n == 1 {
            self.held = true;
            self.up_at = now + Duration::from_millis(self.plan.hold_ms.into());
        } else {
            self.complete()
        }
        let period = Duration::from_millis(self.plan.interval_ms.into());
        self.next += period;
        if self.next <= now {
            self.next = now + period
        }
        Ok(())
    }
    fn complete(&mut self) {
        self.done = self.done.saturating_add(1);
        self.stopped = self.plan.count == Some(self.done);
    }
}

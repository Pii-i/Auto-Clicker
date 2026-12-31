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
}
impl Default for Plan {
    fn default() -> Self {
        Self {
            button: Key::Left,
            interval_ms: 100,
            count: Some(10),
        }
    }
}
pub struct Clicks {
    plan: Plan,
    next: Duration,
    done: u32,
    held: bool,
    stopped: bool,
}
impl Clicks {
    pub fn new(plan: Plan, now: Duration) -> Option<Self> {
        if !matches!(plan.button, Key::Left | Key::Right | Key::Middle | Key::Keyboard(32|48..=57|65..=90|96..=105|112..=122))
            || !(10..=60000).contains(&plan.interval_ms)
            || plan.count == Some(0)
        {
            return None;
        }
        Some(Self {
            plan,
            next: now,
            done: 0,
            held: false,
            stopped: false,
        })
    }
    pub fn count(&self) -> u32 {
        self.done
    }
    pub fn finished(&self) -> bool {
        self.stopped
    }
    pub fn remaining(&self, now: Duration) -> Duration {
        self.next.saturating_sub(now)
    }
    pub fn resume(&mut self, now: Duration) {
        self.next = now;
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
        if self.stopped || now < self.next {
            return Ok(());
        }
        let key = self.plan.button;
        if let Err(err) = backend.send(now, &[Event::Down(key), Event::Up(key)]) {
            self.stopped = true;
            self.held = err.sent == 1;
            self.release(now, backend)?;
            return Err(err);
        }
        self.done = self.done.saturating_add(1);
        self.stopped = self.plan.count == Some(self.done);
        let period = Duration::from_millis(self.plan.interval_ms.into());
        self.next += period;
        if self.next <= now {
            self.next = now + period
        }
        Ok(())
    }
}

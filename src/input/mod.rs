//! 底层输入协议和无系统副作用的记录后端。
use crate::domain::{Key, Position};
use std::time::Duration;
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Down(Key),
    Up(Key),
    Move(Position, i32, i32),
    Scroll(i32),
}
#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error("仅发送了 {sent} 个事件：{reason}")]
pub struct SendError {
    pub sent: usize,
    pub reason: String,
}
pub trait InputBackend {
    /// 成功代表全部发送，失败时 sent 只计算本批已发送的前缀。
    fn send(&mut self, at: Duration, events: &[Event]) -> Result<(), SendError>;
}
#[derive(Default)]
pub struct MockInput {
    pub events: Vec<(Duration, Event)>,
    remaining: Option<usize>,
}
impl MockInput {
    /// 再接受 n 个事件，随后模拟一次发送失败，以便测试后续清理。
    pub fn fail_after(&mut self, n: usize) {
        self.remaining = Some(n)
    }
}
impl InputBackend for MockInput {
    fn send(&mut self, at: Duration, events: &[Event]) -> Result<(), SendError> {
        for (sent, event) in events.iter().enumerate() {
            if let Some(left) = self.remaining {
                if left == 0 {
                    self.remaining = None;
                    return Err(SendError {
                        sent,
                        reason: "模拟发送失败".into(),
                    });
                }
                self.remaining = Some(left - 1);
            }
            self.events.push((at, event.clone()));
        }
        Ok(())
    }
}

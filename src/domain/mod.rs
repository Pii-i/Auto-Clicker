//! v1 配置契约，时间均为整数毫秒。ID 在各自的父级内唯一。
mod validation;
use serde::{Deserialize, Serialize};
pub use validation::{ConfigError, MAX_BYTES, validate_sequence};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct ConfigFile {
    pub schema_version: u32,
    pub settings: Settings,
    pub active_profile_id: u64,
    pub profiles: Vec<Profile>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct Settings {
    pub emergency: Hotkey,
    pub pause: Hotkey,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct Profile {
    pub id: u64,
    pub name: String,
    pub target: Target,
    pub focus_loss: FocusLoss,
    pub tasks: Vec<Task>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Target {
    Process(String),
    WindowTitle(String),
    Unrestricted,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum FocusLoss {
    PauseManual,
    PauseAuto,
    Stop,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct Task {
    pub id: u64,
    pub name: String,
    pub group: Option<String>,
    pub enabled: bool,
    pub hotkey: Option<Hotkey>,
    pub trigger: Trigger,
    pub schedule: Schedule,
    pub actions: Vec<Action>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Trigger {
    Toggle,
    Hold,
    Once,
    Count,
    Timed,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct Schedule {
    pub delay_ms: u64,
    pub interval_ms: u64,
    pub cadence: Cadence,
    pub limit: Limit,
    pub priority: u8,
    pub timeout_ms: u64,
    pub conflict_timeout_ms: u64,
    pub overlap: Overlap,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Cadence {
    FixedRate,
    FixedDelay,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Limit {
    Unlimited,
    Count(u64),
    DurationMs(u64),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Overlap {
    Skip,
    Queue(u8),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct Hotkey {
    pub modifiers: Vec<Modifier>,
    pub key: Key,
}
#[derive(Copy, Ord, PartialOrd, Hash, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Modifier {
    Ctrl,
    Alt,
    Shift,
    Win,
}
/// 键盘采用 Windows 虚拟键码，小键盘与主键区分别编码。
#[derive(Copy, Hash, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Key {
    Keyboard(u8),
    Left,
    Right,
    Middle,
    Side1,
    Side2,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub struct Action {
    pub id: u64,
    pub op: Op,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Op {
    Down(Key),
    Up(Key),
    Tap { key: Key, hold_ms: u64 },
    Hold { key: Key, hold_ms: u64 },
    DoubleClick { button: Key, gap_ms: u64 },
    Move { position: Position, x: i32, y: i32 },
    Scroll(i32),
    Chord { keys: Vec<Key>, hold_ms: u64 },
    Wait(u64),
    Loop { count: u32, actions: Vec<Action> },
    Call(u64),
    Stop,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case")]
pub enum Position {
    Absolute,
    Relative,
}
impl Default for Settings {
    fn default() -> Self {
        let binding = |vk| Hotkey {
            modifiers: vec![Modifier::Ctrl, Modifier::Alt],
            key: Key::Keyboard(vk),
        };
        Self {
            emergency: binding(0x79),
            pause: binding(0x78),
        }
    }
}

impl Schedule {
    /// 返回按周期计算的计划频率。无效周期没有频率。
    pub fn cps(&self) -> Option<f64> {
        (self.interval_ms >= 10).then_some(1000.0 / self.interval_ms as f64)
    }
    /// 拒绝超限频率，保留原值；成功时返回实际可表示的频率。
    pub fn set_cps(&mut self, cps: f64) -> Option<f64> {
        let ms = (1000.0 / cps).round();
        if !(0.0..=100.0).contains(&cps) || !ms.is_finite() || ms >= u64::MAX as f64 || ms < 10.0 {
            return None;
        }
        self.interval_ms = ms as u64;
        self.cps()
    }
}

use super::*;
use std::collections::{HashMap, HashSet};

pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_DEPTH: usize = 8;
const MAX_STEPS: u64 = 100_000;
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("{path}：{reason}")]
    Invalid { path: String, reason: &'static str },
    #[error("JSON 格式错误：{0}")]
    Json(#[from] serde_json::Error),
}
type Result<T = ()> = std::result::Result<T, ConfigError>;
fn check(ok: bool, path: &str, reason: &'static str) -> Result {
    if ok {
        Ok(())
    } else {
        Err(ConfigError::Invalid {
            path: path.into(),
            reason,
        })
    }
}

impl ConfigFile {
    /// 从受限大小的 JSON 读取配置，仅返回经过验证的 v1 数据。
    pub fn parse(data: &[u8]) -> Result<Self> {
        check(data.len() <= MAX_BYTES, "$", "超过 4 MiB")?;
        let file: Self = serde_json::from_slice(data)?;
        file.validate()?;
        Ok(file)
    }
    /// 同时验证激活和未激活的配置，编辑后也应调用。
    pub fn validate(&self) -> Result {
        check(self.schema_version == 1, "schema_version", "仅支持版本 1")?;
        let mut global = HashSet::new();
        binding(&self.settings.emergency, "settings.emergency", &mut global)?;
        binding(&self.settings.pause, "settings.pause", &mut global)?;
        let mut ids = HashSet::new();
        let mut nodes = 0;
        for (i, p) in self.profiles.iter().enumerate() {
            let path = format!("profiles[{i}]");
            check(ids.insert(p.id), &format!("{path}.id"), "配置 ID 重复")?;
            check(
                !p.name.trim().is_empty(),
                &format!("{path}.name"),
                "名称为空",
            )?;
            if let Target::Process(s) | Target::WindowTitle(s) = &p.target {
                check(
                    !s.trim().is_empty() && !s.contains('\0'),
                    &format!("{path}.target"),
                    "窗口目标无效",
                )?;
            }
            check(p.tasks.len() <= 256, &path, "任务数超过 256")?;
            let mut bindings = global.clone();
            let mut tasks = HashMap::new();
            for (j, t) in p.tasks.iter().enumerate() {
                let at = format!("{path}.tasks[{j}]");
                check(
                    tasks.insert(t.id, j).is_none(),
                    &format!("{at}.id"),
                    "任务 ID 重复",
                )?;
                check(!t.name.trim().is_empty(), &format!("{at}.name"), "名称为空")?;
                schedule(t, &format!("{at}.schedule"))?;
                if let Some(h) = &t.hotkey {
                    binding(h, &format!("{at}.hotkey"), &mut bindings)?
                }
            }
            let blocked = bindings.iter().map(|(_, k)| *k).collect();
            let mut graph = Graph {
                profile: p,
                indices: tasks,
                visiting: HashSet::new(),
                memo: HashMap::new(),
            };
            for (j, t) in p.tasks.iter().enumerate() {
                let at = format!("{path}.tasks[{j}].actions");
                actions(
                    &t.actions,
                    &at,
                    &blocked,
                    &mut HashSet::new(),
                    &mut nodes,
                    0,
                )?;
                graph.task(t.id, 0, &at)?;
            }
        }
        check(
            ids.contains(&self.active_profile_id),
            "active_profile_id",
            "找不到活动配置",
        )
    }
}

fn schedule(t: &Task, p: &str) -> Result {
    let s = &t.schedule;
    check(
        s.interval_ms >= 10,
        &format!("{p}.interval_ms"),
        "周期至少 10 ms",
    )?;
    check(
        s.timeout_ms > 0 && s.conflict_timeout_ms > 0,
        p,
        "超时必须大于零",
    )?;
    check(
        !matches!(s.overlap, Overlap::Queue(0 | 17..)),
        &format!("{p}.overlap"),
        "队列容量须为 1 至 16",
    )?;
    let span = match s.limit {
        Limit::Count(n) => {
            check(n > 0, p, "次数必须大于零")?;
            s.interval_ms.checked_mul(n - 1)
        }
        Limit::DurationMs(n) => {
            check(n > 0, p, "时长必须大于零")?;
            Some(n)
        }
        Limit::Unlimited => Some(s.interval_ms),
    };
    check(
        span.and_then(|n| n.checked_add(s.delay_ms))
            .and_then(|n| n.checked_add(s.timeout_ms))
            .is_some(),
        p,
        "计划时间溢出",
    )?;
    check(
        match t.trigger {
            Trigger::Once => s.limit == Limit::Count(1),
            Trigger::Count => matches!(s.limit, Limit::Count(_)),
            Trigger::Timed => matches!(s.limit, Limit::DurationMs(_)),
            _ => true,
        },
        &format!("{p}.limit"),
        "触发方式与执行上限不匹配",
    )
}
fn valid(k: Key) -> bool {
    match k {
        Key::Keyboard(v) => {
            matches!(v,8|9|13|16..=20|27|32..=40|44..=46|48..=57|65..=90|96..=135|144|145|186..=192|219..=222)
        }
        _ => true,
    }
}
fn binding(h: &Hotkey, p: &str, seen: &mut HashSet<(Vec<Modifier>, Key)>) -> Result {
    let mut m = h.modifiers.clone();
    m.sort_unstable();
    m.dedup();
    check(m.len() == h.modifiers.len(), p, "重复修饰键")?;
    check(
        valid(h.key)
            && !matches!(
                h.key,
                Key::Keyboard(16..=18 | 0x7b) | Key::Left | Key::Middle | Key::Right
            ),
        p,
        "不支持的触发键或保留键",
    )?;
    check(
        !m.contains(&Modifier::Win)
            && !(m.contains(&Modifier::Alt) && matches!(h.key, Key::Keyboard(9 | 27 | 0x73)))
            && !(m.contains(&Modifier::Ctrl) && matches!(h.key, Key::Keyboard(27)))
            && !(m.contains(&Modifier::Ctrl)
                && m.contains(&Modifier::Alt)
                && h.key == Key::Keyboard(46)),
        p,
        "系统保留组合或不支持的快捷键",
    )?;
    check(seen.insert((m, h.key)), p, "快捷键冲突")
}

// 每个动作组须独立配平。调用及循环不能暗中释放外层持有的键。
pub fn validate_sequence(
    list: &[Action],
    blocked: &HashSet<Key>,
) -> std::result::Result<(), ConfigError> {
    actions(list, "动作", blocked, &mut HashSet::new(), &mut 0, 0)
}
fn actions(
    list: &[Action],
    path: &str,
    blocked: &HashSet<Key>,
    ids: &mut HashSet<u64>,
    nodes: &mut usize,
    depth: usize,
) -> Result {
    check(depth <= MAX_DEPTH, path, "嵌套超过 8 层")?;
    check(!list.is_empty(), path, "动作序列为空")?;
    let mut held = HashSet::new();
    for (i, a) in list.iter().enumerate() {
        let at = format!("{path}[{i}]");
        *nodes += 1;
        check(*nodes <= 10000, &at, "动作节点超过 10000")?;
        check(ids.insert(a.id), &at, "动作 ID 重复")?;
        let key = |k: Key| {
            check(
                valid(k) && !blocked.contains(&k),
                &at,
                "按键无效或占用快捷键主键",
            )
        };
        match &a.op {
            Op::Down(k) => {
                key(*k)?;
                check(held.insert(*k), &at, "重复按下")?
            }
            Op::Up(k) => check(held.remove(k), &at, "释放了未持有的键")?,
            Op::Tap { key: k, hold_ms } | Op::Hold { key: k, hold_ms } => {
                key(*k)?;
                check(
                    *hold_ms > 0 && !held.contains(k),
                    &at,
                    "按下时长为零或按键已持有",
                )?
            }
            Op::DoubleClick { button, gap_ms } => {
                key(*button)?;
                check(
                    !matches!(button, Key::Keyboard(_)) && *gap_ms > 0 && !held.contains(button),
                    &at,
                    "无效双击",
                )?
            }
            Op::Chord { keys, hold_ms } => {
                check(
                    (2..=8).contains(&keys.len()) && *hold_ms > 0,
                    &at,
                    "组合键须为 2 至 8 键且时长为正",
                )?;
                let mut unique = HashSet::new();
                for k in keys {
                    key(*k)?;
                    check(
                        unique.insert(*k) && !held.contains(k),
                        &at,
                        "组合键重复或已持有",
                    )?
                }
            }
            Op::Wait(ms) => check(*ms > 0, &at, "等待必须大于零")?,
            Op::Scroll(n) => check(*n != 0 && n.checked_mul(120).is_some(), &at, "无效滚轮步数")?,
            Op::Loop {
                count,
                actions: inner,
            } => {
                check(*count > 0 && held.is_empty(), &at, "循环次数为零或跨组持键")?;
                actions(
                    inner,
                    &format!("{at}.actions"),
                    blocked,
                    ids,
                    nodes,
                    depth + 1,
                )?;
            }
            Op::Call(_) => check(held.is_empty(), &at, "禁止跨调用持键")?,
            Op::Stop => check(i + 1 == list.len(), &at, "停止后还有不可达动作")?,
            Op::Move { .. } => {}
        }
    }
    check(held.is_empty(), path, "存在未释放的按键")
}

#[derive(Clone, Copy, Default)]
struct Cost {
    steps: u64,
    depth: usize,
}
struct Graph<'a> {
    profile: &'a Profile,
    indices: HashMap<u64, usize>,
    visiting: HashSet<u64>,
    memo: HashMap<u64, Cost>,
}
impl Graph<'_> {
    fn task(&mut self, id: u64, d: usize, p: &str) -> Result<Cost> {
        check(d <= MAX_DEPTH, p, "调用深度超过 8 层")?;
        if let Some(c) = self.memo.get(&id) {
            check(d + c.depth <= MAX_DEPTH, p, "调用深度超过 8 层")?;
            return Ok(*c);
        }
        check(self.visiting.insert(id), p, "任务循环引用")?;
        let index = self.indices.get(&id).ok_or_else(|| ConfigError::Invalid {
            path: p.into(),
            reason: "任务引用不存在",
        })?;
        let cost = self.list(&self.profile.tasks[*index].actions, d, p)?;
        self.visiting.remove(&id);
        self.memo.insert(id, cost);
        Ok(cost)
    }
    // 只计算展开代价，不分配展开后的动作数组。
    fn list(&mut self, list: &[Action], d: usize, p: &str) -> Result<Cost> {
        check(d <= MAX_DEPTH, p, "嵌套超过 8 层")?;
        let mut cost = Cost::default();
        for (i, a) in list.iter().enumerate() {
            let at = format!("{p}[{i}]");
            cost.steps += 1;
            let child = match &a.op {
                Op::Loop { count, actions } => Some((
                    self.list(actions, d + 1, &format!("{at}.actions"))?,
                    u64::from(*count),
                )),
                Op::Call(id) => Some((self.task(*id, d + 1, &format!("{at}.call({id})"))?, 1)),
                _ => None,
            };
            if let Some((c, n)) = child {
                cost.depth = cost.depth.max(c.depth + 1);
                cost.steps = cost.steps.saturating_add(c.steps.saturating_mul(n));
            }
            check(cost.steps <= MAX_STEPS, &at, "每轮展开超过 100000 步")?;
        }
        Ok(cost)
    }
}

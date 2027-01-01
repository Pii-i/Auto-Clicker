//! 宏编译和逐事件执行。等待只更新截止时间，不在调度线程内休眠。
#[cfg(test)]
mod tests;
use crate::workspace::Workspace;
use pulse::{
    domain::{Action, Key, Op, validate_sequence},
    input::{Event, InputBackend, SendError},
};
use std::{collections::HashSet, sync::Arc, time::Duration};

#[derive(Debug, Clone)]
pub enum Step {
    Input(Event),
    Wait(u64),
    Stop,
}
#[derive(Default, Debug)]
pub struct Program {
    pub steps: Vec<Step>,
    pub keys: HashSet<Key>,
    pub pointer: bool,
    pub duration_ms: u64,
}
impl Program {
    pub fn compile(cfg: &Workspace, id: u64) -> Result<Self, String> {
        let blocked = cfg.bindings().map(|h| h.key).collect();
        let mut builder = Builder {
            cfg,
            blocked,
            stack: Vec::new(),
            checked: HashSet::new(),
            program: Self::default(),
            nodes: 0,
        };
        builder.task(id, 0)?;
        Ok(builder.program)
    }
    pub fn exclusive(&self) -> bool {
        self.keys
            .iter()
            .any(|k| matches!(k, Key::Keyboard(16..=18)))
    }
}
struct Builder<'a> {
    cfg: &'a Workspace,
    blocked: HashSet<Key>,
    stack: Vec<u64>,
    checked: HashSet<u64>,
    program: Program,
    nodes: usize,
}
impl Builder<'_> {
    fn task(&mut self, id: u64, depth: usize) -> Result<(), String> {
        if depth > 8 {
            return Err("调用和循环合计最多 8 层".into());
        }
        if self.stack.contains(&id) {
            return Err("检测到任务循环调用".into());
        }
        let entry = self
            .cfg
            .tasks
            .iter()
            .find(|t| t.id == id)
            .ok_or("被调用任务不存在")?;
        self.stack.push(id);
        if let Some(list) = &entry.actions {
            if self.checked.insert(id) {
                validate_sequence(list, &self.blocked).map_err(|e| e.to_string())?;
            }
            self.list(list, depth)?;
        } else {
            self.tap(entry.plan.button, entry.timing().hold_ms.into())?;
        }
        self.stack.pop();
        Ok(())
    }
    fn emit(&mut self, step: Step) -> Result<(), String> {
        if self.program.steps.len() >= 100_000 {
            return Err("宏展开超过 100000 步".into());
        }
        match &step {
            Step::Input(Event::Down(k) | Event::Up(k)) => {
                if self.blocked.contains(k) {
                    return Err("输出键与热键冲突".into());
                }
                if !matches!(k, Key::Keyboard(_)) {
                    self.program.pointer = true
                }
                self.program.keys.insert(*k);
            }
            Step::Input(_) => self.program.pointer = true,
            Step::Wait(ms) => {
                self.program.duration_ms = self
                    .program
                    .duration_ms
                    .checked_add(*ms)
                    .filter(|t| *t <= 86400000)
                    .ok_or("单轮等待累计超过 24 小时")?;
            }
            Step::Stop => {}
        }
        self.program.steps.push(step);
        Ok(())
    }
    fn tap(&mut self, k: Key, ms: u64) -> Result<(), String> {
        self.emit(Step::Input(Event::Down(k)))?;
        if ms > 0 {
            self.emit(Step::Wait(ms))?
        }
        self.emit(Step::Input(Event::Up(k)))
    }
    fn list(&mut self, list: &[Action], depth: usize) -> Result<(), String> {
        if depth > 8 {
            return Err("调用和循环合计最多 8 层".into());
        }
        for a in list {
            self.nodes += 1;
            if self.nodes > 100000 {
                return Err("宏展开超过 100000 步".into());
            }
            match &a.op {
                Op::Down(k) => self.emit(Step::Input(Event::Down(*k)))?,
                Op::Up(k) => self.emit(Step::Input(Event::Up(*k)))?,
                Op::Tap { key, hold_ms } | Op::Hold { key, hold_ms } => self.tap(*key, *hold_ms)?,
                Op::Wait(ms) => self.emit(Step::Wait(*ms))?,
                Op::Scroll(n) => self.emit(Step::Input(Event::Scroll(*n)))?,
                Op::Move { position, x, y } => {
                    self.emit(Step::Input(Event::Move(position.clone(), *x, *y)))?
                }
                Op::DoubleClick { button, gap_ms } => {
                    self.tap(*button, 0)?;
                    self.emit(Step::Wait(*gap_ms))?;
                    self.tap(*button, 0)?;
                }
                Op::Chord { keys, hold_ms } => {
                    if keys.contains(&Key::Keyboard(18))
                        && keys.iter().any(|k| matches!(k, Key::Keyboard(9 | 115)))
                    {
                        return Err("不支持 Alt+Tab 或 Alt+F4".into());
                    }
                    for k in keys {
                        self.emit(Step::Input(Event::Down(*k)))?
                    }
                    self.emit(Step::Wait(*hold_ms))?;
                    for k in keys.iter().rev() {
                        self.emit(Step::Input(Event::Up(*k)))?
                    }
                }
                Op::Loop { count, actions } => {
                    for _ in 0..*count {
                        self.list(actions, depth + 1)?
                    }
                }
                Op::Call(id) => self.task(*id, depth + 1)?,
                Op::Stop => self.emit(Step::Stop)?,
            }
        }
        Ok(())
    }
}

#[derive(PartialEq, Eq, Debug)]
pub enum Progress {
    More,
    Round,
    Stop,
}
pub struct Cursor {
    pub program: Arc<Program>,
    pub index: usize,
    pub due: Duration,
    pub held: Vec<Key>,
    pub running: bool,
}
impl Cursor {
    pub fn new(program: Arc<Program>) -> Self {
        Self {
            program,
            index: 0,
            due: Duration::ZERO,
            held: vec![],
            running: false,
        }
    }
    pub fn clear(&mut self, now: Duration, out: &mut impl InputBackend) -> Result<(), SendError> {
        let mut error = None;
        for i in (0..self.held.len()).rev() {
            match out.send(now, &[Event::Up(self.held[i])]) {
                Ok(()) => {
                    self.held.remove(i);
                }
                Err(e) => error = Some(e),
            }
        }
        self.index = 0;
        self.running = false;
        self.due = Duration::ZERO;
        error.map_or(Ok(()), Err)
    }
    pub fn advance(
        &mut self,
        now: Duration,
        out: &mut impl InputBackend,
    ) -> Result<Progress, SendError> {
        if now < self.due {
            return Ok(Progress::More);
        }
        self.running = true;
        if let Some(step) = self.program.steps.get(self.index) {
            match step {
                Step::Wait(ms) => self.due = now + Duration::from_millis(*ms),
                Step::Input(e) => {
                    out.send(now, std::slice::from_ref(e))?;
                    match e {
                        Event::Down(k) => self.held.push(*k),
                        Event::Up(k) => self.held.retain(|v| v != k),
                        _ => {}
                    }
                }
                Step::Stop => {
                    self.clear(now, out)?;
                    return Ok(Progress::Stop);
                }
            }
            self.index += 1;
        }
        if self.index == self.program.steps.len() && self.due <= now {
            self.clear(now, out)?;
            return Ok(Progress::Round);
        }
        Ok(Progress::More)
    }
}

use crate::{
    platform::{Control, Hotkeys, NativeInput, Target, hooks, modifier_down},
    sequence::{Cursor, Program, Progress, Step},
    workspace::Workspace,
};
use pulse::scheduler::{
    click::Clicks,
    clock::{Clock, SystemClock},
};
use std::{
    collections::{HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, RecvTimeoutError},
    },
    thread::JoinHandle,
    time::Duration,
};

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub cps: usize,
    pub countdown: Duration,
    pub remaining: Option<Duration>,
    pub state: &'static str,
    pub count: u32,
    pub skipped: u64,
}
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub logs: Arc<VecDeque<String>>,
    pub message: String,
    pub rows: Vec<Row>,
}
impl Status {
    fn log(&mut self, at: Duration, message: &str) {
        let entries = Arc::make_mut(&mut self.logs);
        if entries.len() >= 200 {
            entries.pop_front();
        }
        entries.push_back(format!(
            "{:02}:{:02}.{:03}    {message}",
            at.as_secs() / 60,
            at.as_secs() % 60,
            at.subsec_millis()
        ));
    }
}
#[derive(Default)]
struct Rate(VecDeque<Duration>);
impl Rate {
    fn measure(&mut self, now: Duration, completed: bool) -> usize {
        if completed {
            self.0.push_back(now)
        }
        while self
            .0
            .front()
            .is_some_and(|t| now.saturating_sub(*t) >= Duration::from_secs(1))
        {
            self.0.pop_front();
        }
        self.0.len()
    }
}
pub struct Job {
    stop: mpsc::Sender<()>,
    pub latest: Arc<Mutex<Status>>,
    thread: Option<JoinHandle<()>>,
}
impl Job {
    pub fn arm(config: Workspace, ctx: eframe::egui::Context) -> Self {
        Self::spawn(config, ctx, None)
    }
    pub fn trial(config: Workspace, ctx: eframe::egui::Context, i: usize) -> Self {
        Self::spawn(config, ctx, Some(i))
    }
    fn spawn(config: Workspace, ctx: eframe::egui::Context, only: Option<usize>) -> Self {
        crate::platform::tray::STOP.store(false, std::sync::atomic::Ordering::Release);
        let (stop, rx) = mpsc::channel();
        let latest = Arc::new(Mutex::new(Status::default()));
        let sink = latest.clone();
        let thread = std::thread::spawn(move || {
            let mut status = Status {
                logs: Default::default(),
                message: "切到目标窗口，按对应任务热键开始".into(),
                rows: vec![
                    Row {
                        state: "就绪",
                        ..Default::default()
                    };
                    config.tasks.len()
                ],
            };
            let report = |s: &Status| {
                if let Ok(mut slot) = sink.lock() {
                    slot.clone_from(s)
                }
                ctx.request_repaint()
            };
            let session = std::time::Instant::now();
            status.message = run(&config, rx, &mut status, &report, only);
            status.log(session.elapsed(), &status.message.clone());
            for r in &mut status.rows {
                r.countdown = Duration::ZERO;
                r.remaining = None;
                if r.state != "完成" {
                    r.state = "停止"
                }
            }
            report(&status);
        });
        Self {
            stop,
            latest,
            thread: Some(thread),
        }
    }
    pub fn stop(&self) {
        let _ = self.stop.send(());
    }
    pub fn done(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

struct Active {
    sequence: Option<Cursor>,
    rate: Rate,
    window: Target,
    clicks: Clicks,
    focus_pause: bool,
    confirm_until: Option<Duration>,
}
impl Active {
    fn cleanup(&mut self, now: Duration) -> Result<(), pulse::input::SendError> {
        if let Some(c) = &mut self.sequence {
            c.clear(now, &mut NativeInput)?
        }
        self.clicks.release(now, &mut NativeInput)
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        // 线程异常展开期间的最后一次释放尝试。
        let _ = self.cleanup(Duration::ZERO);
    }
}
#[derive(Default)]
struct Budget(VecDeque<Duration>);
impl Budget {
    fn admit(&mut self, now: Duration) -> bool {
        while self
            .0
            .front()
            .is_some_and(|t| now - *t >= Duration::from_secs(1))
        {
            self.0.pop_front();
        }
        if self.0.len() >= 250 {
            return false;
        }
        self.0.push_back(now);
        true
    }
}

// 只豁免本线程已发送且尚未释放的键。物理按键仍由 ready_with 检查。
fn held_keys(cfg: &Workspace, runs: &[Option<Active>]) -> HashSet<pulse::domain::Key> {
    let mut held = HashSet::new();
    for (entry, run) in cfg.tasks.iter().zip(runs) {
        let Some(active) = run else { continue };
        if active.clicks.held() {
            held.insert(entry.plan.button);
        }
        if let Some(cursor) = &active.sequence {
            held.extend(&cursor.held);
        }
    }
    held
}

fn wait_for_stop(
    rx: &Receiver<()>,
    delay: Duration,
    timer: Option<&crate::platform::timer::Timer>,
) -> bool {
    if rx.try_recv() != Err(mpsc::TryRecvError::Empty) {
        return true;
    }
    if delay.is_zero() {
        return false;
    }
    if timer.is_some_and(|t| t.wait(delay)) {
        return rx.try_recv() != Err(mpsc::TryRecvError::Empty);
    }
    rx.recv_timeout(delay) != Err(RecvTimeoutError::Timeout)
}

fn run(
    cfg: &Workspace,
    rx: Receiver<()>,
    status: &mut Status,
    report: &impl Fn(&Status),
    only: Option<usize>,
) -> String {
    let mut programs = vec![];
    for t in &cfg.tasks {
        programs.push(if t.actions.is_some() {
            match Program::compile(cfg, t.id) {
                Ok(p) => Some(Arc::new(p)),
                Err(e) => return e,
            }
        } else {
            None
        })
    }
    let ready = |i: usize, w: Target, held: &HashSet<pulse::domain::Key>| {
        if let Some(p) = &programs[i] {
            Target::current() == Some(w)
                && (!p.pointer || w.ready_with(pulse::domain::Key::Left, held))
                && p.keys.iter().all(|k| w.ready_with(*k, held))
        } else {
            w.ready_with(cfg.tasks[i].plan.button, held)
        }
    };
    let keys = match Hotkeys::register(cfg, only) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let mut runs: Vec<Option<Active>> = cfg.tasks.iter().map(|_| None).collect();
    let clock = SystemClock::default();
    let mut backend = NativeInput;
    let mut budget = Budget::default();
    let mut global = false;
    let timer = crate::platform::timer::Timer::new();
    let mut delay = Duration::ZERO;
    let mut last = Duration::ZERO;
    let mut refresh = Duration::ZERO;
    let mut turn = 0;
    let mut previous = vec![("就绪", 0u64); cfg.tasks.len()];
    status.log(Duration::ZERO, "已启用热键");
    report(status);
    let result = (|| {
        loop {
            let active = !global && runs.iter().flatten().any(|a| !a.focus_pause);
            let stopped = wait_for_stop(
                &rx,
                delay,
                timer
                    .as_ref()
                    .filter(|_| active || hooks::wake_handle().is_some()),
            );
            if stopped || crate::platform::tray::STOP.load(std::sync::atomic::Ordering::Acquire) {
                return "已全部停止，热键已释放".into();
            }
            let now = clock.now();
            delay = Duration::from_millis(10);
            if now - last > Duration::from_secs(2) {
                return "系统长时间中断，已停止".into();
            }
            last = now;
            for event in keys.poll() {
                match event {
                    Control::Stop => return "已急停，热键已释放".into(),
                    Control::Pause => {
                        // 失焦任务在原窗口内显式恢复。全局暂停与失焦状态独立保存。
                        let recoverable = runs.iter().enumerate().any(|(i, r)| {
                            r.as_ref().is_some_and(|a| {
                                a.focus_pause && ready(i, a.window, &HashSet::new())
                            })
                        });
                        if !global && recoverable && runs.iter().flatten().all(|a| a.focus_pause) {
                            for (i, r) in runs.iter_mut().enumerate() {
                                if let Some(a) = r
                                    && a.focus_pause
                                    && ready(i, a.window, &HashSet::new())
                                {
                                    a.focus_pause = false;
                                    a.clicks.resume(now);
                                }
                            }
                            status.message = "已恢复当前目标".into();
                        } else {
                            global = !global;
                            status.message = if global {
                                "全局暂停".into()
                            } else {
                                "全局恢复，失焦任务需在原窗口手动恢复".into()
                            };
                            if !global {
                                for a in runs.iter_mut().flatten() {
                                    if !a.focus_pause {
                                        a.clicks.resume(now);
                                    }
                                }
                            }
                        }
                    }
                    Control::Toggle(i) | Control::Release(i) => {
                        if only.is_some_and(|j| j != i) {
                            continue;
                        }
                        if let Some(mut a) = runs[i].take() {
                            if let Err(e) = a.cleanup(now) {
                                return e.to_string();
                            }
                            status.rows[i].state = "停止";
                            if only.is_some() {
                                return "试运行已停止".into();
                            }
                            status.message = "任务已停止，可按热键重新启动".into();
                            continue;
                        }
                        if matches!(event, Control::Release(_)) {
                            continue;
                        }
                        if global {
                            status.message = "请先解除全局暂停".into();
                            continue;
                        }
                        let entry = &cfg.tasks[i];
                        let plan = entry.timing();
                        let owned = held_keys(cfg, &runs);
                        let Some(window) = Target::current()
                            .filter(|w| ready(i, *w, &owned) && w.matches(entry.target.as_ref()))
                        else {
                            status.message =
                                format!("{} 未启动，请检查绑定、前台窗口和按键状态", entry.name);
                            status.log(now, &status.message.clone());
                            continue;
                        };
                        let start = now + Duration::from_millis(entry.delay().into());
                        status.log(
                            now,
                            &format!("{}  已触发，延迟 {} ms", entry.name, entry.delay()),
                        );
                        let Some(clicks) = Clicks::new(plan, start) else {
                            return "参数错误".into();
                        };
                        status.message = window.title();
                        status.rows[i] = Row::default();
                        runs[i] = Some(Active {
                            sequence: programs[i].clone().map(Cursor::new),
                            rate: Rate::default(),
                            window,
                            clicks,
                            focus_pause: false,
                            confirm_until: entry
                                .while_held
                                .then_some(now + Duration::from_millis(20)),
                        });
                    }
                }
            }
            let mut held = held_keys(cfg, &runs);
            let mut used = held.clone();
            let mut exclusive = false;
            for a in runs.iter().flatten() {
                if let Some(c) = &a.sequence
                    && c.running
                {
                    used.extend(&c.program.keys);
                    if c.program.pointer {
                        used.extend(mouse_keys())
                    }
                    exclusive |= c.program.exclusive();
                }
            }
            for offset in 0..runs.len() {
                let i = (turn + offset) % runs.len();
                let Some(a) = &mut runs[i] else { continue };
                let row = &mut status.rows[i];
                row.cps = a.rate.measure(now, false);
                row.countdown = a.clicks.startup_left(now);
                let plan = cfg.tasks[i].timing();
                // 低级钩子可在系统异步键状态更新前唤醒调度器。尚未确认时暂缓输出。
                let trigger = cfg.tasks[i].toggle.key;
                let released = cfg.tasks[i].while_held && !hooks::pressed(trigger);
                if released && hooks::physical(trigger) && a.confirm_until.is_some_and(|t| now < t)
                {
                    delay = delay.min(Duration::from_millis(1));
                    continue;
                }
                a.confirm_until = None;
                if released || !a.window.alive() {
                    if let Err(e) = a.cleanup(now) {
                        return e.to_string();
                    }
                    runs[i] = None;
                    row.state = if released {
                        "已松开"
                    } else {
                        "目标关闭"
                    };
                    continue;
                }
                row.remaining = a.clicks.time_left(now);
                if a.clicks.expired(now) {
                    if let Err(e) = a.cleanup(now) {
                        return e.to_string();
                    }
                    runs[i] = None;
                    row.state = "完成";
                    continue;
                }
                if !ready(i, a.window, &held)
                    || !a.window.caption_matches(cfg.tasks[i].target.as_ref())
                {
                    a.focus_pause = true;
                }
                if global || a.focus_pause {
                    if let Some(c) = &mut a.sequence
                        && c.running
                    {
                        if let Err(e) = c.clear(now, &mut backend) {
                            return e.to_string();
                        }
                        status.message = "宏已中断，恢复时将从本轮开头重放".into();
                    }
                    if let Err(e) = a.clicks.pause(now, &mut backend) {
                        return e.to_string();
                    }
                    row.state = if global { "暂停" } else { "失焦保护" };
                    continue;
                }
                row.state = if row.countdown.is_zero() {
                    "运行"
                } else {
                    "倒计时"
                };
                if !a.clicks.held()
                    && !a.sequence.as_ref().is_some_and(|c| c.running)
                    && modifier_down()
                {
                    continue;
                }
                let at = clock.now();
                if let Some(c) = &mut a.sequence {
                    if !c.running {
                        let wait = a.clicks.remaining(at);
                        if !wait.is_zero() {
                            delay = delay.min(wait);
                            continue;
                        }
                        if exclusive || !claim(&c.program, &mut used) {
                            row.skipped += 1;
                            a.clicks
                                .resume(at + Duration::from_millis(plan.interval_ms.into()));
                            continue;
                        }
                        exclusive |= c.program.exclusive();
                    }
                    if at < c.due {
                        delay = delay.min(c.due - at);
                        continue;
                    }
                    if matches!(
                        c.program.steps.get(c.index),
                        Some(Step::Input(
                            pulse::input::Event::Down(_)
                                | pulse::input::Event::Move(..)
                                | pulse::input::Event::Scroll(_)
                        ))
                    ) && !budget.admit(at)
                    {
                        continue;
                    }
                    match c.advance(at, &mut backend) {
                        Err(e) => return e.to_string(),
                        Ok(Progress::Stop) => {
                            row.state = "完成";
                            runs[i] = None;
                        }
                        Ok(Progress::Round) => {
                            a.clicks.finish_sequence(at);
                            row.count = a.clicks.count();
                            row.cps = a.rate.measure(at, true);
                            if a.clicks.finished() {
                                row.state = "完成";
                                runs[i] = None;
                            }
                        }
                        Ok(Progress::More) => {
                            held.extend(&c.held);
                            delay = delay.min(c.due.saturating_sub(clock.now()));
                        }
                    }
                    continue;
                }
                let wait = a.clicks.remaining(at);
                if !wait.is_zero() {
                    delay = delay.min(wait);
                    continue;
                }
                if !a.clicks.held()
                    && (exclusive || !reserve(&mut used, plan.button, &mut budget, at))
                {
                    row.skipped += 1;
                    a.clicks
                        .resume(at + Duration::from_millis(plan.interval_ms.into()));
                    continue;
                }
                if let Err(e) = a.clicks.tick(at, &mut backend) {
                    return if a.clicks.release(at, &mut backend).is_err() {
                        "抬起失败，请手动松开输出键".into()
                    } else {
                        e.to_string()
                    };
                }
                if cfg.tasks[i].game_active() {
                    a.clicks
                        .keep_state_until(clock.now() + Duration::from_millis(25));
                }
                if a.clicks.held() {
                    held.insert(plan.button);
                }
                if row.count != a.clicks.count() {
                    row.cps = a.rate.measure(clock.now(), true);
                }
                row.count = a.clicks.count();
                if a.clicks.finished() {
                    row.state = "完成";
                    runs[i] = None;
                } else {
                    delay = delay.min(a.clicks.remaining(clock.now()))
                }
            }
            if let Some(i) = only {
                if runs[i].is_none() && status.rows[i].state != "就绪" {
                    return format!("试运行结束 · {}", status.rows[i].state);
                }
                if runs[i].is_none() && now > Duration::from_secs(60) {
                    return "等待触发超时，已释放热键".into();
                }
            }
            turn = (turn + 1) % runs.len();
            for (i, prev) in previous.iter_mut().enumerate() {
                let row = &mut status.rows[i];
                if runs[i].is_none() {
                    row.countdown = Duration::ZERO;
                    row.remaining = None;
                }
                let next = (row.state, row.skipped);
                if prev.0 != next.0 || (prev.1 == 0 && next.1 > 0) {
                    let message = format!(
                        "{}  {}  ·  完成 {} 次，跳过 {} 次",
                        cfg.tasks[i].name, row.state, row.count, row.skipped
                    );
                    status.log(now, &message)
                }
                *prev = next;
            }
            if now >= refresh {
                report(status);
                refresh = now + Duration::from_millis(100);
            }
        }
    })();
    let mut failed = false;
    for a in runs.iter_mut().flatten() {
        failed |= a.cleanup(clock.now()).is_err();
    }
    if failed {
        "输出键释放失败，请手动按下并松开对应键".into()
    } else {
        result
    }
}
fn mouse_keys() -> [pulse::domain::Key; 5] {
    use pulse::domain::Key::*;
    [Left, Right, Middle, Side1, Side2]
}
fn claim(program: &Program, used: &mut HashSet<pulse::domain::Key>) -> bool {
    if program.exclusive() && !used.is_empty()
        || !program.keys.is_disjoint(used)
        || program.pointer && mouse_keys().iter().any(|k| used.contains(k))
    {
        return false;
    }
    used.extend(&program.keys);
    if program.pointer {
        used.extend(mouse_keys())
    }
    true
}
fn reserve(
    used: &mut HashSet<pulse::domain::Key>,
    key: pulse::domain::Key,
    budget: &mut Budget,
    at: Duration,
) -> bool {
    used.insert(key) && budget.admit(at)
}
#[cfg(test)]
impl Job {
    // Exercise the real UI snapshot path without installing hooks or sending input.
    pub(crate) fn mock_run(run: impl FnOnce(Arc<Mutex<Status>>) + Send + 'static) -> Self {
        let (stop, _) = mpsc::channel();
        let latest = Arc::new(Mutex::new(Status::default()));
        let sink = latest.clone();
        let thread = std::thread::spawn(move || run(sink));
        Self {
            stop,
            latest,
            thread: Some(thread),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn timer_and_fallback_observe_stop_and_disconnect() {
        let timer = crate::platform::timer::Timer::new();
        for source in [None, timer.as_ref()] {
            let (tx, rx) = mpsc::channel();
            let delay = Duration::from_millis(2);
            assert!(!wait_for_stop(&rx, delay, source));
            tx.send(()).unwrap();
            assert!(wait_for_stop(&rx, delay, source));
            drop(tx);
            assert!(wait_for_stop(&rx, Duration::ZERO, source));
        }
    }
    #[test]
    fn macro_reservations_are_atomic() {
        use pulse::domain::Key;
        let mut used = HashSet::from([Key::Left]);
        let mut p = Program::default();
        p.keys.insert(Key::Keyboard(65));
        p.pointer = true;
        assert!(!claim(&p, &mut used));
        assert_eq!(used.len(), 1);
        p.pointer = false;
        assert!(claim(&p, &mut used));
        assert!(!claim(&p, &mut used));
        let mut chord = Program::default();
        chord.keys.insert(Key::Keyboard(17));
        assert!(!claim(&chord, &mut used));
    }
    #[test]
    fn rolling_rate_counts_completions_in_last_second() {
        let mut rate = Rate::default();
        for (ms, done, want) in [
            (0, true, 1),
            (20, false, 1),
            (100, true, 2),
            (1000, false, 1),
            (1100, false, 0),
        ] {
            assert_eq!(rate.measure(Duration::from_millis(ms), done), want);
        }
    }
    #[test]
    fn bounded_log_keeps_latest() {
        let mut status = Status::default();
        for i in 0..250 {
            status.log(Duration::from_millis(i), &i.to_string())
        }
        assert_eq!(status.logs.len(), 200);
        assert!(status.logs[0].ends_with(" 50"));
        assert!(status.logs[199].ends_with(" 249"));
    }
    #[test]
    fn concurrent_keys() {
        use pulse::domain::Key;
        let mut used = HashSet::new();
        let mut budget = Budget::default();
        for (key, allowed) in [
            (Key::Keyboard(65), true),
            (Key::Keyboard(65), false),
            (Key::Left, true),
        ] {
            assert_eq!(
                reserve(&mut used, key, &mut budget, Duration::ZERO),
                allowed
            );
        }
        used.clear();
        assert!(reserve(
            &mut used,
            Key::Keyboard(65),
            &mut budget,
            Duration::ZERO
        ));
    }
    #[test]
    fn sliding_event_budget() {
        let mut b = Budget::default();
        for _ in 0..250 {
            assert!(b.admit(Duration::ZERO))
        }
        assert!(!b.admit(Duration::from_millis(999)));
        assert!(b.admit(Duration::from_secs(1)));
    }
}

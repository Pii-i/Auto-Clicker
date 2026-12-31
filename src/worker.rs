use crate::{
    platform::{Control, Hotkeys, NativeInput, Target, modifier_down},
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
    pub state: &'static str,
    pub count: u32,
    pub skipped: u64,
}
#[derive(Clone, Debug, Default)]
pub struct Status {
    pub message: String,
    pub rows: Vec<Row>,
}
pub struct Job {
    stop: mpsc::Sender<()>,
    pub latest: Arc<Mutex<Status>>,
    thread: Option<JoinHandle<()>>,
}
impl Job {
    pub fn arm(config: Workspace, ctx: eframe::egui::Context) -> Self {
        let (stop, rx) = mpsc::channel();
        let latest = Arc::new(Mutex::new(Status::default()));
        let sink = latest.clone();
        let thread = std::thread::spawn(move || {
            let mut status = Status {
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
            status.message = run(&config, rx, &mut status, &report);
            for r in &mut status.rows {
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
    window: Target,
    clicks: Clicks,
    focus_pause: bool,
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

fn run(
    cfg: &Workspace,
    rx: Receiver<()>,
    status: &mut Status,
    report: &impl Fn(&Status),
) -> String {
    let keys = match Hotkeys::register(cfg) {
        Ok(k) => k,
        Err(e) => return e,
    };
    let mut runs: Vec<Option<Active>> = cfg.tasks.iter().map(|_| None).collect();
    let clock = SystemClock::default();
    let mut backend = NativeInput;
    let mut budget = Budget::default();
    let mut global = false;
    let mut delay = Duration::ZERO;
    let mut last = Duration::ZERO;
    let mut refresh = Duration::ZERO;
    let mut turn = 0;
    report(status);
    loop {
        if rx.recv_timeout(delay) != Err(RecvTimeoutError::Timeout) {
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
                            a.focus_pause && a.window.ready(cfg.tasks[i].plan.button)
                        })
                    });
                    if !global && recoverable && runs.iter().flatten().all(|a| a.focus_pause) {
                        for (i, r) in runs.iter_mut().enumerate() {
                            if let Some(a) = r
                                && a.focus_pause
                                && a.window.ready(cfg.tasks[i].plan.button)
                            {
                                a.focus_pause = false;
                                a.clicks.resume(now + Duration::from_millis(500));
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
                                a.clicks.resume(now + Duration::from_millis(500));
                            }
                        }
                    }
                }
                Control::Toggle(i) => {
                    if runs[i].take().is_some() {
                        status.rows[i].state = "停止";
                        status.message = "任务已停止，可按热键重新启动".into();
                        continue;
                    }
                    if global {
                        status.message = "请先解除全局暂停".into();
                        continue;
                    }
                    let plan = cfg.tasks[i].plan;
                    let Some(window) = Target::current().filter(|w| w.ready(plan.button)) else {
                        status.message = "请切到目标窗口，确认光标位置并松开输出键".into();
                        continue;
                    };
                    let Some(clicks) = Clicks::new(plan, now + Duration::from_millis(300)) else {
                        return "参数错误".into();
                    };
                    status.message = window.title();
                    status.rows[i] = Row::default();
                    runs[i] = Some(Active {
                        window,
                        clicks,
                        focus_pause: false,
                    });
                }
            }
        }
        let mut used = HashSet::new();
        for offset in 0..runs.len() {
            let i = (turn + offset) % runs.len();
            let Some(a) = &mut runs[i] else { continue };
            let row = &mut status.rows[i];
            let plan = cfg.tasks[i].plan;
            if !a.window.alive() {
                runs[i] = None;
                row.state = "目标关闭";
                continue;
            }
            if !a.window.ready(plan.button) {
                a.focus_pause = true;
            }
            if global || a.focus_pause {
                row.state = if global { "暂停" } else { "失焦保护" };
                continue;
            }
            row.state = "运行";
            if modifier_down() {
                continue;
            }
            let at = clock.now();
            let wait = a.clicks.remaining(at);
            if !wait.is_zero() {
                delay = delay.min(wait);
                continue;
            }
            if !reserve(&mut used, plan.button, &mut budget, at) {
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
            row.count = a.clicks.count();
            if a.clicks.finished() {
                row.state = "完成";
                runs[i] = None;
            } else {
                delay = delay.min(a.clicks.remaining(clock.now()))
            }
        }
        turn = (turn + 1) % runs.len();
        if now >= refresh {
            report(status);
            refresh = now + Duration::from_millis(100);
        }
    }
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
mod tests {
    use super::*;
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

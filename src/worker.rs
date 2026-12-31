use crate::platform::{Control, Hotkeys, Mouse, Target};
use pulse::scheduler::{
    click::{Clicks, Plan},
    clock::{Clock, SystemClock},
};
use std::{
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread::JoinHandle,
    time::Duration,
};
#[derive(Clone, Debug)]
pub struct Status {
    pub state: &'static str,
    pub message: String,
    pub count: u32,
}
pub struct Job {
    stop: mpsc::Sender<()>,
    pub updates: Receiver<Status>,
    thread: Option<JoinHandle<()>>,
}
impl Job {
    pub fn arm(plan: Plan, ctx: eframe::egui::Context) -> Self {
        let (stop, rx) = mpsc::channel();
        let (tx, updates) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let report = |status| {
                let _ = tx.send(status);
                ctx.request_repaint();
            };
            report(run(plan, rx, &report));
        });
        Self {
            stop,
            updates,
            thread: Some(thread),
        }
    }
    pub fn stop(&self) {
        let _ = self.stop.send(());
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(plan: Plan, rx: Receiver<()>, report: &impl Fn(Status)) -> Status {
    let mut count = 0;
    let status = |state, message, count| Status {
        state,
        message,
        count,
    };
    let keys = match Hotkeys::register() {
        Ok(h) => h,
        Err(e) => return status("不可用", e, 0),
    };
    let clock = SystemClock::default();
    let mut mouse = Mouse;
    let mut target = None;
    let mut title = String::new();
    let Some(mut clicks) = Clicks::new(plan, clock.now()) else {
        return status("参数错误", "请检查点击参数".into(), 0);
    };
    let mut paused = false;
    let mut delay = Duration::ZERO;
    let mut last_report = Duration::ZERO;
    let mut last_tick = clock.now();
    let mut start = Duration::ZERO;
    report(status(
        "等待 F8",
        "切换到目标窗口，将鼠标移到点击位置后按 F8".into(),
        0,
    ));
    loop {
        if rx.recv_timeout(delay) != Err(RecvTimeoutError::Timeout) {
            return status("已停止", "热键已释放".into(), count);
        }
        delay = Duration::from_millis(10);
        let now = clock.now();
        if now - last_tick > Duration::from_secs(2) {
            return status("已停止", "检测到系统长时间中断，请重新启用".into(), count);
        }
        last_tick = now;
        match keys.poll() {
            Some(Control::Stop) => return status("已急停", "热键已释放".into(), count),
            Some(Control::Toggle) if target.is_some() => {
                return status("已停止", "热键已释放".into(), count);
            }
            Some(Control::Toggle) => {
                let Some(window) = Target::current().filter(|w| w.ready()) else {
                    report(status(
                        "等待 F8",
                        "请将光标放在其他前台窗口内，松开鼠标和修饰键再按 F8".into(),
                        0,
                    ));
                    continue;
                };
                target = Some(window);
                title = window.title();
                start = now + Duration::from_millis(300);
                clicks.resume(start);
                report(status("运行中", title.clone(), count));
            }
            Some(Control::Pause) if target.is_some() => {
                paused = !paused;
                if paused {
                    report(status(
                        "已暂停",
                        "回到目标窗口按 Ctrl + Alt + F9 恢复".into(),
                        count,
                    ))
                } else {
                    start = now + Duration::from_millis(500);
                    clicks.resume(start);
                    report(status("运行中", title.clone(), count))
                }
            }
            _ => {}
        }
        let Some(window) = target else { continue };
        if !window.alive() {
            return status("已停止", "目标窗口已关闭".into(), count);
        }
        if paused {
            continue;
        }
        if !window.ready() {
            paused = true;
            report(status(
                "已暂停",
                "焦点、光标或按键状态变化，回到目标按 Ctrl + Alt + F9 恢复".into(),
                count,
            ));
            continue;
        }
        if now < start || crate::platform::modifier_down() {
            continue;
        }
        if let Err(e) = clicks.tick(now, &mut mouse) {
            let result = clicks.release(now, &mut mouse);
            return status(
                "输入失败",
                if result.is_err() {
                    "抬起失败，请手动按下并松开鼠标键".into()
                } else {
                    e.to_string()
                },
                count,
            );
        }
        count = clicks.count();
        if clicks.finished() {
            return status("已完成", title, count);
        }
        if now - last_report >= Duration::from_millis(100) {
            last_report = now;
            report(status("运行中", title.clone(), count))
        }
        delay = delay.min(clicks.remaining(clock.now()));
    }
}
impl Job {
    pub fn done(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

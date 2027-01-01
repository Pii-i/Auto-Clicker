//! 在内存中运行 egui，使用控件实际绘制的位置，不注册系统热键。
use super::*;
use eframe::App as _;
use egui::{Event, PointerButton, Pos2, RawInput, Rect, epaint::Shape};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::*,
};

struct Screen {
    ctx: egui::Context,
    app: App,
}
impl Screen {
    fn new() -> Self {
        Self {
            ctx: {
                let ctx = egui::Context::default();
                theme(&ctx);
                ctx
            },
            app: App::from_path(None),
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let raw = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(760., 640.))),
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(raw, |ui| {
            self.app.ui(ui, &mut eframe::Frame::_new_kittest())
        });
        out.textures_delta.clear();
        let mut labels = vec![];
        for clipped in out.shapes {
            if let Shape::Text(t) = clipped.shape {
                let text = t.galley.text();
                assert!(
                    !text.contains("use of ScrollArea ID") && !text.contains("use of widget ID"),
                    "{text}"
                );
                labels.push((text.trim().to_owned(), t.visual_bounding_rect().center()));
            }
        }
        labels
    }
    fn pos(&mut self, name: &str) -> Pos2 {
        self.frame(vec![]);
        let labels = self.frame(vec![]);
        labels
            .iter()
            .find(|(s, _)| s == name)
            .unwrap_or_else(|| panic!("missing {name}: {labels:?}"))
            .1
    }
    fn button(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Default::default(),
            },
        ]);
    }
    fn click(&mut self, name: &str) {
        let pos = self.pos(name);
        self.button(pos, true);
        self.button(pos, false);
        self.frame(vec![]);
    }
}
#[test]
fn b01_b02_manage_tasks() {
    let mut s = Screen::new();
    s.click("+  新建");
    s.click("复制");
    assert_eq!(s.app.cfg.tasks.len(), 3);
    let id = s.app.cfg.tasks[2].id;
    s.click("上移");
    assert_eq!(s.app.cfg.tasks[1].id, id);
    s.click("下移");
    assert_eq!(s.app.cfg.tasks[2].id, id);
    for _ in 0..3 {
        s.click("移除任务");
    }
    assert_eq!(s.app.cfg.tasks.len(), 1);
}
#[test]
fn b06_cancel_recording() {
    let mut s = Screen::new();
    let original = s.app.cfg.clone();
    for (m, k) in [(WM_KEYDOWN, 27), (WM_KILLFOCUS, 0)] {
        s.click("录入");
        assert!(s.app.recording.is_some());
        capture::message(m, WPARAM(k), LPARAM(0));
        s.frame(vec![]);
        assert!(s.app.recording.is_none());
        assert_eq!(s.app.cfg, original);
    }
    s.click("录入");
    s.click("取消录入");
    assert!(s.app.recording.is_none());
    assert_eq!(s.app.cfg, original);
}
#[test]
fn e02_e18_edit_apply_revert() {
    let mut s = Screen::new();
    for label in [
        "宏编辑器",
        "键盘点击",
        "等待",
        "上移",
        "下移",
        "复制",
        "删除",
        "撤销",
        "重做",
        "应用宏",
    ] {
        s.click(label);
    }
    assert_eq!(s.app.cfg.tasks[0].actions.as_ref().unwrap().len(), 3);
    for label in ["宏编辑器", "恢复普通连点", "取消"] {
        s.click(label);
    }
    assert!(s.app.cfg.tasks[0].actions.is_some());
    s.click("恢复普通连点");
    s.click("移除宏");
    assert!(s.app.cfg.tasks[0].actions.is_none());
}
#[test]
fn f01_scroll_areas_have_distinct_ids() {
    let mut s = Screen::new();
    for _ in 0..10 {
        s.app.cfg.add();
    }
    s.app.status.logs = std::sync::Arc::new((0..200).map(|i| format!("event {i}")).collect());
    s.click("运行日志");
    assert!(s.app.show_log);
    s.pos("event 199");
    s.click("返回设置");
    assert!(!s.app.show_log);
}
#[test]
fn f04_f05_persist_only_valid_workspace() {
    let dir = std::env::temp_dir().join(format!(
        "Pulse-ui-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let file = dir.join("workspace.json");
    for name in ["保存甲", "保存乙", "   "] {
        let mut a = App::from_path(Some(file.clone()));
        a.cfg.tasks[0].name = name.into();
        a.cfg.tasks[0].target = Some(workspace::Binding {
            path: "C:\\Test.exe".into(),
            title: Some("Target".into()),
        });
        a.dirty = Some(Instant::now());
    }
    let a = App::from_path(Some(file.clone()));
    assert_eq!(a.cfg.tasks[0].name, "保存乙");
    assert!(a.job.is_none());
    assert_eq!(
        a.cfg.tasks[0].target.as_ref().unwrap().title.as_deref(),
        Some("Target")
    );
    assert_eq!(
        workspace::load(&file.with_extension("bak")).unwrap().tasks[0].name,
        "保存甲"
    );
    std::fs::remove_file(file.with_extension("bak")).unwrap();
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn d01_d02_d03_window_picker() {
    for (query, button, exact) in [
        ("demo.exe", "按程序", false),
        ("report", "按窗口", true),
        ("8765", "按窗口", true),
    ] {
        let mut s = Screen::new();
        s.app.windows = Some(vec![targets::Candidate {
            pid: 8765,
            rule: workspace::Binding {
                path: "C:\\Demo.exe".into(),
                title: Some("Report".into()),
            },
        }]);
        s.app.filter = "no such window".into();
        s.pos("没有可匹配的窗口。打开目标后点击刷新。");
        s.app.filter = query.into();
        s.click(button);
        let target = s.app.cfg.tasks[0].target.as_ref().unwrap();
        assert_eq!(target.title.is_some(), exact);
        assert!(target.accepts("C:\\Demo.exe", "Report"));
        assert_eq!(target.accepts("C:\\Demo.exe", "Other"), !exact);
        s.click("清除");
        assert!(s.app.cfg.tasks[0].target.is_none());
    }
}
#[test]
fn e02_drag_action() {
    let mut s = Screen::new();
    s.click("宏编辑器");
    s.click("等待");
    let src = s.pos("02");
    let dest = s.pos("01") + egui::vec2(55., 0.);
    s.button(src, true);
    s.frame(vec![Event::PointerMoved(dest)]);
    s.button(dest, false);
    s.click("应用宏");
    assert!(matches!(
        s.app.cfg.tasks[0].actions.as_ref().unwrap()[0].op,
        pulse::domain::Op::Wait(100)
    ));
}

#[test]
fn e11_cancel_and_discard_preserves_original() {
    let mut s = Screen::new();
    let before = s.app.cfg.clone();
    for title in ["宏编辑器", "键盘点击", "实机试运行…", "取消", "放弃草稿"] {
        s.click(title);
    }
    assert!(s.app.editor.is_none());
    assert!(s.app.job.is_none());
    assert_eq!(s.app.cfg, before);
}
#[test]
fn e14_applied_macro_survives_restart() {
    let dir = std::env::temp_dir().join(format!(
        "Pulse-macro-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let file = dir.join("workspace.json");
    let mut s = Screen {
        ctx: {
            let ctx = egui::Context::default();
            theme(&ctx);
            ctx
        },
        app: App::from_path(Some(file.clone())),
    };
    s.app.cfg.tasks[0].plan.count = Some(3);
    s.app.cfg.tasks[0].plan.button = Key::Keyboard(65);
    s.click("宏编辑器");
    s.click("等待");
    s.click("键盘点击");
    s.click("应用宏");
    let expected = s.app.cfg.clone();
    assert_eq!(expected.tasks[0].actions.as_ref().unwrap().len(), 3);
    drop(s);
    let app = App::from_path(Some(file.clone()));
    assert_eq!(app.cfg, expected);
    assert!(app.job.is_none());
    drop(app);
    std::fs::remove_file(file).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

#[test]
fn game_mode_switch() {
    let mut s = Screen::new();
    s.app.cfg.tasks[0].plan.interval_ms = 10;
    s.click("游戏兼容模式");
    assert_eq!(s.app.cfg.tasks[0].timing().interval_ms, 80);
    s.pos("40 ms · 分开发送按下和松开");
    s.click("游戏兼容模式");
    assert_eq!(s.app.cfg.tasks[0].timing().interval_ms, 10);
}

#[test]
fn tab_change_resolves_macro_draft() {
    let mut s = Screen::new();
    s.click("宏编辑器");
    s.click("等待");
    s.click("运行日志");
    s.click("取消");
    assert!(s.app.editor.is_some());
    assert!(!s.app.show_log);
    s.click("运行日志");
    s.click("保存并切换");
    assert!(s.app.show_log);
    assert!(s.app.editor.is_none());
    let saved = s.app.cfg.clone();
    assert_eq!(saved.tasks[0].actions.as_ref().unwrap().len(), 2);
    s.click("宏编辑器");
    s.click("等待");
    s.click("任务管理");
    s.click("放弃并切换");
    assert!(s.app.editor.is_none());
    assert_eq!(saved, s.app.cfg);
}

#[test]
fn sound_defaults_and_controls() {
    let mut s = Screen::new();
    let cfg = &s.app.cfg.sound;
    assert!(cfg.enabled && cfg.ui && !cfg.clicks);
    assert_eq!(cfg.volume, [30, 30]);
    s.click("音效");
    s.click("木鱼");
    s.click("连点反馈音效");
    s.click("完成");
    assert!(!s.app.sounds);
    assert!(s.app.cfg.sound.clicks);
    assert_eq!(s.app.cfg.sound.pack, crate::sound::Pack::Wood);
    let json = serde_json::to_string(&s.app.cfg).unwrap();
    assert_eq!(serde_json::from_str::<Workspace>(&json).unwrap(), s.app.cfg);
}

#[test]
fn compact_chinese_layout() {
    let mut s = Screen::new();
    fonts(&s.ctx);
    let left = s.pos("执行间隔");
    let right = s.pos("按下时长");
    assert!(right.x - left.x > 230. && (right.y - left.y).abs() < 1.);
    for title in [
        "全局急停",
        "执行统计",
        "全部停止",
        "启用全部热键",
        "关闭到托盘",
        "开机自启",
    ] {
        let p = s.pos(title);
        assert!(
            (0.0..760.).contains(&p.x) && (0.0..640.).contains(&p.y),
            "{title}: {p:?}"
        );
    }
}

#[test]
fn independent_animation_clocks() {
    assert_eq!(FEEDBACK_FRAME, Duration::from_millis(100));
    let ctx = egui::Context::default();
    let mut out = ctx.run_ui(Default::default(), |ui| {
        let start = Instant::now() - Duration::from_millis(45);
        assert!(progress(ui, start, 180.) >= 0.25);
        assert_eq!(feedback_progress(ui, start, true), 0.);
        assert_eq!(feedback_progress(ui, start - FEEDBACK_FRAME, true), 0.5);
        assert_eq!(feedback_progress(ui, start - FEEDBACK_FRAME * 2, true), 1.);
    });
    out.textures_delta.clear();
}

#[test]
#[ignore = "实时时序对照，单独以 release 模式运行，不发送系统输入"]
fn scheduler_under_animation_load() {
    use pulse::{
        input::MockInput,
        scheduler::click::{Clicks, Plan},
    };
    let mut s = Screen::new();
    fonts(&s.ctx);
    for _ in 1..16 {
        s.app.cfg.add();
    }
    s.app.cfg.tasks[0].plan.interval_ms = 10;
    s.frame(vec![]);
    for animate in [false, true] {
        let (send, receive) = std::sync::mpsc::channel();
        s.app.job = Some(Job::mock_run(move |sink| {
            let timer = crate::platform::timer::Timer::new().unwrap();
            let mut input = MockInput::default();
            let mut run = Clicks::new(
                Plan {
                    interval_ms: 10,
                    count: Some(500),
                    ..Default::default()
                },
                Duration::ZERO,
            )
            .unwrap();
            let start = Instant::now();
            let mut report = Duration::ZERO;
            while !run.finished() {
                let now = start.elapsed();
                run.tick(now, &mut input).unwrap();
                if now >= report {
                    let mut status = sink.lock().unwrap();
                    status.rows = vec![
                        crate::worker::Row {
                            state: "运行",
                            count: run.count(),
                            cps: 100,
                            ..Default::default()
                        };
                        16
                    ];
                    report = now + FEEDBACK_FRAME;
                }
                let wait = run.remaining(start.elapsed());
                if !run.finished() && !wait.is_zero() {
                    assert!(timer.wait(wait));
                }
            }
            let times: Vec<_> = input
                .events
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| pair[0].0)
                .collect();
            send.send(times).unwrap();
        }));
        let mut frames = 0;
        let timer = crate::platform::timer::Timer::new().unwrap();
        let mut next = Instant::now();
        while s.app.job.as_ref().is_some_and(|j| !j.done()) {
            if animate {
                if frames % 12 == 0 {
                    s.app.tab_at = Instant::now();
                }
                let mut out = s.ctx.run_ui(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(760., 640.))),
                        ..Default::default()
                    },
                    |ui| s.app.ui(ui, &mut eframe::Frame::_new_kittest()),
                );
                out.textures_delta.clear();
                std::hint::black_box(s.ctx.tessellate(out.shapes, 1.));
                frames += 1;
            }
            next += Duration::from_secs_f64(1. / 60.);
            let wait = next.saturating_duration_since(Instant::now());
            if !wait.is_zero() {
                assert!(timer.wait(wait));
            }
        }
        let times = receive.recv().unwrap();
        assert_eq!(times.len(), 500);
        let mut gaps: Vec<_> = times
            .windows(2)
            .map(|w| (w[1] - w[0]).as_secs_f64() * 1000.)
            .collect();
        gaps.sort_by(f64::total_cmp);
        eprintln!(
            "frames={frames} clicks={} CPS={:.3} p99={:.3}ms max={:.3}ms",
            times.len(),
            499. / (times[499] - times[0]).as_secs_f64(),
            gaps[494],
            gaps[498]
        );
        s.app.job = None;
    }
}

#[test]
fn animation_requests_immediate_frames_then_sleeps() {
    let ctx = egui::Context::default();
    let frame = |at: Instant| {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let t = progress(ui, at, 200.);
            tab_content(ui, t, |ui| {
                ui.label("任务管理");
            });
        });
        out.textures_delta.clear();
        out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    };
    let idle = Instant::now() - Duration::from_secs(1);
    for _ in 0..4 {
        frame(idle);
    }
    assert_eq!(frame(Instant::now()), Duration::ZERO);
    for _ in 0..4 {
        frame(idle);
    }
    assert!(frame(idle) > Duration::ZERO);
}

#[test]
fn selected_task_meter_matches_limit() {
    let mut s = Screen::new();
    s.app.cfg.tasks[0].plan.count = Some(50);
    s.frame(vec![]);
    s.app.status.rows = vec![crate::worker::Row {
        count: 17,
        state: "运行",
        ..Default::default()
    }];
    s.pos("17 / 50");
    s.app.cfg.tasks[0].plan.count = None;
    s.app.cfg.tasks[0].plan.duration_ms = Some(5000);
    s.frame(vec![]);
    s.app.status.rows = vec![crate::worker::Row {
        remaining: Some(Duration::from_millis(1250)),
        state: "运行",
        ..Default::default()
    }];
    s.pos("75%");
    s.app.cfg.tasks[0].plan.duration_ms = None;
    s.pos("∞");
}

#[test]
fn interval_rail_accepts_pointer_input() {
    let mut s = Screen::new();
    fonts(&s.ctx);
    let p = s.pos("执行间隔") + egui::vec2(105., 24.);
    let old = s.app.cfg.tasks[0].plan.interval_ms;
    s.button(p, true);
    s.button(p, false);
    assert!(s.app.cfg.tasks[0].plan.interval_ms > old);
}

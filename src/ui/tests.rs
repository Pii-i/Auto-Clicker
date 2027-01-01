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
            ctx: Default::default(),
            app: App::from_path(None),
        }
    }
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Pos2)> {
        let raw = RawInput {
            events,
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100., 830.))),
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
        ctx: Default::default(),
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

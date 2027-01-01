use crate::ui::style::Pop;
use crate::workspace::{Workspace, key_name};
use eframe::egui::{self, Ui};
use pulse::domain::{Action, Key, Op, Position};

pub fn templates(cfg: &Workspace, index: usize) -> Vec<(&'static str, Op)> {
    let mut items = vec![
        (
            "鼠标点击",
            Op::Tap {
                key: Key::Left,
                hold_ms: 20,
            },
        ),
        (
            "键盘点击",
            Op::Tap {
                key: Key::Keyboard(65),
                hold_ms: 30,
            },
        ),
        ("按下", Op::Down(Key::Keyboard(65))),
        ("释放", Op::Up(Key::Keyboard(65))),
        (
            "长按",
            Op::Hold {
                key: Key::Left,
                hold_ms: 500,
            },
        ),
        (
            "双击",
            Op::DoubleClick {
                button: Key::Left,
                gap_ms: 80,
            },
        ),
        (
            "组合键",
            Op::Chord {
                keys: vec![Key::Keyboard(17), Key::Keyboard(67)],
                hold_ms: 40,
            },
        ),
        ("滚轮", Op::Scroll(1)),
        (
            "鼠标移动",
            Op::Move {
                position: Position::Relative,
                x: 10,
                y: 0,
            },
        ),
        ("等待", Op::Wait(100)),
        (
            "循环组",
            Op::Loop {
                count: 2,
                actions: vec![Action {
                    id: 0,
                    op: Op::Wait(100),
                }],
            },
        ),
    ];
    if let Some(t) = cfg.tasks.iter().find(|t| t.id != cfg.tasks[index].id) {
        items.push(("调用任务", Op::Call(t.id)))
    }
    items.push(("停止任务", Op::Stop));
    items
}
pub fn describe(op: &Op, cfg: &Workspace) -> String {
    match op {
        Op::Down(k) => format!("按下  {}", key_name(*k)),
        Op::Up(k) => format!("释放  {}", key_name(*k)),
        Op::Tap { key, hold_ms } | Op::Hold { key, hold_ms } => format!(
            "{}  {}   ·  {hold_ms} ms",
            if matches!(op, Op::Hold { .. }) {
                "长按"
            } else {
                "点击"
            },
            key_name(*key)
        ),
        Op::DoubleClick { button, gap_ms } => {
            format!("双击  {}   ·  {gap_ms} ms", key_name(*button))
        }
        Op::Wait(ms) => format!("等待  {ms} ms"),
        Op::Scroll(n) => format!("滚轮  {n:+} 格"),
        Op::Move { position, x, y } => format!(
            "{}移动  ({x}, {y})",
            if *position == Position::Absolute {
                "绝对"
            } else {
                "相对"
            }
        ),
        Op::Chord { keys, .. } => keys
            .iter()
            .map(|k| key_name(*k))
            .collect::<Vec<_>>()
            .join(" + "),
        Op::Loop { count, actions } => format!("循环  {count} 次   ·  {} 个动作", actions.len()),
        Op::Call(id) => format!(
            "调用  {}",
            cfg.tasks
                .iter()
                .find(|t| t.id == *id)
                .map_or("未找到", |t| t.name.as_str())
        ),
        Op::Stop => "停止当前任务".into(),
    }
}
fn key_picker(ui: &mut Ui, k: &mut Key, mouse_only: bool) {
    egui::ComboBox::from_id_salt("key")
        .width(110.)
        .selected_text(key_name(*k))
        .show_ui(ui, |ui| {
            for key in [Key::Left, Key::Right, Key::Middle, Key::Side1, Key::Side2] {
                ui.selectable_value(k, key, key_name(key));
            }
            if !mouse_only {
                for v in [17, 16, 18, 32, 13, 9]
                    .into_iter()
                    .chain(65..=90)
                    .chain(48..=57)
                    .chain(112..=122)
                    .chain(96..=105)
                {
                    let key = Key::Keyboard(v);
                    ui.selectable_value(k, key, key_name(key));
                }
            }
        });
}
fn time(ui: &mut Ui, label: &str, value: &mut u64) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            egui::DragValue::new(value)
                .range(1..=3_600_000)
                .suffix(" ms"),
        );
    });
}
pub fn edit(ui: &mut Ui, op: &mut Op, cfg: &Workspace, index: usize) -> bool {
    let mut enter = false;
    match op {
        Op::Down(k) | Op::Up(k) => {
            key_picker(ui, k, false);
            ui.label("按下和释放须在同一组内配对。");
        }
        Op::Tap { key, hold_ms } | Op::Hold { key, hold_ms } => {
            key_picker(ui, key, false);
            time(ui, "按下时长", hold_ms);
        }
        Op::DoubleClick { button, gap_ms } => {
            key_picker(ui, button, true);
            time(ui, "点击间隔", gap_ms);
        }
        Op::Wait(ms) => time(ui, "等待时长", ms),
        Op::Scroll(n) => {
            ui.add(egui::DragValue::new(n).range(-120..=120).suffix(" 格"));
            ui.label("正数上滚，负数下滚。");
        }
        Op::Move { position, x, y } => {
            ui.horizontal(|ui| {
                ui.selectable_value(position, Position::Relative, "相对");
                ui.selectable_value(position, Position::Absolute, "绝对");
            });
            ui.horizontal(|ui| {
                ui.add(egui::DragValue::new(x).prefix("X "));
                ui.add(egui::DragValue::new(y).prefix("Y "));
            });
            ui.label("绝对位置使用虚拟桌面像素。移出目标窗口会暂停。");
        }
        Op::Chord { keys, hold_ms } => {
            ui.horizontal_wrapped(|ui| {
                for (i, k) in keys.iter_mut().enumerate() {
                    ui.push_id(i, |ui| key_picker(ui, k, false));
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .pop_enabled(keys.len() < 8, egui::Button::new("加键"))
                    .clicked()
                {
                    keys.push(Key::Keyboard(65))
                }
                if ui
                    .pop_enabled(keys.len() > 2, egui::Button::new("减键"))
                    .clicked()
                {
                    keys.pop();
                }
            });
            time(ui, "保持时间", hold_ms);
        }
        Op::Loop { count, .. } => {
            ui.add(egui::DragValue::new(count).range(1..=10000).suffix(" 次"));
            enter = ui.pop("进入循环组编辑").clicked();
        }
        Op::Call(id) => {
            egui::ComboBox::from_id_salt("call")
                .selected_text(
                    cfg.tasks
                        .iter()
                        .find(|t| t.id == *id)
                        .map_or("请选择", |t| &t.name),
                )
                .show_ui(ui, |ui| {
                    for t in cfg.tasks.iter().filter(|t| t.id != cfg.tasks[index].id) {
                        ui.selectable_value(id, t.id, format!("{} · #{}", t.name, t.id));
                    }
                });
            ui.label("执行被调任务的一轮动作，沿用当前目标和执行上限。");
        }
        Op::Stop => {
            ui.label("终止整条调用链。请放在动作组末尾。");
        }
    }
    enter
}
